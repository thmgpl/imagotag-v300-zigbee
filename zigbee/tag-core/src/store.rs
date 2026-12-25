//! Magazyn obrazow w zewnetrznym flashu SPI (Winbond W25Q40, 512 KB).
//!
//! Uzywamy tylko ostatnich 128 KB: dwa sloty po 64 KB. Nowy obraz zawsze
//! trafia do slotu, ktory NIE jest aktualnie uzywany, a naglowek jest
//! zapisywany dopiero po sprawdzeniu CRC. Przerwana wysylka nie psuje wiec
//! obrazu, ktory jest na ekranie. Pierwszych 384 KB firmware nie dotyka.

use crate::climate::{self, FORMAT_CLIMATE};
use crate::crc::{Crc32, crc32};
use crate::image::{self, Source};

pub const SECTOR: u32 = 4096;
pub const PAGE: u32 = 256;
pub const SLOT_SIZE: u32 = 64 * 1024;
pub const SLOTS: [u32; 2] = [0x6_0000, 0x7_0000];
/// Pierwszy sektor slotu to naglowek, dane zaczynaja sie w nastepnym.
pub const DATA_OFFSET: u32 = SECTOR;
/// Nieskompresowany obraz ma 46 080 B, wiec miesci sie zawsze.
pub const MAX_IMAGE: u32 = SLOT_SIZE - DATA_OFFSET;

const MAGIC: u32 = 0x3147_4154; // "TAG1"
const HEADER: usize = 24;
/// Slowo programowane na 0 po udanym narysowaniu obrazu.
const SHOWN_OFFSET: u32 = 0x40;
/// Kazda proba rysowania po starcie kasuje w tym slowie jeden bit. Limit
/// chroni slabe baterie przed petla: start, rysowanie, zanik napiecia, start.
const ATTEMPTS_OFFSET: u32 = 0x44;
const IMAGE_ATTEMPTS: u32 = 2;
/// Zapis o ekranie startowym w slocie 0: znacznik, proby, narysowany.
const SPLASH_OFFSET: u32 = 0x80;
/// `SPL1` zapisywala wersja, ktora zuzywala proby takze bez rozpoznanego panelu.
const SPLASH_MAGIC: [u8; 4] = *b"SPL2";
const SPLASH_ATTEMPTS: u32 = 3;

/// Pamiec NOR: kasowanie sektorami, programowanie w obrebie strony.
pub trait Nor {
    fn read(&mut self, address: u32, out: &mut [u8]) -> Result<(), ()>;
    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), ()>;
    fn erase_sector(&mut self, address: u32) -> Result<(), ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    pub slot: usize,
    pub sequence: u32,
    pub length: u32,
    pub crc: u32,
    pub format: u8,
    /// Obraz byl juz w calosci narysowany.
    pub shown: bool,
}

#[derive(Debug, Clone, Copy)]
struct Upload {
    slot: usize,
    length: u32,
    crc: u32,
    format: u8,
    written: u32,
    /// Adres (w slocie), do ktorego sektory sa juz skasowane.
    erased_to: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    /// Zla dlugosc albo format.
    BadHeader,
    TooLong,
    /// Fragment nie pasuje do dotychczasowej dlugosci albo tresci.
    BadOffset,
    NoUpload,
    Incomplete,
    BadCrc,
    BadImage,
    Flash,
}

pub struct ImageStore<F: Nor> {
    flash: F,
    active: Option<ImageInfo>,
    upload: Option<Upload>,
}

struct SlotSource<'a, F: Nor> {
    flash: &'a mut F,
    base: u32,
}

impl<F: Nor> Source for SlotSource<'_, F> {
    fn read(&mut self, offset: u32, out: &mut [u8]) -> Result<(), ()> {
        self.flash.read(self.base + offset, out)
    }
}

impl<F: Nor> ImageStore<F> {
    pub fn open(flash: F) -> Self {
        let mut store = Self {
            flash,
            active: None,
            upload: None,
        };
        let first = store.read_header(0);
        let second = store.read_header(1);
        store.active = match (first, second) {
            // Rosnacy licznik; roznica ze znakiem znosi przepelnienie.
            (Some(a), Some(b)) => Some(if b.sequence.wrapping_sub(a.sequence) as i32 > 0 {
                b
            } else {
                a
            }),
            (a, b) => a.or(b),
        };
        store
    }

    pub fn flash_mut(&mut self) -> &mut F {
        &mut self.flash
    }

    pub const fn active(&self) -> Option<ImageInfo> {
        self.active
    }

    pub const fn uploading(&self) -> bool {
        self.upload.is_some()
    }

    fn read_header(&mut self, slot: usize) -> Option<ImageInfo> {
        let mut header = [0u8; HEADER];
        self.flash.read(SLOTS[slot], &mut header).ok()?;
        let word = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let length = word(8);
        if word(0) != MAGIC
            || word(20) != crc32(&header[..20])
            || length == 0
            || length > MAX_IMAGE
            || !image::format_supported(header[16])
        {
            return None;
        }
        let mut shown = [0xFFu8; 4];
        self.flash.read(SLOTS[slot] + SHOWN_OFFSET, &mut shown).ok()?;
        Some(ImageInfo {
            slot,
            sequence: word(4),
            length,
            crc: word(12),
            format: header[16],
            shown: shown == [0; 4],
        })
    }

    pub fn begin(&mut self, length: u32, crc: u32, format: u8) -> Result<(), StoreError> {
        self.upload = None;
        if length == 0 || !image::format_supported(format) {
            return Err(StoreError::BadHeader);
        }
        let limit = if format == FORMAT_CLIMATE { climate::MAX_LENGTH } else { MAX_IMAGE };
        if length > limit {
            return Err(StoreError::TooLong);
        }
        let slot = self.active.map_or(0, |info| 1 - info.slot);
        // Najpierw znika naglowek, wiec slot jest niewazny az do `end`.
        self.flash
            .erase_sector(SLOTS[slot])
            .map_err(|()| StoreError::Flash)?;
        self.upload = Some(Upload {
            slot,
            length,
            crc,
            format,
            written: 0,
            erased_to: DATA_OFFSET,
        });
        Ok(())
    }

    pub fn data(&mut self, offset: u32, bytes: &[u8]) -> Result<(), StoreError> {
        let mut upload = self.upload.ok_or(StoreError::NoUpload)?;
        let end = offset
            .checked_add(bytes.len() as u32)
            .ok_or(StoreError::BadOffset)?;
        if bytes.is_empty() || end > upload.length {
            return Err(StoreError::BadOffset);
        }
        let base = SLOTS[upload.slot];
        if end <= upload.written {
            // Powtorka po zgubionym potwierdzeniu: musi byc identyczna.
            let mut stored = [0u8; 64];
            for (index, part) in bytes.chunks(64).enumerate() {
                let at = base + DATA_OFFSET + offset + index as u32 * 64;
                self.flash
                    .read(at, &mut stored[..part.len()])
                    .map_err(|()| StoreError::Flash)?;
                if stored[..part.len()] != *part {
                    return Err(StoreError::BadOffset);
                }
            }
            return Ok(());
        }
        if offset != upload.written {
            return Err(StoreError::BadOffset);
        }
        let result = self.append(&mut upload, base, bytes);
        // Po bledzie zapisu fragmentu nie wolno programowac drugi raz.
        self.upload = result.is_ok().then_some(upload);
        result
    }

    fn append(&mut self, upload: &mut Upload, base: u32, bytes: &[u8]) -> Result<(), StoreError> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let at = DATA_OFFSET + upload.written;
            if at >= upload.erased_to {
                self.flash
                    .erase_sector(base + upload.erased_to)
                    .map_err(|()| StoreError::Flash)?;
                upload.erased_to += SECTOR;
            }
            let take = rest.len().min((PAGE - at % PAGE) as usize);
            self.flash
                .program(base + at, &rest[..take])
                .map_err(|()| StoreError::Flash)?;
            upload.written += take as u32;
            rest = &rest[take..];
        }
        Ok(())
    }

    /// Sprawdz caly obraz i zrob z niego aktywny.
    pub fn end(&mut self) -> Result<ImageInfo, StoreError> {
        let upload = self.upload.ok_or(StoreError::NoUpload)?;
        if upload.written != upload.length {
            return Err(StoreError::Incomplete);
        }
        self.upload = None;
        let base = SLOTS[upload.slot];

        let mut crc = Crc32::new();
        let mut buffer = [0u8; 64];
        let mut at = 0;
        while at < upload.length {
            let take = ((upload.length - at) as usize).min(buffer.len());
            self.flash
                .read(base + DATA_OFFSET + at, &mut buffer[..take])
                .map_err(|()| StoreError::Flash)?;
            crc.update(&buffer[..take]);
            at += take as u32;
        }
        if crc.finish() != upload.crc {
            return Err(StoreError::BadCrc);
        }

        let info = ImageInfo {
            slot: upload.slot,
            sequence: self.active.map_or(1, |a| a.sequence.wrapping_add(1)),
            length: upload.length,
            crc: upload.crc,
            format: upload.format,
            shown: false,
        };
        let mut header = [0u8; HEADER];
        header[0..4].copy_from_slice(&MAGIC.to_le_bytes());
        header[4..8].copy_from_slice(&info.sequence.to_le_bytes());
        header[8..12].copy_from_slice(&info.length.to_le_bytes());
        header[12..16].copy_from_slice(&info.crc.to_le_bytes());
        header[16] = info.format;
        let check = crc32(&header[..20]);
        header[20..24].copy_from_slice(&check.to_le_bytes());
        self.flash
            .program(base, &header)
            .map_err(|()| StoreError::Flash)?;
        if self.read_header(upload.slot) != Some(info) {
            return Err(StoreError::Flash);
        }
        self.active = Some(info);
        Ok(info)
    }

    pub fn abort(&mut self) {
        self.upload = None;
    }

    /// Udostepnij dane aktywnego obrazu dekoderowi.
    pub fn with_active<T>(
        &mut self,
        f: impl FnOnce(&mut dyn Source, ImageInfo) -> T,
    ) -> Option<T> {
        let info = self.active?;
        let mut source = SlotSource {
            flash: &mut self.flash,
            base: SLOTS[info.slot] + DATA_OFFSET,
        };
        Some(f(&mut source, info))
    }

    /// Zapamietaj, ze ten obraz jest na ekranie (po restarcie nie rysujemy
    /// go drugi raz).
    pub fn mark_shown(&mut self, crc: u32) {
        if let Some(info) = &mut self.active
            && info.crc == crc
            && !info.shown
            && self
                .flash
                .program(SLOTS[info.slot] + SHOWN_OFFSET, &[0; 4])
                .is_ok()
        {
            info.shown = true;
        }
    }

    /// Po wlaczeniu zasilania: czy dokonczyc obraz, ktory nie zostal
    /// narysowany do konca.
    pub fn redraw_due(&mut self) -> bool {
        match self.active {
            Some(info) if !info.shown => {
                self.take_attempt(SLOTS[info.slot] + ATTEMPTS_OFFSET, IMAGE_ATTEMPTS)
            }
            _ => false,
        }
    }

    /// Po wlaczeniu zasilania: czy narysowac ekran startowy.
    pub fn splash_due(&mut self) -> bool {
        if self.active.is_some() || self.upload.is_some() {
            return false;
        }
        let base = SLOTS[0] + SPLASH_OFFSET;
        let mut record = [0u8; 12];
        if self.flash.read(base, &mut record).is_err() {
            return false;
        }
        if record[..4] != SPLASH_MAGIC {
            // Tresc fabryczna: slot 0 jest wolny, bo nie ma w nim obrazu.
            if self.flash.erase_sector(SLOTS[0]).is_err()
                || self.flash.program(base, &SPLASH_MAGIC).is_err()
            {
                return false;
            }
        } else if record[8..] == [0; 4] {
            return false;
        }
        self.take_attempt(base + 4, SPLASH_ATTEMPTS)
    }

    pub fn mark_splash_shown(&mut self) {
        if self.active.is_none() && self.upload.is_none() {
            let _ = self.flash.program(SLOTS[0] + SPLASH_OFFSET + 8, &[0; 4]);
        }
    }

    fn take_attempt(&mut self, address: u32, limit: u32) -> bool {
        let mut word = [0u8; 4];
        if self.flash.read(address, &mut word).is_err() {
            return false;
        }
        let value = u32::from_le_bytes(word);
        value.count_zeros() < limit
            && self
                .flash
                .program(address, &(value << 1).to_le_bytes())
                .is_ok()
    }
}

impl Source for &mut dyn Source {
    fn read(&mut self, offset: u32, out: &mut [u8]) -> Result<(), ()> {
        (**self).read(offset, out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::image::FORMAT_LZ;
    use crate::image::tests::{compress, noise};

    /// NOR z prawdziwymi ograniczeniami: bity tylko 1 -> 0, strony po 256 B.
    pub struct MockNor {
        pub data: Vec<u8>,
        pub erases: usize,
        pub fail_program: bool,
    }

    impl MockNor {
        pub fn new() -> Self {
            // Tresc fabryczna, a nie czysty flash.
            Self { data: noise(99, 512 * 1024), erases: 0, fail_program: false }
        }
    }

    impl Nor for MockNor {
        fn read(&mut self, address: u32, out: &mut [u8]) -> Result<(), ()> {
            let at = address as usize;
            out.copy_from_slice(self.data.get(at..at + out.len()).ok_or(())?);
            Ok(())
        }

        fn program(&mut self, address: u32, data: &[u8]) -> Result<(), ()> {
            if self.fail_program {
                return Err(());
            }
            assert!(address >= SLOTS[0], "zapis poza slotami");
            assert!(address % PAGE + data.len() as u32 <= PAGE, "zapis przez granice strony");
            for (cell, value) in self.data[address as usize..].iter_mut().zip(data) {
                assert_eq!(*cell & *value, *value, "programowanie nieskasowanej komorki");
                *cell &= *value;
            }
            Ok(())
        }

        fn erase_sector(&mut self, address: u32) -> Result<(), ()> {
            assert!(address >= SLOTS[0] && address % SECTOR == 0);
            self.erases += 1;
            self.data[address as usize..(address + SECTOR) as usize].fill(0xFF);
            Ok(())
        }
    }

    pub fn send<F: Nor>(store: &mut ImageStore<F>, payload: &[u8], step: usize) -> Result<ImageInfo, StoreError> {
        store.begin(payload.len() as u32, crc32(payload), FORMAT_LZ)?;
        for (index, part) in payload.chunks(step).enumerate() {
            store.data((index * step) as u32, part)?;
        }
        store.end()
    }

    #[test]
    fn upload_survives_reopen_and_alternates_slots() {
        let factory = MockNor::new().data;
        let mut store = ImageStore::open(MockNor::new());
        assert_eq!(store.active(), None);
        for round in 1..6u32 {
            let payload = noise(round, 1 + round as usize * 9_000);
            let info = send(&mut store, &payload, 52).unwrap();
            assert_eq!((info.sequence, info.slot), (round, (round as usize + 1) % 2));
            let ImageStore { flash, .. } = store;
            store = ImageStore::open(flash);
            assert_eq!(store.active(), Some(info));
            store.with_active(|source, info| {
                let mut back = vec![0; info.length as usize];
                source.read(0, &mut back).unwrap();
                assert!(back == payload);
            });
        }
        let end = SLOTS[0] as usize;
        assert!(store.flash.data[..end] == factory[..end], "dane fabryczne naruszone");
    }

    #[test]
    fn largest_image_fits_and_longer_is_refused() {
        let mut store = ImageStore::open(MockNor::new());
        send(&mut store, &noise(5, MAX_IMAGE as usize), 52).unwrap();
        assert_eq!(store.begin(MAX_IMAGE + 1, 0, 1), Err(StoreError::TooLong));
        assert_eq!(store.begin(0, 0, 1), Err(StoreError::BadHeader));
        assert_eq!(store.begin(10, 0, 4), Err(StoreError::BadHeader));
        assert_eq!(store.begin(climate::MAX_LENGTH, 0, FORMAT_CLIMATE), Ok(()));
        assert_eq!(store.begin(climate::MAX_LENGTH + 1, 0, FORMAT_CLIMATE), Err(StoreError::TooLong));
    }

    #[test]
    fn repeated_and_missing_chunks() {
        let mut store = ImageStore::open(MockNor::new());
        let payload = noise(3, 300);
        store.begin(300, crc32(&payload), 1).unwrap();
        store.data(0, &payload[..52]).unwrap();
        store.data(0, &payload[..52]).unwrap(); // powtorka
        assert_eq!(store.data(0, &payload[1..53]), Err(StoreError::BadOffset));
        assert_eq!(store.data(104, &payload[104..156]), Err(StoreError::BadOffset));
        assert_eq!(store.end(), Err(StoreError::Incomplete));
        store.data(52, &payload[52..104]).unwrap();
        assert_eq!(store.data(104, &[0; 197]), Err(StoreError::BadOffset));
        store.data(104, &payload[104..]).unwrap();
        store.end().unwrap();
        assert_eq!(store.data(0, &payload[..52]), Err(StoreError::NoUpload));
    }

    #[test]
    fn interrupted_or_corrupt_upload_keeps_the_old_image() {
        let mut store = ImageStore::open(MockNor::new());
        let old = send(&mut store, &compress(&noise(1, 900)), 52).unwrap();
        store.mark_shown(old.crc);
        // Przerwana w polowie, zanik zasilania.
        store.begin(500, 1, 1).unwrap();
        store.data(0, &[7; 52]).unwrap();
        let ImageStore { flash, .. } = store;
        let mut store = ImageStore::open(flash);
        assert_eq!(store.active(), Some(ImageInfo { shown: true, ..old }));
        // Zle CRC.
        store.begin(52, 0xDEAD_BEEF, 1).unwrap();
        store.data(0, &[7; 52]).unwrap();
        assert_eq!(store.end(), Err(StoreError::BadCrc));
        assert_eq!(store.active(), Some(ImageInfo { shown: true, ..old }));
        // Blad programowania konczy wysylke.
        store.begin(104, 1, 1).unwrap();
        store.flash.fail_program = true;
        assert_eq!(store.data(0, &[7; 52]), Err(StoreError::Flash));
        assert!(!store.uploading());
    }

    #[test]
    fn splash_record_of_the_first_version_is_replaced() {
        let mut flash = MockNor::new();
        let base = SLOTS[0] + SPLASH_OFFSET;
        flash.erase_sector(SLOTS[0]).unwrap();
        flash.program(base, b"SPL1").unwrap();
        flash.program(base + 4, &(u32::MAX << 3).to_le_bytes()).unwrap();
        let mut store = ImageStore::open(flash);
        assert_eq!((0..10).filter(|_| store.splash_due()).count(), SPLASH_ATTEMPTS as usize);
    }

    #[test]
    fn splash_is_drawn_once_and_attempts_are_limited() {
        let mut store = ImageStore::open(MockNor::new());
        assert!(store.splash_due());
        store.mark_splash_shown();
        assert!(!store.splash_due());

        let mut store = ImageStore::open(MockNor::new());
        let tries = (0..10).filter(|_| store.splash_due()).count();
        assert_eq!(tries, SPLASH_ATTEMPTS as usize);

        let info = send(&mut store, &noise(2, 100), 52).unwrap();
        assert!(!store.splash_due());
        store.mark_splash_shown();
        assert_eq!(store.active(), Some(info));
    }

    #[test]
    fn unfinished_image_is_redrawn_a_limited_number_of_times() {
        let mut store = ImageStore::open(MockNor::new());
        assert!(!store.redraw_due());
        let info = send(&mut store, &noise(2, 100), 52).unwrap();
        let tries = (0..10).filter(|_| store.redraw_due()).count();
        assert_eq!(tries, IMAGE_ATTEMPTS as usize);
        store.mark_shown(info.crc);
        let ImageStore { flash, .. } = store;
        let mut store = ImageStore::open(flash);
        assert_eq!(store.active(), Some(ImageInfo { shown: true, ..info }));
        let newer = send(&mut store, &noise(3, 100), 52).unwrap();
        assert!(store.redraw_due());
        store.mark_shown(newer.crc);
        assert!(!store.redraw_due());
    }
}
