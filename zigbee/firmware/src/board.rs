//! Plytka EDG3-0590-A / RFRTx035B: przypisanie pinow i linie panelu.
//!
//! Przypisanie pinow procesora pochodzi z opisu sprzetu projektu SESoid
//! (sprawdzone tam na etykiecie z ta sama plytka).

use tag_core::epd::PanelBus;

use crate::gpio::{Line, Mode};

pub const HCLK_HZ: u32 = 38_400_000;
/// Domyslne dostrojenie kwarcu z SDK Silicon Labs dla wlasnych plytek.
/// Uzywane tylko, gdy w procesorze nie ma wartosci fabrycznej.
const HFXO_CTUNE: u16 = 140;
/// Najwyzsza moc nadajnika tego procesora.
pub const TX_POWER_DBM: i8 = 6;

const PANEL_SDA: Line = Line::new(2, 0);
const PANEL_SCLK: Line = Line::new(2, 1);
const PANEL_CS: Line = Line::new(2, 2);
const PANEL_DC: Line = Line::new(2, 3);
const PANEL_RST: Line = Line::new(2, 4);
/// LOW = zasilanie panelu wlaczone.
const PANEL_OFF: Line = Line::new(2, 6);
/// LOW = panel pracuje, HIGH = gotowy.
const PANEL_BUSY: Line = Line::new(0, 7);

/// Wyjscie wykrywania pola NFC: otwarty dren, LOW = telefon przy etykiecie.
pub const NFC_FIELD: Line = Line::new(0, 8);

pub fn delay_us(us: u32) {
    cortex_m::asm::delay(us * (HCLK_HZ / 1_000_000 + 1));
}

pub fn delay_ms(ms: u32) {
    for _ in 0..ms {
        cortex_m::asm::delay(HCLK_HZ / 1_000);
    }
}

/// Dostrojenie kwarcu: wartosc zapisana fabrycznie, jesli wyglada sensownie.
pub fn hfxo_ctune() -> u16 {
    use efr32s2_hal::devinfo;
    match (devinfo::module_ctune(), devinfo::mfg_ctune()) {
        (Some(value), _) => u16::from(value),
        // Strona UserData moze zawierac tez inne dane producenta etykiety.
        (None, Some(value @ 60..=220)) => u16::from(value),
        _ => HFXO_CTUNE,
    }
}

/// Bezpieczny stan zaraz po starcie: panel bez zasilania, linie w LOW.
pub fn panel_safe_state() {
    PANEL_OFF.configure(Mode::PushPull, true);
    for line in [PANEL_SDA, PANEL_SCLK, PANEL_CS, PANEL_DC, PANEL_RST] {
        line.configure(Mode::PushPull, false);
    }
    PANEL_BUSY.configure(Mode::Disabled, false);
}

/// Linie panelu obslugiwane programowo (SDA jest dwukierunkowa).
pub struct PanelLines {
    sda_input: bool,
}

impl PanelLines {
    pub const fn new() -> Self {
        Self { sda_input: false }
    }

    /// Linie uzywane juz przez inny uchwyt: pierwszy zapis ustawi SDA na nowo.
    pub const fn resume() -> Self {
        Self { sda_input: true }
    }
}

/// Pol okresu zegara. SESoid sprawdzil na tej plytce ok. 2 us.
#[inline(always)]
fn half_period() {
    cortex_m::asm::delay(70);
}

impl PanelBus for PanelLines {
    fn power(&mut self, on: bool) {
        if on {
            PANEL_BUSY.mode(Mode::Input);
            PANEL_OFF.set(false);
        } else {
            if self.sda_input {
                PANEL_SDA.configure(Mode::PushPull, false);
                self.sda_input = false;
            }
            PANEL_SDA.set(false);
            PANEL_SCLK.set(false);
            PANEL_OFF.set(true);
            // Wejscie bez zasilanego panelu wisialoby w powietrzu.
            PANEL_BUSY.mode(Mode::Disabled);
        }
    }

    fn reset(&mut self, high: bool) {
        PANEL_RST.set(high);
    }

    fn select(&mut self, high: bool) {
        PANEL_CS.set(high);
    }

    fn data_command(&mut self, high: bool) {
        PANEL_DC.set(high);
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.sda_input {
            PANEL_SDA.mode(Mode::PushPull);
            self.sda_input = false;
        }
        for &byte in bytes {
            for bit in (0..8).rev() {
                PANEL_SDA.set(byte >> bit & 1 != 0);
                half_period();
                PANEL_SCLK.set(true);
                half_period();
                PANEL_SCLK.set(false);
            }
        }
    }

    fn read(&mut self, out: &mut [u8]) {
        if !self.sda_input {
            PANEL_SDA.configure(Mode::InputPull, true);
            self.sda_input = true;
            delay_us(2);
        }
        for byte in out {
            for _ in 0..8 {
                PANEL_SCLK.set(false);
                half_period();
                PANEL_SCLK.set(true);
                half_period();
                *byte = *byte << 1 | u8::from(PANEL_SDA.get());
            }
        }
        PANEL_SCLK.set(false);
    }

    fn busy_high(&mut self) -> bool {
        PANEL_BUSY.get()
    }

    fn delay_ms(&mut self, ms: u32) {
        delay_ms(ms);
    }

    fn delay_us(&mut self, us: u32) {
        delay_us(us);
    }
}
