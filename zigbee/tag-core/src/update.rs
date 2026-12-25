//! Wymiana programu: dwa banki w pamieci zewnetrznej i decyzje programu
//! startowego.
//!
//! ```text
//! pamiec zewnetrzna
//!   bank 0  0x00000..0x30000
//!   bank 1  0x30000..0x60000
//!     sektor 0   wpis banku: znacznik, numer kolejny, dlugosc, CRC, stany
//!     sektor 1.. paczka: naglowek 40 B i program spakowany DEFLATE
//! pamiec procesora
//!   0x00000  program startowy (jedna strona 8 KB)
//!   0x02000  program etykiety
//!   0x3C000  klucze sieci
//! ```
//!
//! Wpis banku powstaje dopiero po pobraniu i sprawdzeniu calej paczki.
//! Program startowy instaluje najnowszy bank, a stany zapisuje po wykonaniu
//! kroku, wiec zanik zasilania w dowolnej chwili powoduje tylko powtorzenie.
//! Nowy program jest na probie, dopoki nie potwierdzi, ze dziala w sieci. Gdy
//! po instalacji i jeszcze [`TRIAL_BOOTS`] startach tego nie zrobi, nastepny
//! start przywraca poprzedni bank.

use crate::crc::{Crc32, crc32};
use crate::inflate::{Inflate, WINDOW};
use crate::store::{Nor, PAGE, SECTOR};

pub const BANK_SIZE: u32 = 0x3_0000;
pub const BANKS: [u32; 2] = [0, BANK_SIZE];
/// Najwieksza paczka: bank bez sektora z wpisem.
pub const MAX_PACKAGE: u32 = BANK_SIZE - SECTOR;
pub const TRIAL_BOOTS: u32 = 3;

/// Strona pamieci procesora.
pub const PROGRAM_PAGE: u32 = WINDOW as u32;
/// Program startowy zajmuje jedna strone.
pub const PROGRAM_START: u32 = PROGRAM_PAGE;
pub const PROGRAM_END: u32 = 0x3_C000;
pub const PROGRAM_SIZE: u32 = PROGRAM_END - PROGRAM_START;
const RAM: core::ops::RangeInclusive<u32> = 0x2000_1000..=0x2000_8000;

const RECORD_MAGIC: u32 = 0x3155_4D49; // "IMU1"
const RECORD: usize = 16;
const INSTALLED: u32 = 0x40;
const CONFIRMED: u32 = 0x44;
const FAILED: u32 = 0x48;
/// Po FAILED: poprzedni program wrocil na miejsce albo nie bylo czego cofac.
const SETTLED: u32 = 0x4C;
const ATTEMPTS: u32 = 0x50;

pub const PACKAGE_MAGIC: [u8; 8] = *b"IMTAGFW\x01";
/// Plytka RFRTx035B.
pub const BOARD: u32 = 0x035B;
pub const PACKAGE_HEADER: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Package {
    raw_length: u32,
    raw_crc: u32,
    packed_length: u32,
    packed_crc: u32,
}

impl Package {
    fn parse(bytes: &[u8; PACKAGE_HEADER], length: u32) -> Option<Self> {
        let word = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let package = Self {
            raw_length: word(12),
            raw_crc: word(16),
            packed_length: word(20),
            packed_crc: word(24),
        };
        // Slowo 28 to numer wersji, tylko do odczytu przez narzedzia.
        (bytes[..8] == PACKAGE_MAGIC
            && word(8) == BOARD
            && word(36) == crc32(&bytes[..36])
            && (8..=PROGRAM_SIZE).contains(&package.raw_length)
            && package.packed_length.checked_add(PACKAGE_HEADER as u32) == Some(length)
            && length <= MAX_PACKAGE)
            .then_some(package)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    bank: usize,
    sequence: u32,
    length: u32,
    installed: bool,
    confirmed: bool,
    failed: bool,
    settled: bool,
    attempts: u32,
}

impl Record {
    fn read<F: Nor>(flash: &mut F, bank: usize) -> Option<Self> {
        let mut bytes = [0u8; ATTEMPTS as usize + 4];
        flash.read(BANKS[bank], &mut bytes).ok()?;
        let word = |at: u32| {
            let at = at as usize;
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        if word(0) != RECORD_MAGIC || word(12) != crc32(&bytes[..12]) {
            return None;
        }
        // Przerwany zapis stanu moze skasowac tylko czesc bitow; slowo
        // liczy sie od pierwszego skasowanego, a krok da sie powtorzyc.
        let set = |at| word(at) != u32::MAX;
        Some(Self {
            bank,
            sequence: word(4),
            length: word(8),
            installed: set(INSTALLED),
            confirmed: set(CONFIRMED),
            failed: set(FAILED),
            settled: set(SETTLED),
            attempts: word(ATTEMPTS).count_zeros(),
        })
    }

    fn mark<F: Nor>(&self, flash: &mut F, state: u32) -> Result<(), ()> {
        flash.program(BANKS[self.bank] + state, &[0; 4])
    }

    /// Bank z programem, ktory jest teraz w procesorze.
    const fn running(&self) -> bool {
        self.installed && !self.failed
    }
}

/// Najnowszy wpis i drugi, jesli tez jest poprawny.
fn records<F: Nor>(flash: &mut F) -> (Option<Record>, Option<Record>) {
    match (Record::read(flash, 0), Record::read(flash, 1)) {
        (Some(a), Some(b)) if b.sequence.wrapping_sub(a.sequence) as i32 > 0 => (Some(b), Some(a)),
        (None, b) => (b, None),
        (a, b) => (a, b),
    }
}

/// Stan ostatniej aktualizacji, dla `tag status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Progress {
    /// Zadnej jeszcze nie bylo.
    None = 0,
    /// Czeka na instalacje przy najblizszym starcie.
    Pending = 1,
    /// Zainstalowana, jeszcze bez potwierdzenia.
    Trial = 2,
    Confirmed = 3,
    /// Odrzucona; dziala poprzedni program.
    Failed = 4,
}

pub fn progress<F: Nor>(flash: &mut F) -> Progress {
    match records(flash).0 {
        None => Progress::None,
        Some(Record { failed: true, .. }) => Progress::Failed,
        Some(Record { confirmed: true, .. }) => Progress::Confirmed,
        Some(Record { installed: true, .. }) => Progress::Trial,
        Some(_) => Progress::Pending,
    }
}

/// Nowy program dziala w sieci: koniec proby.
pub fn confirm<F: Nor>(flash: &mut F) -> Result<(), ()> {
    match records(flash).0 {
        Some(record) if record.running() && !record.confirmed => record.mark(flash, CONFIRMED),
        _ => Ok(()),
    }
}

/// Zapis pobieranej paczki do banku, ktorego nie uzywa dzialajacy program.
pub struct Staging {
    bank: usize,
    sequence: u32,
    written: u32,
    open: bool,
}

impl Staging {
    pub const fn new() -> Self {
        Self { bank: 0, sequence: 0, written: 0, open: false }
    }

    pub fn begin<F: Nor>(&mut self, flash: &mut F) -> Result<(), ()> {
        let newest = records(flash).0;
        *self = Self {
            bank: newest.map_or(0, |record| if record.running() { 1 - record.bank } else { record.bank }),
            sequence: newest.map_or(1, |record| record.sequence.wrapping_add(1)),
            written: 0,
            open: false,
        };
        // Najpierw znika wpis: od tej chwili bank jest pusty.
        flash.erase_sector(BANKS[self.bank])?;
        self.open = true;
        Ok(())
    }

    /// Kolejny fragment. Sektory sa kasowane dopiero, gdy sa potrzebne.
    pub fn write<F: Nor>(&mut self, flash: &mut F, offset: u32, mut data: &[u8]) -> Result<(), ()> {
        if !self.open || offset != self.written || data.len() as u32 > MAX_PACKAGE - offset {
            return Err(());
        }
        while !data.is_empty() {
            let address = BANKS[self.bank] + SECTOR + self.written;
            if address % SECTOR == 0 {
                flash.erase_sector(address)?;
            }
            let (part, rest) = data.split_at(data.len().min((PAGE - address % PAGE) as usize));
            flash.program(address, part)?;
            self.written += part.len() as u32;
            data = rest;
        }
        Ok(())
    }

    /// Czy paczka jest cala, dla tej plytki i bez bledow.
    pub fn verify<F: Nor>(&self, flash: &mut F, length: u32) -> Result<(), ()> {
        if !self.open || length != self.written {
            return Err(());
        }
        package(flash, self.bank, length).map(|_| ()).ok_or(())
    }

    /// Zapisz wpis banku; program startowy zainstaluje go po resecie.
    pub fn commit<F: Nor>(&mut self, flash: &mut F) -> Result<(), ()> {
        self.verify(flash, self.written)?;
        self.open = false;
        let mut bytes = [0u8; RECORD];
        for (target, value) in bytes.chunks_exact_mut(4).zip([RECORD_MAGIC, self.sequence, self.written]) {
            target.copy_from_slice(&value.to_le_bytes());
        }
        let crc = crc32(&bytes[..12]);
        bytes[12..].copy_from_slice(&crc.to_le_bytes());
        flash.program(BANKS[self.bank], &bytes)
    }
}

/// Naglowek paczki, jesli jest poprawny i zgadza sie CRC spakowanych danych.
fn package<F: Nor>(flash: &mut F, bank: usize, length: u32) -> Option<Package> {
    let start = BANKS[bank] + SECTOR;
    let mut header = [0u8; PACKAGE_HEADER];
    flash.read(start, &mut header).ok()?;
    let package = Package::parse(&header, length)?;
    let mut crc = Crc32::new();
    let mut buffer = [0u8; 128];
    let mut at = PACKAGE_HEADER as u32;
    while at < length {
        let part = &mut buffer[..(length - at).min(128) as usize];
        flash.read(start + at, part).ok()?;
        crc.update(part);
        at += part.len() as u32;
    }
    (crc.finish() == package.packed_crc).then_some(package)
}

/// Pamiec procesora z programem etykiety; adresy od [`PROGRAM_START`].
pub trait Program {
    /// Skasuj strone i zapisz ja (dane moga byc krotsze niz strona).
    fn write_page(&mut self, offset: u32, data: &[u8]) -> Result<(), ()>;
    fn crc(&mut self, length: u32) -> u32;
}

/// Wektor startowy wskazuje na RAM i na kod programu.
pub fn vectors_valid(stack: u32, reset: u32) -> bool {
    stack % 4 == 0 && RAM.contains(&stack) && reset & 1 == 1 && (PROGRAM_START..PROGRAM_END).contains(&reset)
}

/// Wynik pracy programu startowego.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boot {
    /// Program w procesorze jest caly, mozna go uruchomic.
    Ready,
    /// Zapis sie nie udal, program jest niekompletny. Nastepny start
    /// sprobuje jeszcze raz.
    Incomplete,
}

/// Rozpakuj paczke, oddajac kolejne strony do `page`.
fn unpack<F: Nor>(
    flash: &mut F,
    record: Record,
    package: &Package,
    inflate: &mut Inflate,
    page: &mut dyn FnMut(u32, &[u8]) -> bool,
) -> bool {
    let start = BANKS[record.bank] + SECTOR;
    let mut at = PACKAGE_HEADER as u32;
    let mut buffer = [0u8; 128];
    let (mut index, mut filled) = (0usize, 0usize);
    let mut next = || {
        if index == filled {
            let size = (record.length - at).min(128) as usize;
            if size == 0 || flash.read(start + at, &mut buffer[..size]).is_err() {
                return None;
            }
            at += size as u32;
            (index, filled) = (0, size);
        }
        index += 1;
        Some(buffer[index - 1])
    };
    let mut offset = 0;
    let mut crc = Crc32::new();
    let mut store = |data: &[u8]| {
        if data.len() as u32 > package.raw_length - offset {
            return false;
        }
        crc.update(data);
        let done = page(offset, data);
        offset += data.len() as u32;
        done
    };
    let length = inflate.run(&mut next, &mut store);
    length == Ok(package.raw_length as usize) && crc.finish() == package.raw_crc
}

/// Sprawdz caly bank bez zapisywania programu.
fn check<F: Nor>(flash: &mut F, record: Record, inflate: &mut Inflate) -> Option<Package> {
    let package = package(flash, record.bank, record.length)?;
    unpack(flash, record, &package, inflate, &mut |offset, data| {
        let word = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        offset != 0 || (data.len() >= 8 && vectors_valid(word(0), word(4)))
    })
    .then_some(package)
}

fn install<F: Nor, P: Program>(
    flash: &mut F,
    program: &mut P,
    record: Record,
    package: &Package,
    inflate: &mut Inflate,
) -> bool {
    (0..3).any(|_| {
        unpack(flash, record, package, inflate, &mut |offset, data| {
            program.write_page(offset, data).is_ok()
        }) && program.crc(package.raw_length) == package.raw_crc
    })
}

/// Praca programu startowego przy kazdym starcie. Zwykle konczy sie na
/// odczycie dwoch wpisow.
pub fn boot<F: Nor, P: Program>(flash: &mut F, program: &mut P, inflate: &mut Inflate) -> Boot {
    let (Some(new), old) = records(flash) else {
        return Boot::Ready;
    };
    let mut rolling_back = new.failed && !new.settled;
    if !new.installed && !new.failed {
        let Some(package) = check(flash, new, inflate) else {
            // Program w procesorze jest nietkniety i zostaje.
            let _ = new.mark(flash, SETTLED);
            let _ = new.mark(flash, FAILED);
            return Boot::Ready;
        };
        if !install(flash, program, new, &package, inflate) {
            return Boot::Incomplete;
        }
        let _ = new.mark(flash, INSTALLED);
        return Boot::Ready;
    }
    if new.running() && !new.confirmed {
        let same = package(flash, new.bank, new.length)
            .is_some_and(|package| program.crc(package.raw_length) == package.raw_crc);
        if !same {
            // Ktos wgral kablem inny program: tej proby juz nie ma.
            let _ = new.mark(flash, CONFIRMED);
        } else if new.attempts < TRIAL_BOOTS {
            let _ = flash.program(
                BANKS[new.bank] + ATTEMPTS,
                &(u32::MAX << (new.attempts + 1)).to_le_bytes(),
            );
        } else if old.is_some_and(|old| old.confirmed) {
            rolling_back = true;
        }
    }
    if rolling_back {
        // Bez poprawnego poprzedniego programu zostaje nowy.
        let previous = old.and_then(|old| Some((old, check(flash, old, inflate)?)));
        let (source, package) = match previous {
            Some(found) => found,
            None if !new.failed => return Boot::Ready,
            None => match check(flash, new, inflate) {
                Some(package) => (new, package),
                None => return Boot::Incomplete,
            },
        };
        let _ = new.mark(flash, FAILED);
        if !install(flash, program, source, &package, inflate) {
            return Boot::Incomplete;
        }
        let _ = new.mark(flash, SETTLED);
    }
    Boot::Ready
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pamieci etykiety. Po `power` zapisach zasilanie zanika w polowie
    /// kolejnego i nic juz nie dziala.
    struct Tag {
        flash: Vec<u8>,
        program: Vec<u8>,
        power: usize,
        writes: usize,
    }

    #[derive(Clone, Copy)]
    struct Handle(*mut Tag);

    impl Handle {
        fn tag(&mut self) -> &mut Tag {
            // SAFETY: test jednowatkowy, uchwyty nie wychodza poza niego.
            unsafe { &mut *self.0 }
        }

        /// Ile z `length` bajtow zdazy sie zapisac.
        fn spend(&mut self, length: usize) -> (usize, Result<(), ()>) {
            let tag = self.tag();
            tag.writes += 1;
            if tag.power == 0 {
                return (0, Err(()));
            }
            tag.power -= 1;
            if tag.power == 0 { (length / 2, Err(())) } else { (length, Ok(())) }
        }
    }

    impl Nor for Handle {
        fn read(&mut self, address: u32, out: &mut [u8]) -> Result<(), ()> {
            if self.tag().power == 0 {
                return Err(());
            }
            let at = address as usize;
            out.copy_from_slice(&self.tag().flash[at..at + out.len()]);
            Ok(())
        }

        fn program(&mut self, address: u32, data: &[u8]) -> Result<(), ()> {
            assert!(address % PAGE + data.len() as u32 <= PAGE);
            let (length, result) = self.spend(data.len());
            for (cell, &value) in self.tag().flash[address as usize..].iter_mut().zip(&data[..length]) {
                assert_eq!(*cell & value, value, "zapis bez kasowania");
                *cell &= value;
            }
            result
        }

        fn erase_sector(&mut self, address: u32) -> Result<(), ()> {
            assert_eq!(address % SECTOR, 0);
            let (length, result) = self.spend(SECTOR as usize);
            self.tag().flash[address as usize..][..length].fill(0xFF);
            result
        }
    }

    impl Program for Handle {
        fn write_page(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
            assert_eq!(offset % PROGRAM_PAGE, 0);
            let (length, result) = self.spend(data.len());
            let page = &mut self.tag().program[offset as usize..][..PROGRAM_PAGE as usize];
            page.fill(0xFF);
            page[..length].copy_from_slice(&data[..length]);
            result
        }

        fn crc(&mut self, length: u32) -> u32 {
            if self.tag().power == 0 { 0 } else { crc32(&self.tag().program[..length as usize]) }
        }
    }

    impl Tag {
        fn new() -> Self {
            let mut tag = Self {
                flash: vec![0x5A; 512 * 1024],
                program: vec![0xFF; PROGRAM_SIZE as usize],
                power: usize::MAX,
                writes: 0,
            };
            tag.program[..30_000].copy_from_slice(&image(0));
            tag
        }

        fn handle(&mut self) -> Handle {
            Handle(self)
        }

        fn stage(&mut self, package: &[u8]) -> Result<(), ()> {
            let mut flash = self.handle();
            let mut staging = Staging::new();
            staging.begin(&mut flash)?;
            for (index, part) in package.chunks(48).enumerate() {
                staging.write(&mut flash, index as u32 * 48, part)?;
            }
            staging.verify(&mut flash, package.len() as u32)?;
            staging.commit(&mut flash)
        }

        fn start(&mut self) -> Boot {
            boot(&mut self.handle(), &mut self.handle(), &mut Box::new(Inflate::new()))
        }

        fn runs(&self, number: u8) -> bool {
            self.program[..30_000] == image(number)
        }

        fn progress(&mut self) -> Progress {
            progress(&mut self.handle())
        }
    }

    /// Udawany program: wektor startowy i zmieniajaca sie tresc.
    fn image(number: u8) -> Vec<u8> {
        let mut out = vec![];
        out.extend(0x2000_8000u32.to_le_bytes());
        out.extend(0x0000_2141u32.to_le_bytes());
        out.extend((8..30_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8 ^ number));
        out
    }

    pub fn package(raw: &[u8], board: u32) -> Vec<u8> {
        // DEFLATE bez kompresji.
        let mut packed = vec![];
        let count = raw.chunks(60_000).count();
        for (index, part) in raw.chunks(60_000).enumerate() {
            packed.push(u8::from(index + 1 == count));
            packed.extend((part.len() as u16).to_le_bytes());
            packed.extend((!(part.len() as u16)).to_le_bytes());
            packed.extend(part);
        }
        let mut out = PACKAGE_MAGIC.to_vec();
        for word in [board, raw.len() as u32, crc32(raw), packed.len() as u32, crc32(&packed), 7, 0] {
            out.extend(word.to_le_bytes());
        }
        out.extend(crc32(&out).to_le_bytes());
        assert_eq!(out.len(), PACKAGE_HEADER);
        out.extend(packed);
        out
    }

    #[test]
    fn installs_confirms_and_keeps_previous() {
        let mut tag = Tag::new();
        assert_eq!((tag.start(), tag.progress()), (Boot::Ready, Progress::None));
        for number in 1..=5 {
            tag.stage(&package(&image(number), BOARD)).unwrap();
            assert_eq!(tag.progress(), Progress::Pending);
            assert!(tag.runs(number - 1));
            assert_eq!(tag.start(), Boot::Ready);
            assert!(tag.runs(number));
            assert_eq!(tag.progress(), Progress::Trial);
            confirm(&mut tag.handle()).unwrap();
            for _ in 0..10 {
                assert_eq!((tag.start(), tag.progress()), (Boot::Ready, Progress::Confirmed));
                assert!(tag.runs(number));
            }
        }
        // Obszar obrazow jest nietkniety.
        assert!(tag.flash[2 * BANK_SIZE as usize..].iter().all(|&byte| byte == 0x5A));
    }

    #[test]
    fn returns_to_previous_after_failed_trial() {
        let mut tag = Tag::new();
        // Pierwsza aktualizacja nie ma do czego wracac.
        tag.stage(&package(&image(1), BOARD)).unwrap();
        for _ in 0..10 {
            assert_eq!(tag.start(), Boot::Ready);
            assert!(tag.runs(1));
        }
        confirm(&mut tag.handle()).unwrap();
        for number in [2, 3] {
            tag.stage(&package(&image(number), BOARD)).unwrap();
            for _ in 0..=TRIAL_BOOTS {
                assert_eq!((tag.start(), tag.progress()), (Boot::Ready, Progress::Trial));
                assert!(tag.runs(number));
            }
            for _ in 0..3 {
                assert_eq!((tag.start(), tag.progress()), (Boot::Ready, Progress::Failed));
                assert!(tag.runs(1));
                confirm(&mut tag.handle()).unwrap();
            }
        }
    }

    #[test]
    fn refuses_bad_packages() {
        let mut tag = Tag::new();
        let good = package(&image(1), BOARD);
        let mut damaged = good.clone();
        damaged[20_000] ^= 1;
        assert!(tag.stage(&damaged).is_err());
        assert!(tag.stage(&good[..good.len() - 1]).is_err());
        assert!(tag.stage(&package(&image(1), BOARD + 1)).is_err());
        assert!(tag.stage(&vec![0; MAX_PACKAGE as usize + 1]).is_err());
        assert_eq!(tag.progress(), Progress::None);
        // Zly wektor startowy: wychodzi na jaw dopiero w programie startowym.
        let mut wrong = image(1);
        wrong[7] = 0x08;
        tag.stage(&package(&wrong, BOARD)).unwrap();
        for _ in 0..2 {
            assert_eq!((tag.start(), tag.progress()), (Boot::Ready, Progress::Failed));
            assert!(tag.runs(0));
        }
        tag.stage(&good).unwrap();
        assert!(tag.start() == Boot::Ready && tag.runs(1));
    }

    /// Program wgrany kablem w czasie proby zostaje.
    #[test]
    fn keeps_program_flashed_by_cable() {
        let mut tag = Tag::new();
        for number in [1, 2] {
            tag.stage(&package(&image(number), BOARD)).unwrap();
            tag.start();
            if number == 1 {
                confirm(&mut tag.handle()).unwrap();
            }
        }
        tag.program[..30_000].copy_from_slice(&image(9));
        for _ in 0..10 {
            assert_eq!(tag.start(), Boot::Ready);
            assert!(tag.runs(9));
        }
    }

    /// Zanik zasilania przy kazdym mozliwym zapisie, takze powtornie.
    #[test]
    fn survives_power_loss_at_every_write() {
        // Stan poczatkowy: 1 potwierdzony. Dalej albo instalacja 2, albo powrot z 2 do 1.
        for rollback in [false, true] {
            let prepare = || {
                let mut tag = Tag::new();
                tag.stage(&package(&image(1), BOARD)).unwrap();
                tag.start();
                confirm(&mut tag.handle()).unwrap();
                tag.stage(&package(&image(2), BOARD)).unwrap();
                if rollback {
                    for _ in 0..=TRIAL_BOOTS {
                        tag.start();
                    }
                }
                tag.writes = 0;
                tag
            };
            let expected = if rollback { 1 } else { 2 };
            let mut whole = prepare();
            whole.start();
            assert!(whole.runs(expected));
            for first in 1..=whole.writes {
                for second in [usize::MAX, 1, 2, 3, 4, 5] {
                    let mut tag = prepare();
                    for power in [first, second] {
                        tag.power = power;
                        let result = tag.start();
                        // Bez zapisu programu startowy nie moze uznac go za caly.
                        assert!(result == Boot::Incomplete || tag.runs(expected) || tag.runs(3 - expected));
                    }
                    tag.power = usize::MAX;
                    assert_eq!(tag.start(), Boot::Ready);
                    assert!(tag.runs(expected), "powrot {rollback}, zapis {first}, potem {second}");
                }
            }
        }
    }

    /// Zanik zasilania w czasie pobierania i zapisu wpisu banku.
    #[test]
    fn survives_power_loss_while_staging() {
        let mut tag = Tag::new();
        tag.stage(&package(&image(1), BOARD)).unwrap();
        tag.start();
        confirm(&mut tag.handle()).unwrap();
        let writes = {
            let before = tag.writes;
            tag.stage(&package(&image(2), BOARD)).unwrap();
            tag.writes - before
        };
        for power in (1..=writes).step_by(37).chain([writes - 1, writes]) {
            tag.power = power;
            assert!(tag.stage(&package(&image(2), BOARD)).is_err());
            tag.power = usize::MAX;
            assert_eq!(tag.start(), Boot::Ready);
            assert!(tag.runs(1), "{power}");
        }
    }
}
