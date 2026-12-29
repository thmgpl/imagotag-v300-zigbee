//! Sekwencja panelu Pervasive Displays 5,81" (720x256).
//!
//! Kolejnosc komend, czasy i adresy OTP pochodza ze sterownika `Epd581`
//! projektu DocBigs-Lab/ses-imagotag-bwr-epaper (licencja MIT, Copyright (c)
//! 2026 DocBigs-Lab). Dwie generacje panelu:
//! `0G` = E2581JS0G1 (OTP[0] = 0x17), `06` = E2581JS061 (OTP[0] = 0x16).
//!
//! Trzeci panel tej samej wielkosci jest czterokolorowy (bialy, czarny, zolty,
//! czerwony; ID 0x0D04) i ma zupelnie inny sterownik. Jego komendy, czasy i
//! uklad OTP sa opisane w projekcie SESoid (`docs/HARDWARE.md`,
//! `ble_panel.c`), sprawdzone tam na etykiecie z ta sama plytka.

use crate::image::{Plane, extract_plane};
use crate::{LINE_BYTES, LINES, PLANE_LINE_BYTES};

pub const OTP_LEN: usize = 128;

const TCON: usize = 0x0B;
const DRFW: usize = 0x0C;
const DCTL: usize = 0x10;
const VCOM: usize = 0x11;
const RAM_RW: usize = 0x12;
const DUW: usize = 0x15;
const STV_DIR: usize = 0x1B;
const MS_SYNC: usize = 0x1C;
const BVSS: usize = 0x1D;
const VCOM_CTRL: usize = 0x1F;
const SOFTSTART: usize = 0x28;
const PANEL_TEXT: core::ops::Range<usize> = 0x68..0x76;

const ID_0G: [u8; 3] = [0x71, 0x38, 0x5A];
const ID_06: [u8; 3] = [0x16, 0x87, 0x05];
/// Trzeci bajt nie jest opisany; na etykiecie RFRTx035B odczytano 0x01.
const ID_BWRY: [u8; 2] = [0x0D, 0x04];

const OTP_BWRY_LEN: usize = 112;
const OTP_BWRY_MARK: u8 = 0xA5;
/// Rejestry panelu czterokolorowego: komenda, adres w OTP, liczba bajtow.
const BWRY_SETUP: [(u8, usize, usize); 12] = [
    (0x01, 16, 1),
    (0x00, 26, 2),
    (0x61, 19, 4),
    (0x00, 17, 2),
    (0x06, 23, 3),
    (0x03, 30, 3),
    (0xE7, 33, 1),
    (0x65, 34, 4),
    (0x30, 38, 1),
    (0x50, 39, 1),
    (0x60, 40, 2),
    (0xE3, 42, 1),
];
/// To samo dla rejestrow dostepnych po komendzie `FF A5`.
const BWRY_SETUP_EXTENDED: [(u8, usize, usize); 6] = [
    (0xEF, 43, 8),
    (0xDC, 59, 1),
    (0xDD, 60, 1),
    (0xDE, 61, 1),
    (0xE8, 62, 1),
    (0xDA, 63, 1),
];
/// Rozladowanie przetwornicy przed odcieciem zasilania panelu.
const BWRY_DISCHARGE_MS: u32 = 6_000;

/// Ile BUSY ma byc nieprzerwanie w stanie HIGH, zeby uznac koniec pracy.
pub const BUSY_STABLE_MS: u32 = 200;
/// Odswiezanie: ok. 46 s (0G) i ok. 52 s (06).
pub const REFRESH_TIMEOUT_MS: u32 = 90_000;
/// Czekanie, gdy linia BUSY w ogole nie reaguje (np. urwany pad).
pub const REFRESH_BLIND_MS: u32 = 65_000;

/// Linie panelu. `write` nadaje MSB pierwszy, SPI mode 0; `read` przelacza
/// linie danych na wejscie i probkuje po zboczu narastajacym.
pub trait PanelBus {
    fn power(&mut self, on: bool);
    fn reset(&mut self, high: bool);
    fn select(&mut self, high: bool);
    fn data_command(&mut self, high: bool);
    fn write(&mut self, bytes: &[u8]);
    fn read(&mut self, out: &mut [u8]);
    /// HIGH = gotowy.
    fn busy_high(&mut self) -> bool;
    fn delay_ms(&mut self, ms: u32);
    fn delay_us(&mut self, us: u32);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generation {
    G0,
    G06,
    /// Czterokolorowy.
    Bwry,
}

/// Kolory panelu; wartosci sa w atrybucie `panelColors`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Colors {
    BlackWhite = 1,
    BlackWhiteRed = 2,
    BlackWhiteYellowRed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelError {
    /// OTP nie opisuje znanego panelu 720x256.
    UnknownOtp,
    /// Identyfikator (komenda 0x70) nie pasuje do OTP.
    UnknownId,
    /// BUSY zostal w stanie LOW.
    BusyTimeout,
    /// Zrodlo obrazu zglosilo blad; wysokie napiecie nie bylo wlaczone.
    Image,
}

pub struct Epd<B: PanelBus> {
    bus: B,
    otp: [u8; OTP_LEN],
    id: [u8; 3],
    generation: Option<Generation>,
}

impl<B: PanelBus> Epd<B> {
    pub const fn new(bus: B) -> Self {
        Self {
            bus,
            otp: [0; OTP_LEN],
            id: [0; 3],
            generation: None,
        }
    }

    /// Uchwyt do panelu, ktory pracuje juz z innego uchwytu. Nie zna OTP, wiec
    /// sluzy tylko do [`Self::settle`].
    pub const fn resume(bus: B, generation: Generation) -> Self {
        Self {
            bus,
            otp: [0; OTP_LEN],
            id: [0; 3],
            generation: Some(generation),
        }
    }

    pub const fn otp(&self) -> &[u8; OTP_LEN] {
        &self.otp
    }

    pub const fn id(&self) -> [u8; 3] {
        self.id
    }

    pub const fn generation(&self) -> Option<Generation> {
        self.generation
    }

    pub fn bus_mut(&mut self) -> &mut B {
        &mut self.bus
    }

    /// Kolory rozpoznanego panelu.
    pub fn colors(&self) -> Colors {
        match self.generation {
            Some(Generation::Bwry) => Colors::BlackWhiteYellowRed,
            // Oznaczenie Pervasive: `S12581JS0G1..`, litera po rozmiarze to
            // typ folii; J = bialo-czarno-czerwona.
            _ if self.otp[PANEL_TEXT.start + 6] == b'J' => Colors::BlackWhiteRed,
            _ => Colors::BlackWhite,
        }
    }

    /// Napis typu panelu z OTP, np. `S12581JS0G12AB`. Znaki spoza ASCII sa
    /// zamieniane na `?`. Panel czterokolorowy nie ma napisu, wiec zastepuje
    /// go identyfikator: `BWRY ID 0D0401`.
    pub fn panel_text(&self) -> [u8; 14] {
        if self.generation == Some(Generation::Bwry) {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let mut text = *b"BWRY ID 000000";
            for (target, byte) in text[8..].chunks_exact_mut(2).zip(self.id) {
                target[0] = HEX[usize::from(byte >> 4)];
                target[1] = HEX[usize::from(byte & 15)];
            }
            return text;
        }
        let mut text = [b'?'; 14];
        for (target, &byte) in text.iter_mut().zip(&self.otp[PANEL_TEXT]) {
            if (0x20..0x7F).contains(&byte) {
                *target = byte;
            }
        }
        text
    }

    fn command(&mut self, index: u8, data: &[u8]) {
        self.index(index);
        self.bus.select(false);
        self.bus.write(data);
        self.bus.select(true);
    }

    fn index(&mut self, index: u8) {
        self.bus.data_command(false);
        self.bus.select(false);
        self.bus.write(&[index]);
        self.bus.select(true);
        self.bus.data_command(true);
    }

    fn command_otp(&mut self, index: u8, at: usize, len: usize) {
        let mut data = [0u8; 8];
        data[..len].copy_from_slice(&self.otp[at..at + len]);
        self.command(index, &data[..len]);
    }

    /// Komenda panelu czterokolorowego: CS zostaje w LOW do konca danych.
    fn command_held(&mut self, index: u8, data: &[u8]) {
        self.bus.select(false);
        self.write_index(index);
        self.bus.write(data);
        self.bus.select(true);
    }

    fn write_index(&mut self, index: u8) {
        self.bus.data_command(false);
        self.bus.write(&[index]);
        self.bus.data_command(true);
    }

    fn command_held_otp(&mut self, table: &[(u8, usize, usize)]) {
        for &(index, at, len) in table {
            let mut data = [0u8; 8];
            data[..len].copy_from_slice(&self.otp[at..at + len]);
            self.command_held(index, &data[..len]);
        }
    }

    fn hardware_reset(&mut self, generation: Generation) {
        let times: [u32; 5] = match generation {
            Generation::G0 => [200, 20, 200, 50, 5],
            Generation::G06 => [5, 2, 4, 20, 5],
            Generation::Bwry => [0, 10, 20, 10, 0],
        };
        self.bus.delay_ms(times[0]);
        self.bus.reset(true);
        self.bus.delay_ms(times[1]);
        self.bus.reset(false);
        self.bus.delay_ms(times[2]);
        self.bus.reset(true);
        self.bus.delay_ms(times[3]);
        self.bus.select(true);
        self.bus.delay_ms(times[4]);
    }

    fn power_up(&mut self) {
        self.bus.power(true);
        self.bus.delay_ms(50);
        self.bus.select(true);
        self.bus.data_command(true);
    }

    /// Odlacz zasilanie. Wszystkie linie sa wczesniej w stanie LOW, zeby
    /// panel nie zasilal sie przez wejscia.
    fn power_down(&mut self) {
        self.bus.data_command(false);
        self.bus.select(false);
        self.bus.reset(false);
        self.bus.delay_ms(if self.generation == Some(Generation::Bwry) { 200 } else { 10 });
        self.bus.power(false);
    }

    /// Odczytaj OTP i identyfikator. Nie wlacza wysokiego napiecia.
    pub fn probe(&mut self) -> Result<Generation, PanelError> {
        self.generation = None;
        self.power_up();
        // Dluzsze czasy generacji 0G sa bezpieczne dla wszystkich.
        self.hardware_reset(Generation::G0);
        self.bus.select(false);
        self.bus.data_command(false);
        self.bus.write(&[0x70]);
        self.bus.data_command(true);
        self.bus.read(&mut self.id);
        self.bus.select(true);
        if self.id[..2] == ID_BWRY {
            let result = self.read_otp_bwry();
            self.power_down();
            result?;
            self.generation = Some(Generation::Bwry);
            return Ok(Generation::Bwry);
        }

        self.hardware_reset(Generation::G0);
        self.bus.data_command(false);
        self.bus.select(false);
        self.bus.write(&[0xB9]);
        self.bus.delay_ms(5);
        self.bus.data_command(true);
        self.bus.read(&mut [0u8]);
        self.bus.read(&mut self.otp);
        self.bus.select(true);
        self.power_down();

        let generation = classify_otp(&self.otp).ok_or(PanelError::UnknownOtp)?;
        let expected = match generation {
            Generation::G0 => ID_0G,
            _ => ID_06,
        };
        if self.id != expected {
            return Err(PanelError::UnknownId);
        }
        self.generation = Some(generation);
        Ok(generation)
    }

    fn reset_bwry(&mut self) -> Result<(), PanelError> {
        self.hardware_reset(Generation::Bwry);
        self.wait_high(3_000)?;
        self.bus.delay_ms(10);
        Ok(())
    }

    /// OTP panelu czterokolorowego: 112 bajtow, pierwszy to 0xA5. CS zostaje w
    /// LOW od odczytu ID az do resetu po odczycie.
    fn read_otp_bwry(&mut self) -> Result<(), PanelError> {
        self.reset_bwry()?;
        self.bus.select(false);
        self.write_index(0x70);
        self.bus.read(&mut [0u8; 2]);
        self.write_index(0x90);
        self.write_index(0xA2);
        self.bus.write(&[0x00, 0x15, 0x00, 0x00, 0xE0]);
        self.wait_high(2_000)?;
        self.write_index(0x92);
        self.bus.read(&mut [0u8]);
        self.otp = [0; OTP_LEN];
        self.bus.read(&mut self.otp[..OTP_BWRY_LEN]);
        self.bus.reset(false);
        self.bus.delay_ms(40);
        self.bus.reset(true);
        self.bus.delay_ms(10);
        self.wait_high(2_000)?;
        self.bus.select(true);
        if self.otp[0] == OTP_BWRY_MARK {
            Ok(())
        } else {
            Err(PanelError::UnknownOtp)
        }
    }

    /// Temperatura z czujnika panelu, a gdy jest niewiarygodna, z procesora.
    fn temperature_bwry(&mut self, celsius: i16) -> i8 {
        let mut raw = [0u8; 2];
        self.bus.select(false);
        self.write_index(0x40);
        self.bus.read(&mut raw);
        self.bus.select(true);
        let sensor = i16::from(raw[0] as i8);
        let valid = raw != [0; 2] && raw != [0xFF; 2] && (sensor - celsius).abs() < 15;
        (if valid { sensor } else { celsius }).clamp(-20, 60) as i8
    }

    fn start_bwry(
        &mut self,
        celsius: i16,
        line: &mut impl FnMut(usize, &mut [u8; LINE_BYTES]) -> Result<(), ()>,
    ) -> Result<(), PanelError> {
        self.reset_bwry()?;
        let temperature = self.temperature_bwry(celsius);
        self.command_held(0xE6, &[temperature as u8]);
        self.command_held(0xE0, &[0x02]);
        self.command_held(0xA5, &[]);
        self.wait_high(2_000)?;
        self.command_held_otp(&BWRY_SETUP);
        self.command_held(0xFF, &[0xA5]);
        self.command_held_otp(&BWRY_SETUP_EXTENDED);
        self.command_held(0xFF, &[0xE3]);
        self.command_held(0xE9, &[0x01]);

        self.bus.select(false);
        self.write_index(0x10);
        let mut pixels = [0u8; LINE_BYTES];
        for native in 0..LINES {
            line(native, &mut pixels).map_err(|()| PanelError::Image)?;
            // Kody kolorow w obrazie sa takie same jak w panelu.
            self.bus.write(&pixels);
        }
        self.bus.select(true);
        Ok(())
    }

    /// Wyslij obraz i uruchom odswiezanie. Wraca zaraz po jego rozpoczeciu;
    /// koniec trzeba wykryc przez [`Self::busy_high`] i wywolac
    /// [`Self::finish`].
    ///
    /// `line(numer, bufor)` podaje kolejne linie obrazu, 2 bity na piksel.
    /// Panel z osobna plaszczyzna czerwona potrzebuje obrazu dwa razy: numery
    /// zaczynaja sie wtedy drugi raz od 0.
    pub fn start(
        &mut self,
        celsius: i16,
        mut line: impl FnMut(usize, &mut [u8; LINE_BYTES]) -> Result<(), ()>,
    ) -> Result<(), PanelError> {
        let generation = self.generation.ok_or(PanelError::UnknownOtp)?;
        self.power_up();
        if generation == Generation::Bwry {
            self.bus.reset(true);
            if let Err(error) = self.start_bwry(celsius, &mut line) {
                self.bus.select(true);
                self.power_down();
                return Err(error);
            }
            self.command_held(0x04, &[]);
            if let Err(error) = self.wait_high(3_000) {
                let rest = self.finish();
                self.bus.delay_ms(rest);
                self.power_off();
                return Err(error);
            }
            self.command_held(0x12, &[0x00]);
            self.bus.delay_ms(5);
            return Ok(());
        }
        let has_red = self.colors() == Colors::BlackWhiteRed;
        self.hardware_reset(generation);
        match generation {
            Generation::G0 => self.command_otp(0x01, DCTL, 1),
            _ => {
                let dctl = self.otp[DCTL];
                self.command(0x01, &[dctl, 0x00]);
            }
        }
        self.command_otp(0x13, DUW, 6);
        self.command_otp(0x90, DRFW, 4);
        for (index, plane) in [(0x10u8, Plane::Black), (0x11, Plane::Red)] {
            self.command_otp(0x12, RAM_RW, 3);
            self.index(index);
            self.bus.select(false);
            let mut pixels = [0u8; LINE_BYTES];
            let mut bits = [0u8; PLANE_LINE_BYTES];
            for native in 0..LINES {
                // Bialo-czarny panel ma druga plaszczyzne pusta.
                if plane == Plane::Black || has_red {
                    if line(native, &mut pixels).is_err() {
                        self.bus.select(true);
                        self.power_down();
                        return Err(PanelError::Image);
                    }
                    extract_plane(&pixels, plane, has_red, &mut bits);
                }
                self.bus.write(&bits);
            }
            self.bus.select(true);
        }

        self.high_voltage_on(generation, temperature_code(generation, celsius));
        if !self.wait_ready(5_000) {
            let rest = self.finish();
            self.bus.delay_ms(rest);
            self.power_off();
            return Err(PanelError::BusyTimeout);
        }
        self.command(0x15, &[0x3C]);
        self.bus.delay_ms(5);
        Ok(())
    }

    fn pulse(&mut self, generation: Generation) {
        let (high, low) = match generation {
            Generation::G0 => (100, 100),
            _ => (2, 10),
        };
        self.command(0xA7, &[0x10]);
        self.bus.delay_ms(high);
        self.command(0xA7, &[0x00]);
        self.bus.delay_ms(low);
    }

    fn high_voltage_on(&mut self, generation: Generation, temperature: u8) {
        let is_06 = generation == Generation::G06;
        self.command(0x05, &[0x7D]);
        self.bus.delay_ms(if is_06 { 50 } else { 200 });
        self.command(0x05, &[0x00]);
        self.bus.delay_ms(if is_06 { 1 } else { 10 });
        self.command_otp(0xD8, MS_SYNC, 1);
        self.command_otp(0xD6, BVSS, 1);
        self.pulse(generation);
        self.command(0x44, &[0x00]);
        self.command(0x45, &[0x80]);
        self.pulse(generation);
        self.command(0x44, &[0x06]);
        self.command(0x45, &[temperature]);
        self.pulse(generation);
        self.command_otp(0x60, TCON, 1);
        self.command_otp(0x61, STV_DIR, 1);
        self.command_otp(0x02, VCOM, 1);
        if is_06 {
            self.command_otp(0x03, VCOM_CTRL, 1);
        }

        for stage in 0..4 {
            let at = SOFTSTART + stage * 8;
            let mut t = [0u8; 8];
            t.copy_from_slice(&self.otp[at..at + 8]);
            let repeat = t[0] & 0x7F;
            if is_06 || t[0] & 0x80 != 0 {
                let mut phase = [t[1], t[2]];
                for _ in 0..repeat {
                    self.command(0x09, &[t[5]]);
                    phase[0] = phase[0].wrapping_add(t[3]);
                    phase[1] = phase[1].wrapping_add(t[4]);
                    self.command(0x51, &phase);
                    self.command(0x09, &[t[6]]);
                    self.step_delay(t[7], is_06);
                }
            } else {
                for _ in 0..repeat {
                    self.command(0x09, &[t[1]]);
                    self.step_delay(t[3], false);
                    self.command(0x09, &[t[2]]);
                    self.step_delay(t[4], false);
                }
            }
        }
    }

    fn step_delay(&mut self, code: u8, always_ms: bool) {
        let value = u32::from(code & 0x7F);
        if always_ms || code & 0x80 != 0 {
            self.bus.delay_ms(value);
        } else {
            self.bus.delay_us(value * 10);
        }
    }

    pub fn busy_high(&mut self) -> bool {
        self.bus.busy_high()
    }

    /// Czekaj, az BUSY bedzie HIGH nieprzerwanie przez [`BUSY_STABLE_MS`].
    fn wait_ready(&mut self, timeout_ms: u32) -> bool {
        let mut stable = 0;
        for _ in 0..timeout_ms + BUSY_STABLE_MS {
            stable = if self.bus.busy_high() { stable + 1 } else { 0 };
            if stable >= BUSY_STABLE_MS {
                return true;
            }
            self.bus.delay_ms(1);
        }
        false
    }

    /// Czekaj na BUSY = HIGH po komendzie panelu czterokolorowego.
    fn wait_high(&mut self, timeout_ms: u32) -> Result<(), PanelError> {
        for _ in 0..timeout_ms {
            self.bus.delay_ms(1);
            if self.bus.busy_high() {
                return Ok(());
            }
        }
        Err(PanelError::BusyTimeout)
    }

    /// Wylacz wysokie napiecie. Po zwroconej liczbie milisekund trzeba wywolac
    /// [`Self::power_off`]; do tego czasu nie wolno zaczac kolejnego obrazu.
    #[must_use]
    pub fn finish(&mut self) -> u32 {
        if self.generation == Some(Generation::Bwry) {
            self.command_held(0x02, &[0x00]);
            let _ = self.wait_high(5_000);
            self.command_held(0x00, &[0x07, 0x2B, 0x01]);
            self.bus.delay_ms(400);
            self.command_held(0xFF, &[0xA5]);
            self.command_held(0xEE, &[0xA0, 0x1E]);
            self.bus.delay_ms(4);
            self.command_held(0xEE, &[0x00, 0x00]);
            self.bus.delay_ms(3);
            self.command_held(0xFF, &[0xE3]);
            return BWRY_DISCHARGE_MS;
        }
        let _ = self.wait_ready(5_000);
        self.command(0x09, &[0x7F]);
        self.command(0x05, &[0x3D]);
        self.command(0x09, &[0x7E]);
        self.bus.delay_ms(match self.generation {
            Some(Generation::G06) => 60,
            _ => 15,
        });
        self.command(0x09, &[0x00]);
        0
    }

    /// Odetnij zasilanie panelu po [`Self::finish`].
    pub fn power_off(&mut self) {
        self.power_down();
    }

    /// Przed restartem procesora: poczekaj na koniec odswiezania
    /// (`refreshing`), wylacz wysokie napiecie i odetnij panel. Gdy
    /// [`Self::finish`] juz bylo, zostaje samo rozladowanie. Blokuje najwyzej
    /// ok. 77 s, czyli krocej niz watchdog.
    pub fn settle(&mut self, refreshing: bool) {
        // Przerwana komenda mogla zostawic CS w LOW.
        self.bus.select(true);
        let rest = if refreshing {
            let _ = self.wait_ready(REFRESH_BLIND_MS);
            self.finish()
        } else {
            BWRY_DISCHARGE_MS
        };
        self.bus.delay_ms(rest);
        self.power_off();
    }
}

/// Rozpoznaj generacje i sprawdz, ze DUW opisuje 720 linii po 32 bajty.
pub fn classify_otp(otp: &[u8; OTP_LEN]) -> Option<Generation> {
    let d = &otp[DUW..DUW + 6];
    let first = i32::from(u16::from_le_bytes([d[2], d[3]]));
    let last = i32::from(u16::from_le_bytes([d[4], d[5]]));
    let bytes = usize::from(d[1].abs_diff(d[0])) + 1;
    if last - first + 1 != LINES as i32 || bytes != PLANE_LINE_BYTES {
        return None;
    }
    match otp[0] {
        0x17 if d[0] < d[1] => Some(Generation::G0),
        0x16 if d[0] > d[1] => Some(Generation::G06),
        _ => None,
    }
}

pub fn temperature_code(generation: Generation, celsius: i16) -> u8 {
    let celsius = i32::from(celsius);
    match generation {
        Generation::G0 => (0x50 + celsius * 2).clamp(0, 0xFE) as u8,
        _ => (0x28 + celsius).clamp(0x19, 0x64) as u8,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Event {
        Power(bool),
        Reset(bool),
        Command(u8, Vec<u8>),
        Ms(u32),
        Us(u32),
    }

    /// Model panelu: sklada bajty w komendy wedlug CS i DC.
    pub struct MockBus {
        pub events: Vec<Event>,
        otp: [u8; OTP_LEN],
        id: [u8; 3],
        powered: bool,
        selected: bool,
        dc: bool,
        current: Option<u8>,
        reading: Vec<u8>,
        pub busy: bool,
        pub temperature: [u8; 2],
        /// Komendy wyslane bez podniesienia CS od poprzedniej.
        joined: Vec<u8>,
    }

    impl MockBus {
        pub fn new(otp: [u8; OTP_LEN], id: [u8; 3]) -> Self {
            Self { events: vec![], otp, id, powered: false, selected: false, dc: false, current: None, reading: vec![], busy: true, temperature: [24, 0], joined: vec![] }
        }
    }

    impl PanelBus for MockBus {
        fn power(&mut self, on: bool) {
            if !on {
                assert!(!self.dc && self.selected, "linie musza byc LOW przed odcieciem");
            }
            self.powered = on;
            self.events.push(Event::Power(on));
        }
        fn reset(&mut self, high: bool) {
            assert!(self.powered);
            self.events.push(Event::Reset(high));
        }
        fn select(&mut self, high: bool) {
            assert!(self.powered);
            if high {
                self.current = None;
            }
            self.selected = !high;
        }
        fn data_command(&mut self, high: bool) {
            assert!(self.powered);
            self.dc = high;
        }
        fn write(&mut self, bytes: &[u8]) {
            assert!(self.powered && self.selected);
            if !self.dc {
                assert_eq!(bytes.len(), 1);
                if self.current.is_some() {
                    self.joined.push(bytes[0]);
                }
                self.current = Some(bytes[0]);
                self.reading = match bytes[0] {
                    0x40 => self.temperature.to_vec(),
                    0x92 => [&[0u8][..], &self.otp].concat(),
                    0xB9 => [&[0u8][..], &self.otp].concat(),
                    0x70 => self.id.to_vec(),
                    _ => vec![],
                };
                self.events.push(Event::Command(bytes[0], vec![]));
            } else {
                let Some(Event::Command(index, data)) = self
                    .events
                    .iter_mut()
                    .rev()
                    .find(|e| matches!(e, Event::Command(..)))
                else {
                    panic!("dane bez komendy")
                };
                assert!(self.current.is_none() || Some(*index) == self.current);
                data.extend_from_slice(bytes);
            }
        }
        fn read(&mut self, out: &mut [u8]) {
            assert!(self.selected && self.dc);
            let rest = self.reading.split_off(out.len());
            out.copy_from_slice(&self.reading);
            self.reading = rest;
        }
        fn busy_high(&mut self) -> bool {
            self.busy
        }
        fn delay_ms(&mut self, ms: u32) {
            self.events.push(Event::Ms(ms));
        }
        fn delay_us(&mut self, us: u32) {
            self.events.push(Event::Us(us));
        }
    }

    pub fn otp(generation: Generation) -> [u8; OTP_LEN] {
        let mut otp = [0u8; OTP_LEN];
        for (i, byte) in otp.iter_mut().enumerate() {
            *byte = i as u8;
        }
        let duw: [u8; 6] = match generation {
            Generation::G0 => [0, 31, 80, 0, 0x1F, 0x03],
            _ => [31, 0, 80, 0, 0x1F, 0x03],
        };
        otp[0] = if generation == Generation::G0 { 0x17 } else { 0x16 };
        otp[DUW..DUW + 6].copy_from_slice(&duw);
        // Etap 1: format 1 (ms), etap 2: format 2, etapy 3 i 4: puste.
        otp[SOFTSTART..SOFTSTART + 8].copy_from_slice(&[0x82, 10, 20, 1, 2, 0x1F, 0x9F, 0x83]);
        otp[SOFTSTART + 8..SOFTSTART + 16].copy_from_slice(&[0x01, 0x7F, 0x3F, 0x85, 0x07, 0, 0, 0]);
        otp[SOFTSTART + 16..SOFTSTART + 32].fill(0);
        otp[PANEL_TEXT].copy_from_slice(b"S12581JS0G12AB");
        otp
    }

    fn epd(generation: Generation) -> Epd<MockBus> {
        let id = if generation == Generation::G0 { ID_0G } else { ID_06 };
        let mut epd = Epd::new(MockBus::new(otp(generation), id));
        assert_eq!(epd.probe(), Ok(generation));
        epd
    }

    fn commands(epd: &Epd<MockBus>) -> Vec<(u8, Vec<u8>)> {
        epd.bus
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Command(index, data) => Some((*index, data.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn probe_reads_otp_and_leaves_the_panel_off() {
        let epd = epd(Generation::G0);
        assert_eq!(&epd.panel_text(), b"S12581JS0G12AB");
        assert_eq!(commands(&epd), [(0x70, vec![]), (0xB9, vec![])]);
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
    }

    #[test]
    fn unknown_panels_are_refused_before_high_voltage() {
        let mut bad = Epd::new(MockBus::new([0xFF; OTP_LEN], [0xFF; 3]));
        assert_eq!(bad.probe(), Err(PanelError::UnknownOtp));
        assert_eq!(bad.start(25, |_, _| Ok(())), Err(PanelError::UnknownOtp));
        let mut other = Epd::new(MockBus::new(otp(Generation::G0), ID_06));
        assert_eq!(other.probe(), Err(PanelError::UnknownId));
        assert!(!commands(&other).iter().any(|(c, _)| *c == 0x05));
    }

    #[test]
    fn refresh_sequence_0g() {
        let mut epd = epd(Generation::G0);
        epd.bus.events.clear();
        let mut passes = 0;
        epd.start(25, |line, out| {
            passes += usize::from(line == 0);
            // Linie parzyste czarne, nieparzyste czerwone.
            out.fill(if line % 2 == 0 { 0x00 } else { 0xFF });
            Ok(())
        })
        .unwrap();
        assert_eq!(passes, 2);
        let sent = commands(&epd);
        let order: Vec<u8> = sent.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            order,
            [
                0x01, 0x13, 0x90, 0x12, 0x10, 0x12, 0x11, 0x05, 0x05, 0xD8, 0xD6, 0xA7, 0xA7,
                0x44, 0x45, 0xA7, 0xA7, 0x44, 0x45, 0xA7, 0xA7, 0x60, 0x61, 0x02, // OTP
                0x09, 0x51, 0x09, 0x09, 0x51, 0x09, // format 1, dwa powtorzenia
                0x09, 0x09, // format 2
                0x15,
            ]
        );
        assert_eq!(sent[0].1, [0x10]);
        assert_eq!(sent[1].1, [0, 31, 80, 0, 0x1F, 0x03]);
        assert_eq!(sent[2].1, [0x0C, 0x0D, 0x0E, 0x0F]);
        assert_eq!(sent[3].1, [0x12, 0x13, 0x14]);
        for (at, even, odd) in [(4, 0xFFu8, 0u8), (6, 0, 0xFF)] {
            assert_eq!(sent[at].1.len(), LINES * PLANE_LINE_BYTES);
            assert_eq!((sent[at].1[32 * 104], sent[at].1[32 * 105]), (even, odd));
        }
        assert_eq!(sent[18], (0x45, vec![0x82])); // 25 C
        assert_eq!(sent[25], (0x51, vec![11, 22]));
        assert_eq!(sent[28], (0x51, vec![12, 24]));
        assert_eq!(sent.last().unwrap(), &(0x15, vec![0x3C]));
        assert!(epd.bus.events.contains(&Event::Us(70)));

        epd.bus.events.clear();
        assert_eq!(epd.finish(), 0);
        epd.power_off();
        let sent = commands(&epd);
        assert_eq!(
            sent,
            [(0x09, vec![0x7F]), (0x05, vec![0x3D]), (0x09, vec![0x7E]), (0x09, vec![0x00])]
        );
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
    }

    #[test]
    fn refresh_sequence_06_differs_where_documented() {
        let mut epd = epd(Generation::G06);
        epd.bus.events.clear();
        epd.start(25, |_, _| Ok(())).unwrap();
        let sent = commands(&epd);
        assert_eq!(sent[0], (0x01, vec![0x10, 0x00]));
        assert_eq!(sent[18], (0x45, vec![0x41]));
        assert_eq!(sent[24], (0x03, vec![0x1F]));
    }

    #[test]
    fn image_error_and_stuck_busy_end_with_power_off() {
        let mut epd = epd(Generation::G0);
        epd.bus.events.clear();
        let failed = {
            let mut pass = 0;
            epd.start(25, |line, _| {
                pass += usize::from(line == 0);
                if pass == 2 && line == 5 { Err(()) } else { Ok(()) }
            })
        };
        assert_eq!(failed, Err(PanelError::Image));
        assert!(!commands(&epd).iter().any(|(c, _)| *c == 0x05), "HV mimo bledu obrazu");
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));

        epd.bus.busy = false;
        assert_eq!(epd.start(25, |_, _| Ok(())), Err(PanelError::BusyTimeout));
        assert!(!commands(&epd).iter().any(|(c, _)| *c == 0x15));
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
    }

    /// Panel bialo-czarny: druga plaszczyzna pusta, obraz pobrany raz.
    #[test]
    fn black_white_panel_reads_the_image_once() {
        let mut data = otp(Generation::G0);
        data[PANEL_TEXT.start + 6] = b'H';
        let mut epd = Epd::new(MockBus::new(data, ID_0G));
        epd.probe().unwrap();
        assert_eq!(epd.colors(), Colors::BlackWhite);
        epd.bus.events.clear();
        let mut lines = 0;
        epd.start(25, |_, out| {
            lines += 1;
            out.fill(0xFF);
            Ok(())
        })
        .unwrap();
        assert_eq!(lines, LINES);
        let sent = commands(&epd);
        assert!(sent[4].1.iter().all(|&b| b == 0xFF));
        assert_eq!(sent[6].1.len(), LINES * PLANE_LINE_BYTES);
        assert!(sent[6].1.iter().all(|&b| b == 0));
    }

    fn bwry() -> Epd<MockBus> {
        let mut data = [0u8; OTP_LEN];
        for (i, byte) in data.iter_mut().enumerate() {
            *byte = i as u8;
        }
        data[0] = 0xA5;
        // Panel bez rozszerzonego odczytu odpowiada na 0xB9 samymi FF.
        let mut epd = Epd::new(MockBus::new(data, [0x0D, 0x04, 0x01]));
        assert_eq!(epd.probe(), Ok(Generation::Bwry));
        epd
    }

    #[test]
    fn four_colour_panel_is_recognised_without_high_voltage() {
        let mut epd = bwry();
        assert_eq!(epd.colors(), Colors::BlackWhiteYellowRed);
        assert_eq!(&epd.panel_text(), b"BWRY ID 0D0401");
        assert_eq!(
            commands(&epd),
            [
                (0x70, vec![]),
                (0x70, vec![]),
                (0x90, vec![]),
                (0xA2, vec![0x00, 0x15, 0x00, 0x00, 0xE0]),
                (0x92, vec![]),
            ]
        );
        assert_eq!(epd.bus.joined, [0x90, 0xA2, 0x92], "CS musi zostac w LOW");
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
        epd.bus.otp[0] = 0xFF;
        assert_eq!(epd.probe(), Err(PanelError::UnknownOtp));
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
        assert_eq!(epd.start(25, |_, _| Ok(())), Err(PanelError::UnknownOtp));
    }

    /// Kolejnosc i dane jak w `ble_panel.c` projektu SESoid.
    #[test]
    fn four_colour_refresh_sequence() {
        let mut epd = bwry();
        epd.bus.events.clear();
        epd.bus.joined.clear();
        epd.start(30, |line, out| {
            out.fill(line as u8);
            Ok(())
        })
        .unwrap();
        let sent = commands(&epd);
        let r = |from: u8, len: u8| (from..from + len).collect::<Vec<u8>>();
        let expected = [
            (0x40, vec![]),
            (0xE6, vec![24]),
            (0xE0, vec![0x02]),
            (0xA5, vec![]),
            (0x01, r(16, 1)),
            (0x00, r(26, 2)),
            (0x61, r(19, 4)),
            (0x00, r(17, 2)),
            (0x06, r(23, 3)),
            (0x03, r(30, 3)),
            (0xE7, r(33, 1)),
            (0x65, r(34, 4)),
            (0x30, r(38, 1)),
            (0x50, r(39, 1)),
            (0x60, r(40, 2)),
            (0xE3, r(42, 1)),
            (0xFF, vec![0xA5]),
            (0xEF, r(43, 8)),
            (0xDC, r(59, 1)),
            (0xDD, r(60, 1)),
            (0xDE, r(61, 1)),
            (0xE8, r(62, 1)),
            (0xDA, r(63, 1)),
            (0xFF, vec![0xE3]),
            (0xE9, vec![0x01]),
        ];
        assert_eq!(sent[..expected.len()], expected);
        let rest = &sent[expected.len()..];
        assert_eq!(rest[0].0, 0x10);
        assert_eq!(rest[0].1.len(), 46_080);
        assert_eq!(rest[0].1[64 * 300], 300u16 as u8);
        assert_eq!(rest[1..], [(0x04, vec![]), (0x12, vec![0x00])]);
        assert!(epd.bus.joined.is_empty());

        epd.bus.events.clear();
        assert_eq!(epd.finish(), 6_000);
        assert_eq!(
            commands(&epd),
            [
                (0x02, vec![0x00]),
                (0x00, vec![0x07, 0x2B, 0x01]),
                (0xFF, vec![0xA5]),
                (0xEE, vec![0xA0, 0x1E]),
                (0xEE, vec![0x00, 0x00]),
                (0xFF, vec![0xE3]),
            ]
        );
        assert!(!epd.bus.events.contains(&Event::Power(false)), "za wczesnie");
        epd.power_off();
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
    }

    /// Restart w trakcie odswiezania i w trakcie rozladowania, z nowego uchwytu.
    #[test]
    fn settle_stops_the_converter_before_power_off() {
        let off = [Event::Ms(6_000), Event::Reset(false), Event::Ms(200), Event::Power(false)];
        for busy in [true, false] {
            let mut epd = bwry();
            epd.start(25, |_, _| Ok(())).unwrap();
            epd.bus.events.clear();
            epd.bus.busy = busy;
            let mut other = Epd::resume(epd.bus, Generation::Bwry);
            other.settle(true);
            let sent: Vec<u8> = commands(&other).iter().map(|(command, _)| *command).collect();
            assert_eq!(sent, [0x02, 0x00, 0xFF, 0xEE, 0xEE, 0xFF]);
            assert!(other.bus.events.ends_with(&off));
            let blocked: u32 = other
                .bus
                .events
                .iter()
                .map(|event| if let Event::Ms(ms) = event { *ms } else { 0 })
                .sum();
            assert!(blocked < 80_000, "{blocked} ms: watchdog ma 110 s");
        }

        let mut epd = bwry();
        epd.start(25, |_, _| Ok(())).unwrap();
        let _ = epd.finish();
        epd.bus.events.clear();
        let mut other = Epd::resume(epd.bus, Generation::Bwry);
        other.settle(false);
        assert_eq!(other.bus.events, off);
    }

    #[test]
    fn four_colour_errors_end_with_power_off() {
        let mut epd = bwry();
        epd.bus.events.clear();
        assert_eq!(epd.start(25, |line, _| if line == 9 { Err(()) } else { Ok(()) }), Err(PanelError::Image));
        assert!(!commands(&epd).iter().any(|(c, _)| *c == 0x04), "przetwornica mimo bledu obrazu");
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
        epd.bus.busy = false;
        assert_eq!(epd.start(25, |_, _| Ok(())), Err(PanelError::BusyTimeout));
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
        assert_eq!(epd.probe(), Err(PanelError::BusyTimeout));
        assert_eq!(epd.bus.events.last(), Some(&Event::Power(false)));
    }

    #[test]
    fn four_colour_temperature_source() {
        for (raw, chip, used) in [
            ([24, 0], 30, 24),
            ([0, 0], 21, 21),
            ([0xFF, 0xFF], 21, 21),
            ([60, 0], 21, 21),
            ([0xFB, 0x80], 2, -5),
            ([0, 0], -40, -20),
        ] {
            let mut epd = bwry();
            epd.bus.temperature = raw;
            epd.bus.events.clear();
            epd.start(chip, |_, _| Ok(())).unwrap();
            assert_eq!(commands(&epd)[1], (0xE6, vec![used as i8 as u8]), "{raw:?} {chip}");
        }
    }

    #[test]
    fn temperature_codes() {
        assert_eq!(temperature_code(Generation::G0, 25), 0x82);
        assert_eq!(temperature_code(Generation::G0, -60), 0);
        assert_eq!(temperature_code(Generation::G0, 120), 0xFE);
        assert_eq!(temperature_code(Generation::G06, 25), 0x41);
        assert_eq!(temperature_code(Generation::G06, -40), 0x19);
        assert_eq!(temperature_code(Generation::G06, 90), 0x64);
    }
}
