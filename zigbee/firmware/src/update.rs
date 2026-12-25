//! Aktualizacja przez Zigbee: klient OTA zapisuje paczke w pamieci
//! zewnetrznej, a po resecie instaluje ja program startowy.

use sensor_sed_app::ota_client::{ImageOtaClient, OtaClientPolicy};
use tag_core::update::{self, MAX_PACKAGE, Staging};
use zigbee_runtime::firmware_writer::{FirmwareError, FirmwareWriter};
use zigbee_runtime::ota::{OtaConfig, OtaManager};

use crate::diag::{self, Field};
use crate::platform;
use crate::profile::ENDPOINT;
use crate::spi_flash::ExtFlash;

/// Tozsamosc plikow `.zigbee`; to samo w `tools/tag.py`.
const MANUFACTURER_CODE: u16 = 0x6D69;
const IMAGE_TYPE: u16 = 0x035B;
/// Ponizej tego napiecia nie zaczynamy pobierania.
const MIN_BATTERY_MV: u16 = 2_500;

/// Znacznik, z ktorego `tag pack` odczytuje numer wersji programu.
#[repr(C)]
struct Identity {
    magic: [u8; 8],
    version: u32,
}

static IDENTITY: Identity = Identity {
    magic: *b"IMTAG-ID",
    version: number(env!("CARGO_PKG_VERSION_MAJOR")) << 16
        | number(env!("CARGO_PKG_VERSION_MINOR")) << 8
        | number(env!("CARGO_PKG_VERSION_PATCH")),
};

const fn number(text: &str) -> u32 {
    let bytes = text.as_bytes();
    let (mut value, mut at) = (0, 0);
    while at < bytes.len() {
        value = value * 10 + (bytes[at] - b'0') as u32;
        at += 1;
    }
    assert!(value < 256);
    value
}

fn version() -> u32 {
    // SAFETY: zwykla stala; odczyt `volatile` zatrzymuje znacznik w programie.
    unsafe { core::ptr::read_volatile(&raw const IDENTITY) }.version
}

pub struct Updater {
    flash: ExtFlash,
    staging: Staging,
}

impl Updater {
    fn report(&mut self) {
        diag::set(Field::Update, update::progress(&mut self.flash) as u32);
    }
}

impl FirmwareWriter for Updater {
    fn erase_slot(&mut self) -> Result<(), FirmwareError> {
        // 0 = jeszcze nie zmierzono.
        if (1..MIN_BATTERY_MV).contains(&platform::battery_mv()) {
            return Err(FirmwareError::EraseFailed);
        }
        self.staging
            .begin(&mut self.flash)
            .map_err(|()| FirmwareError::EraseFailed)
    }

    fn write_block(&mut self, offset: u32, data: &[u8]) -> Result<(), FirmwareError> {
        self.staging
            .write(&mut self.flash, offset, data)
            .map_err(|()| FirmwareError::WriteFailed)
    }

    fn verify(&mut self, size: u32, _hash: Option<&[u8]>) -> Result<(), FirmwareError> {
        self.staging
            .verify(&mut self.flash, size)
            .map_err(|()| FirmwareError::VerifyFailed)
    }

    fn activate(&mut self) -> Result<(), FirmwareError> {
        self.staging
            .commit(&mut self.flash)
            .map_err(|()| FirmwareError::ActivateFailed)
    }

    fn slot_size(&self) -> u32 {
        MAX_PACKAGE
    }

    fn abort(&mut self) -> Result<(), FirmwareError> {
        // Bank bez wpisu jest pusty dla programu startowego.
        self.staging = Staging::new();
        Ok(())
    }

    fn confirm_image(&mut self) -> Result<(), FirmwareError> {
        let result = update::confirm(&mut self.flash).map_err(|()| FirmwareError::HardwareError);
        self.report();
        result
    }
}

pub fn manager(flash: ExtFlash) -> OtaManager<Updater> {
    let version = version();
    diag::set(Field::Version, version);
    let mut updater = Updater { flash, staging: Staging::new() };
    updater.report();
    OtaManager::new(
        updater,
        OtaConfig {
            manufacturer_code: MANUFACTURER_CODE,
            image_type: IMAGE_TYPE,
            current_version: version,
            endpoint: ENDPOINT,
            // Zigbee2MQTT wysyla najwyzej 50 B naraz.
            block_size: 48,
            // Zgode daje wybor pliku w Zigbee2MQTT. Drugiego zapytania,
            // ktorego wymaga tryb `false`, Zigbee2MQTT w trakcie
            // aktualizacji nie obsluguje.
            auto_accept: true,
            hardware_version: None,
        },
    )
}

pub const fn client() -> ImageOtaClient {
    ImageOtaClient::new(
        OtaClientPolicy::coordinator(ENDPOINT),
        true,
        efr32s2_hal::reset::system_reset,
    )
}
