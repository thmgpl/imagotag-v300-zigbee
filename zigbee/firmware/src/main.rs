//! Firmware Zigbee dla etykiety SES-imagotag 5,9" (plytka RFRTx035B,
//! EFR32FG22). Spiace urzadzenie koncowe: co 5 s pyta router o dane,
//! przyjmuje obraz przez klaster 0xFC00 i rysuje go na panelu 720x256.

#![no_std]
#![no_main]
#![feature(impl_trait_in_assoc_type)]

mod board;
mod diag;
mod gpio;
mod platform;
mod profile;
mod screen;
mod spi_flash;
mod storage;
mod update;

use diag::{Field, Stage};
use efr32s2_hal::clock::HfxoConfig;
use efr32s2_hal::peripherals::Peripherals;
use efr32s2_hal::reset::ResetCause;
use efr32s2_hal::watchdog::{Period, Watchdog};
use efr32s2_hal::{power, reset};
use embassy_executor::Spawner;
use embassy_time::{Duration, Instant};
use platform::{TagBattery, TagEvents, TagMac, TagSensors, TagSupervisor, TagWake};
use profile::TagProfile;
use screen::Screen;
use sensor_sed_app::ota_client::ImageOtaClient;
use sensor_sed_app::{JoinOnlyAction, NoStatus, SensorApp, SensorSedParts};
use spi_flash::ExtFlash;
use static_cell::StaticCell;
use storage::SecurityStore;
use tag_core::cluster::PanelCluster;
use tag_core::store::ImageStore;
use update::Updater;
use zigbee_mac::efr32s2::Efr32s2RadioPhy;
use zigbee_runtime::ZigbeeDevice;
use zigbee_runtime::node::ZigbeeNode;
use zigbee_runtime::profile::{ApplicationProfile, WithOta};
use zigbee_types::ChannelMask;
use zigbee_zcl::clusters::basic::PowerSource;

#[allow(unused_imports)]
use efr32s2_hal::vectors::__INTERRUPTS;

type Parts = SensorSedParts<
    TagWake,
    NoStatus,
    TagSensors,
    TagBattery,
    ImageOtaClient,
    JoinOnlyAction,
    TagSupervisor,
    TagEvents,
>;
pub type UpdatableProfile = WithOta<TagProfile, Updater>;
type App = SensorApp<'static, TagMac, SecurityStore, UpdatableProfile, Parts>;

/// Tyle po starcie programator moze sie podlaczyc takze do spiacego
/// procesora. Pozniej debugger jest wylaczany w czasie snu, bo bierze prad.
const DEBUG_WINDOW: Duration = Duration::from_secs(30 * 60);
/// Cisza, po ktorej wysylanie obrazu uznajemy za przerwane.
const UPLOAD_IDLE: Duration = Duration::from_secs(20);
const TAP_GAP: Duration = Duration::from_secs(2);

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let (cause, raw_cause) = reset::take_reset_cause();
    diag::start(raw_cause);
    let Some(mut chip) = Peripherals::take() else {
        diag::halt(Stage::Reset)
    };
    board::panel_safe_state();
    power::set_em2_debug(true);

    let ctune = board::hfxo_ctune();
    diag::set(Field::Ctune, u32::from(ctune));
    let clocks = chip.clocks.configure_hfxo(HfxoConfig {
        frequency_hz: board::HCLK_HZ,
        ctune,
    });
    if clocks.is_err() {
        diag::halt(Stage::Clocks)
    }
    diag::stage(Stage::Clocks);
    let Ok(rtcc) = chip.rtcc.start() else {
        diag::halt(Stage::Rtc)
    };
    efr32s2_hal::time_driver::init(rtcc);
    diag::stage(Stage::Rtc);
    // Liczy tylko czas, gdy procesor nie spi gleboko.
    let watchdog = Period::from_ms(110_000)
        .and_then(|period| Watchdog::arm(chip.wdog, period).ok());

    let battery = TagBattery::new(chip.iadc0.into_supply_monitor());
    let (flash, flash_id) = ExtFlash::init();
    let [a, b, c] = flash_id;
    diag::set(Field::FlashId, u32::from_be_bytes([0, a, b, c]));
    let flash_present = flash.present();
    let ext_flash = flash;
    let mut panel = PanelCluster::new(ImageStore::open(flash));
    diag::stage(Stage::Flash);

    let mut screen = Screen::new(efr32s2_hal::devinfo::eui64());
    let panel_known = screen.probe(&mut panel);
    diag::stage(Stage::Panel);

    // Tylko po wlozeniu baterii albo resecie pinem. Po zaniku napiecia czy
    // bledzie programu ponowne rysowanie mogloby wywolac kolejny reset.
    // Bez rozpoznanego panelu proby (jest ich kilka) przepadlyby na darmo.
    if panel_known && matches!(cause, ResetCause::PowerOn | ResetCause::Pin) {
        if panel.images.redraw_due() {
            panel.request_show();
        } else if panel.images.splash_due() || !flash_present {
            screen.show_splash(&mut panel);
        }
    }
    if let Some(info) = panel.images.active()
        && info.shown
    {
        panel.restore_shown(info.crc);
    }

    platform::enable_nfc_field();
    let app = compose(
        chip.radio,
        chip.crypto,
        chip.flash,
        ext_flash,
        panel,
        battery,
        TagSupervisor { watchdog },
    );
    diag::stage(Stage::Joining);
    if app.initialize().await.is_err() {
        diag::halt(Stage::Joining)
    }
    diag::stage(Stage::Running);

    let mut last_upload: Option<Instant> = None;
    let mut last_tap: Option<Instant> = None;
    let mut debug_window = true;
    loop {
        let device = app.device();
        diag::set(
            Field::Network,
            u32::from(device.is_joined())
                | u32::from(device.channel()) << 8
                | u32::from(device.short_address()) << 16,
        );
        let now = Instant::now();
        diag::set(Field::UptimeSeconds, now.as_secs() as u32);
        if debug_window && now.as_ticks() > DEBUG_WINDOW.as_ticks() {
            power::set_em2_debug(false);
            debug_window = false;
        }

        let panel = &mut app.profile_mut().inner_mut().panel;
        if platform::take_taps() && last_tap.is_none_or(|tap| now - tap >= TAP_GAP) {
            last_tap = Some(now);
            diag::add(Field::Taps);
            panel.note_tap();
        }
        screen.service(panel);
        if panel.take_activity() {
            last_upload = Some(now);
        }
        let uploading =
            panel.images.uploading() && last_upload.is_some_and(|at| now - at < UPLOAD_IDLE);
        if !uploading {
            panel.images.flash_mut().sleep();
        }
        platform::set_wait_limit(if uploading {
            platform::UPLOAD_WAIT_MS
        } else {
            screen.wait_limit_ms().unwrap_or(platform::NORMAL_WAIT_MS)
        });

        if app.step().await.is_err() {
            diag::halt(Stage::Running)
        }
    }
}

/// Osobna ramka stosu: duze obiekty tymczasowe znikaja przed petla glowna.
#[inline(never)]
fn compose(
    radio: efr32s2_hal::radio::RadioToken,
    crypto: efr32s2_hal::crypto::Crypto,
    flash: efr32s2_hal::flash::Efr32s2Flash,
    ext_flash: ExtFlash,
    panel: PanelCluster<ExtFlash>,
    battery: TagBattery,
    supervisor: TagSupervisor,
) -> &'static mut App {
    static SECURITY: StaticCell<SecurityStore> = StaticCell::new();
    static PROFILE: StaticCell<UpdatableProfile> = StaticCell::new();
    static DEVICE: StaticCell<ZigbeeDevice<TagMac>> = StaticCell::new();
    static APP: StaticCell<App> = StaticCell::new();

    let Ok(mut phy) = Efr32s2RadioPhy::new(radio) else {
        diag::halt(Stage::Radio)
    };
    if phy.install_aes_engine(crypto).is_err() {
        diag::halt(Stage::Aes)
    }
    let Ok(mac) = phy.into_soft_mac() else {
        diag::halt(Stage::Mac)
    };
    let ieee = mac.pib().extended_address();
    if ieee == [0; 8] || ieee == [0xFF; 8] {
        diag::halt(Stage::Address)
    }
    let [a, b, c, d, e, f, g, h] = ieee;
    diag::set(Field::IeeeLow, u32::from_le_bytes([a, b, c, d]));
    diag::set(Field::IeeeHigh, u32::from_le_bytes([e, f, g, h]));

    let Ok(profile) = UpdatableProfile::init(
        PROFILE.uninit(),
        TagProfile::new(panel),
        update::manager(ext_flash),
    ) else {
        diag::halt(Stage::App)
    };
    let device = ZigbeeDevice::builder(mac)
        .power_mode(platform::POLICY.power_mode())
        .automatic_polling(false)
        .manufacturer(profile::MANUFACTURER)
        .model(profile::MODEL)
        .application_version(1)
        .date_code(profile::DATE_CODE)
        .sw_build(profile::SW_BUILD)
        .power_source(PowerSource::Battery)
        .channels(ChannelMask::ALL_2_4GHZ)
        .endpoint(
            profile.endpoint(),
            profile.profile_id(),
            profile.device_id(),
            |endpoint| profile.configure_endpoint(endpoint),
        )
        .build_into(DEVICE.uninit());

    let Ok(security) = storage::open(flash) else {
        diag::halt(Stage::Keys)
    };
    let security = SECURITY.init(security);
    if device
        .reset_security_state_if_identity_changed(security, ieee)
        .is_err()
    {
        diag::halt(Stage::Keys)
    }

    let node = ZigbeeNode::new(device, security, profile);
    let app = SensorApp::new(
        node,
        &platform::POLICY,
        SensorSedParts {
            wake: TagWake,
            status: NoStatus,
            environment: TagSensors,
            battery,
            ota: update::client(),
            actions: JoinOnlyAction,
            supervisor,
            diagnostics: TagEvents,
        },
    );
    match app {
        Ok(app) => APP.init(app),
        Err(_) => diag::halt(Stage::App),
    }
}

#[unsafe(no_mangle)]
extern "C" fn GPIO_EVEN() {
    platform::field_irq();
}
