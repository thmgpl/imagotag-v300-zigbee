//! Etykieta nie ma diody ani portu szeregowego, wiec stan jest zapisywany w
//! RAM-ie. Odczytuje go `tools/tag.py status` przez programator.
//!
//! Blok lezy w sekcji `.uninit`, dlatego przezywa reset bez zaniku
//! zasilania. Kolejnosc slow jest powtorzona w `tag.py`.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use efr32s2_hal::{power, reset, rtcc};

const MAGIC: [u32; 2] = [0x4F47_4D49, 0x4741_4944]; // "IMGODIAG"
const LAYOUT: u32 = 1;
const WORDS: usize = 40;

#[unsafe(link_section = ".uninit.diag")]
static DIAG: [AtomicU32; WORDS] = [const { AtomicU32::new(0) }; WORDS];

#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Field {
    Boots = 3,
    Stage = 4,
    ResetCause = 5,
    Ctune = 6,
    FlashId = 7,
    /// 0 brak odczytu, 1 OK, 2 nieznane OTP, 3 nieznany identyfikator.
    PanelProbe = 8,
    PanelId = 9,
    /// Napis typu panelu, 14 znakow.
    PanelText = 10,
    IeeeLow = 14,
    IeeeHigh = 15,
    BatteryMv = 16,
    CentiCelsius = 17,
    /// Bit 0: w sieci; bity 8-15: kanal; bity 16-31: adres.
    Network = 18,
    /// Ostatnie zdarzenie sieci (kod w bitach 8-15, status w 0-7).
    NetworkEvent = 19,
    /// Status jak w atrybucie panelStatus.
    ScreenStatus = 20,
    Refreshes = 21,
    LastRefreshMs = 22,
    BusySeenLow = 23,
    UptimeSeconds = 24,
    ImageLength = 25,
    Taps = 26,
    Panics = 27,
    PanicLine = 28,
    /// Koniec nazwy pliku, 16 znakow.
    PanicFile = 29,
    /// Numer etapu, na ktorym program sie zatrzymal (0 = dziala).
    Halted = 33,
    /// Numer wersji 0xMMmmpp.
    Version = 34,
    /// Ostatnia aktualizacja: `tag_core::update::Progress`.
    Update = 35,
}

/// Etapy startu.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Stage {
    Reset = 1,
    Clocks = 2,
    Rtc = 3,
    Flash = 4,
    Panel = 5,
    Radio = 6,
    Aes = 7,
    Mac = 8,
    Address = 9,
    Keys = 10,
    App = 11,
    Joining = 12,
    Running = 13,
}

pub fn start(reset_cause: u32) {
    let valid = DIAG[0].load(Relaxed) == MAGIC[0]
        && DIAG[1].load(Relaxed) == MAGIC[1]
        && DIAG[2].load(Relaxed) == LAYOUT;
    for (index, word) in DIAG.iter().enumerate() {
        let survives = index == Field::Boots as usize
            || (Field::Panics as usize..Field::Halted as usize).contains(&index);
        if !(valid && survives) {
            word.store(0, Relaxed);
        }
    }
    DIAG[0].store(MAGIC[0], Relaxed);
    DIAG[1].store(MAGIC[1], Relaxed);
    DIAG[2].store(LAYOUT, Relaxed);
    add(Field::Boots);
    set(Field::ResetCause, reset_cause);
    stage(Stage::Reset);
}

pub fn set(field: Field, value: u32) {
    DIAG[field as usize].store(value, Relaxed);
}

pub fn add(field: Field) {
    let word = &DIAG[field as usize];
    word.store(word.load(Relaxed).wrapping_add(1), Relaxed);
}

pub fn stage(stage: Stage) {
    set(Field::Stage, stage as u32);
}

/// Zapisz tekst od pola `field`, dopelniony zerami do `words` slow.
pub fn text(field: Field, words: usize, bytes: &[u8]) {
    for index in 0..words {
        let mut word = [0u8; 4];
        for (target, source) in word.iter_mut().zip(bytes.iter().skip(index * 4)) {
            *target = *source;
        }
        DIAG[field as usize + index].store(u32::from_le_bytes(word), Relaxed);
    }
}

/// Przerwa przed kolejna proba startu.
const RETRY_MS: u32 = 120_000;

/// Start sie nie udal. Procesor spi gleboko (malo pradu), a etap mozna
/// odczytac. Po przerwie jest restart: moze sie uda, a program startowy liczy
/// proby i po kilku wycofuje nieudana aktualizacje.
pub fn halt(stage: Stage) -> ! {
    set(Field::Halted, stage as u32);
    crate::screen::settle();
    crate::board::panel_safe_state();
    crate::spi_flash::ExtFlash::power_down();
    if stage as u32 > Stage::Rtc as u32 {
        let _ = power::sleep_em2(rtcc::ms_to_ticks(RETRY_MS), || false);
        reset::system_reset()
    }
    // Bez zegara RTC nic nie wybudzi procesora: trzeba wyjac baterie.
    loop {
        power::enter_em2_unless(|| false);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();
    add(Field::Panics);
    if let Some(location) = info.location() {
        set(Field::PanicLine, location.line());
        let file = location.file().as_bytes();
        text(Field::PanicFile, 4, &file[file.len().saturating_sub(16)..]);
    }
    crate::screen::settle();
    crate::board::panel_safe_state();
    // Przerwa, zeby powtarzajacy sie blad nie zajmowal calego czasu.
    crate::board::delay_ms(5_000);
    reset::system_reset()
}
