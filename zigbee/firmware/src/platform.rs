//! Usypianie, NFC jako przycisk, watchdog i pomiary dla cyklu zycia
//! `sensor-sed-app`. Oczekiwanie i sen sa wzorowane na przykladzie
//! `efr32mg22-sensor` z zigbee-rs.

use core::cell::RefCell;
use core::convert::Infallible;
use core::future::poll_fn;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::task::{Poll, Waker};

use cortex_m::interrupt::Mutex;
use efr32s2_hal::iadc::SupplyMonitor;
use efr32s2_hal::vectors::Interrupt;
use efr32s2_hal::watchdog::Watchdog;
use efr32s2_hal::{power, rtcc};
use embassy_futures::select::select;
use embassy_time::{Duration, Instant, Timer};
use sensor_sed_app::{
    BatteryReading, BatterySource, ButtonPolicy, DiagnosticEvent, Diagnostics, RecoveryPolicy,
    SampleTrigger, SensorMeasurement, SensorPolicy, SleepDepth, StatusPolicy, Supervisor,
    WaitRequest, WakeController, WakeReason,
};
use zigbee_mac::efr32s2::Efr32s2SoftMac;
use zigbee_runtime::profile::BatteryMeasurement;

use crate::board::{NFC_FIELD, TX_POWER_DBM};
use crate::diag::{self, Field};
use crate::gpio::Mode;
use crate::UpdatableProfile;

pub type TagMac = Efr32s2SoftMac<TX_POWER_DBM>;

pub static POLICY: SensorPolicy = SensorPolicy {
    sample_interval_ms: 600_000,
    fast_poll_ms: 250,
    // Router trzyma ramke dla spiacego urzadzenia ok. 7 s, wiec 5 s oznacza,
    // ze komenda z Zigbee2MQTT dociera bez powtarzania.
    slow_poll_ms: 5_000,
    fresh_join_fast_ms: 120_000,
    restored_fast_ms: 10_000,
    wake_duration_ms: 500,
    join_retry_ms: 15_000,
    announce_retry_ms: 8_000,
    announce_retries: 5,
    secure_rejoin_failure_limit: 0,
    interview_complete_grace_ms: 5_000,
    activity_fast_ms: 10_000,
    button: ButtonPolicy {
        long_press_ms: None,
        debounce_ms: 300,
    },
    status: StatusPolicy {
        unjoined_blink_period_ms: 1_000,
        blink_on_ms: 80,
        blink_gap_ms: 120,
        reset_blinks: 5,
        reset_phase_ms: 100,
    },
    fast_sleep_depth: SleepDepth::Active,
    slow_sleep_depth: SleepDepth::Retention,
    recovery: RecoveryPolicy {
        // Wysylka duzego obrazu trwa kilka minut; domyslne 5 min na godzine
        // przerwaloby ja w polowie.
        max_fast_poll_ms: 40 * 60 * 1_000,
        fast_poll_budget_ms: 45 * 60 * 1_000,
        ..RecoveryPolicy::DEFAULT
    },
};

/// Najdluzsze czekanie w zwyklym trybie (watchdog ma ponad 100 s).
pub const NORMAL_WAIT_MS: u32 = 30_000;
/// Podczas wysylania obrazu pytamy router o dane prawie bez przerwy.
pub const UPLOAD_WAIT_MS: u32 = 20;

static WAIT_LIMIT_MS: AtomicU32 = AtomicU32::new(NORMAL_WAIT_MS);
static BATTERY_MV: AtomicU32 = AtomicU32::new(0);
static TAPS: AtomicU32 = AtomicU32::new(0);

pub fn set_wait_limit(ms: u32) {
    WAIT_LIMIT_MS.store(ms, Ordering::Relaxed);
}

/// Ostatni pomiar baterii; 0 = brak.
pub fn battery_mv() -> u16 {
    BATTERY_MV.load(Ordering::Relaxed) as u16
}

pub fn celsius() -> i16 {
    power::die_temperature_centi_celsius().div_euclid(100)
}

/// Zblizenia telefonu od ostatniego pytania.
pub fn take_taps() -> bool {
    let pending = TAPS.load(Ordering::Relaxed) != 0;
    if pending {
        TAPS.store(0, Ordering::Relaxed);
    }
    pending
}

// --- NFC ---

static FIELD_PENDING: AtomicBool = AtomicBool::new(false);
static FIELD_WAKER: Mutex<RefCell<Option<Waker>>> = Mutex::new(RefCell::new(None));

/// Wlacz wykrywanie telefonu. Gdy linia stale jest w stanie LOW, zostaje
/// wylaczona, bo podciaganie stale zuzywaloby prad.
pub fn enable_nfc_field() {
    NFC_FIELD.configure(Mode::InputPull, true);
    crate::board::delay_ms(20);
    if !NFC_FIELD.get() {
        NFC_FIELD.configure(Mode::Disabled, false);
        return;
    }
    NFC_FIELD.falling_interrupt();
    // SAFETY: jedyna procedura GPIO_EVEN jest w main.rs, a z linii EXTI
    // uzywana jest tylko ta.
    unsafe { cortex_m::peripheral::NVIC::unmask(Interrupt::GPIO_EVEN) };
}

pub fn field_irq() {
    if NFC_FIELD.take_interrupt() {
        FIELD_PENDING.store(true, Ordering::Release);
        cortex_m::interrupt::free(|cs| {
            if let Some(waker) = FIELD_WAKER.borrow(cs).borrow().as_ref() {
                waker.wake_by_ref();
            }
        });
    }
}

fn field_pending() -> bool {
    FIELD_PENDING.load(Ordering::Acquire)
}

fn take_field() -> bool {
    let pending = FIELD_PENDING.swap(false, Ordering::AcqRel);
    if pending {
        TAPS.store(1, Ordering::Relaxed);
    }
    pending
}

async fn wait_for_field() {
    poll_fn(|context| {
        if field_pending() {
            return Poll::Ready(());
        }
        cortex_m::interrupt::free(|cs| {
            *FIELD_WAKER.borrow(cs).borrow_mut() = Some(context.waker().clone());
        });
        if field_pending() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await
}

fn reason() -> WakeReason {
    if take_field() {
        WakeReason::Button
    } else {
        WakeReason::Timer
    }
}

// --- sen ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeError {
    Radio,
    Power,
}

pub struct TagWake;

impl TagWake {
    async fn light_wait(timeout_ms: u32) -> WakeReason {
        if !field_pending() {
            select(
                wait_for_field(),
                Timer::after(Duration::from_millis(u64::from(timeout_ms))),
            )
            .await;
        }
        reason()
    }
}

impl WakeController<TagMac> for TagWake {
    type Mark = Instant;
    type Error = WakeError;

    fn mark(&self) -> Instant {
        Instant::now()
    }

    fn add_ms(mark: Instant, duration_ms: u32) -> Instant {
        mark + Duration::from_millis(u64::from(duration_ms))
    }

    fn elapsed_ms(later: Instant, earlier: Instant) -> u32 {
        later
            .saturating_duration_since(earlier)
            .as_millis()
            .min(u64::from(u32::MAX)) as u32
    }

    async fn wait(
        &mut self,
        mac: &mut TagMac,
        request: WaitRequest,
    ) -> Result<WakeReason, WakeError> {
        match request.sleep_depth {
            SleepDepth::Active => Ok(Self::light_wait(request.timeout_ms).await),
            SleepDepth::Idle => {
                mac.sleep().map_err(|_| WakeError::Radio)?;
                let reason = Self::light_wait(request.timeout_ms).await;
                mac.wake().map_err(|_| WakeError::Radio)?;
                Ok(reason)
            }
            SleepDepth::Retention => {
                if !field_pending() {
                    mac.sleep().map_err(|_| WakeError::Radio)?;
                    let ticks = rtcc::ms_to_ticks(request.timeout_ms.max(1));
                    let slept = power::sleep_em2(ticks, field_pending);
                    // Radio wraca do pracy takze po bledzie snu.
                    let woke = mac.wake();
                    slept.map_err(|_| WakeError::Power)?;
                    woke.map_err(|_| WakeError::Radio)?;
                }
                Ok(reason())
            }
        }
    }

    async fn button_held_for(&mut self, _duration_ms: u32) -> bool {
        false
    }

    async fn delay_ms(&mut self, duration_ms: u32) {
        Timer::after(Duration::from_millis(u64::from(duration_ms))).await;
    }
}

// --- nadzor ---

pub struct TagSupervisor {
    pub watchdog: Option<Watchdog>,
}

impl Supervisor for TagSupervisor {
    fn heartbeat(&mut self) {
        if let Some(watchdog) = &mut self.watchdog {
            watchdog.kick();
        }
    }

    fn max_wait_ms(&self) -> Option<u32> {
        Some(WAIT_LIMIT_MS.load(Ordering::Relaxed))
    }

    fn reset(&mut self) -> ! {
        efr32s2_hal::reset::system_reset()
    }
}

// --- pomiary ---

/// Temperatura procesora. Etykieta prawie caly czas spi, wiec jest bliska
/// temperaturze otoczenia.
pub struct TagSensors;

impl SensorMeasurement<UpdatableProfile> for TagSensors {
    async fn measure<D: Diagnostics>(
        &mut self,
        profile: &mut UpdatableProfile,
        _trigger: SampleTrigger,
        _diagnostics: &mut D,
    ) {
        let temperature = power::die_temperature_centi_celsius();
        diag::set(Field::CentiCelsius, temperature as i32 as u32);
        profile.inner_mut().panel.set_measurements(battery_mv(), temperature);
    }
}

pub struct TagBattery {
    monitor: SupplyMonitor,
}

impl TagBattery {
    pub fn new(monitor: SupplyMonitor) -> Self {
        let mut battery = Self { monitor };
        let _ = battery.read();
        battery
    }

    fn read(&mut self) -> Option<u16> {
        let mv = self.monitor.avdd_millivolts().ok()?;
        BATTERY_MV.store(u32::from(mv), Ordering::Relaxed);
        diag::set(Field::BatteryMv, u32::from(mv));
        Some(mv)
    }
}

impl BatterySource for TagBattery {
    type Error = Infallible;

    async fn sample(&mut self) -> Result<Option<BatteryReading>, Infallible> {
        Ok(self.read().map(|mv| BatteryReading {
            millivolts: u32::from(mv),
            measurement: BatteryMeasurement {
                voltage_100mv: ((mv + 50) / 100) as u8,
                percentage_remaining: tag_core::battery::half_percent(mv),
            },
        }))
    }
}

// --- zdarzenia sieci ---

pub struct TagEvents;

impl Diagnostics for TagEvents {
    fn record(&mut self, event: DiagnosticEvent) {
        let (code, status) = match event {
            DiagnosticEvent::JoinedOrResumed { .. } => (1, 0),
            DiagnosticEvent::ZigbeeInitializationFailed => (2, 0),
            DiagnosticEvent::CommissioningFailed { status } => (3, status),
            DiagnosticEvent::SecureRejoinSucceeded { .. } => (4, 0),
            DiagnosticEvent::SecureRejoinFailed { status } => (5, status),
            DiagnosticEvent::SecureRejoinPending { failures } => (6, failures),
            DiagnosticEvent::ParentLossSuspected { strikes } => (7, strikes),
            DiagnosticEvent::SecurityFailure(_) => (8, 0),
            DiagnosticEvent::ProfileFailure(_) => (9, 0),
            _ => return,
        };
        diag::set(Field::NetworkEvent, code << 8 | u32::from(status));
    }
}
