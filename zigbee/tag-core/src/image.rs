//! Strumieniowy dekoder obrazu, linia po linii, bez bufora calego obrazu.
//!
//! Format jest taki sam jak w ZBee437, zmienia sie tylko rozmiar linii:
//! 1 = sekwencje bloku LZ4 bez naglowka ramki, okno 2048 B,
//! 2 = to samo, ale kazda linia jest XOR-em z poprzednia.
//! Format 3 to same dane, z ktorych etykieta rysuje ekran (`climate.rs`).

use crate::climate::FORMAT_CLIMATE;
use crate::{BLACK, LINE_BYTES, LINES, PLANE_LINE_BYTES, WHITE};

pub const FORMAT_LZ: u8 = 1;
pub const FORMAT_LZ_XOR: u8 = 2;
pub const WINDOW: usize = 2048;

pub const fn format_supported(format: u8) -> bool {
    matches!(format, FORMAT_LZ | FORMAT_LZ_XOR | FORMAT_CLIMATE)
}

/// Zrodlo skompresowanych bajtow (zewnetrzny flash).
pub trait Source {
    fn read(&mut self, offset: u32, out: &mut [u8]) -> Result<(), ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Blad odczytu pamieci.
    Source,
    /// Dane skonczyly sie przed koncem obrazu.
    Truncated,
    /// Odwolanie poza okno albo przed poczatek danych.
    BadOffset,
    /// Po ostatniej linii zostaly dane.
    TrailingData,
    /// Ekran klimatu z nieznana wersja albo wartoscia spoza zakresu.
    BadLayout,
}

const CHUNK: usize = 64;

/// Zajmuje ok. 2,2 KB, wiec trzymamy go na stosie tylko na czas rysowania.
pub struct Decoder<'a, S: Source> {
    source: &'a mut S,
    length: u32,
    position: u32,
    chunk: [u8; CHUNK],
    chunk_at: usize,
    chunk_len: usize,
    window: [u8; WINDOW],
    produced: u32,
    literals: u32,
    matched: u32,
    offset: usize,
    /// Kod dlugosci dopasowania z ostatniego tokenu; dopasowanie czeka na
    /// odczyt przesuniecia po literalach.
    pending_match: Option<u8>,
    xor: bool,
    previous: [u8; LINE_BYTES],
}

impl<'a, S: Source> Decoder<'a, S> {
    pub fn new(source: &'a mut S, length: u32, format: u8) -> Self {
        Self {
            source,
            length,
            position: 0,
            chunk: [0; CHUNK],
            chunk_at: 0,
            chunk_len: 0,
            window: [0; WINDOW],
            produced: 0,
            literals: 0,
            matched: 0,
            offset: 0,
            pending_match: None,
            xor: format == FORMAT_LZ_XOR,
            previous: [0; LINE_BYTES],
        }
    }

    /// Zacznij od poczatku (druga plaszczyzna panelu).
    pub fn rewind(&mut self) {
        self.position = 0;
        self.chunk_at = 0;
        self.chunk_len = 0;
        self.produced = 0;
        self.literals = 0;
        self.matched = 0;
        self.pending_match = None;
        self.previous = [0; LINE_BYTES];
    }

    /// Rozpakuj caly obraz bez rysowania i wroc na poczatek. Wywolywane
    /// przed wlaczeniem panelu, zeby uszkodzony obraz nie trafil na ekran.
    pub fn check(&mut self) -> Result<(), DecodeError> {
        self.rewind();
        let mut line = [0u8; LINE_BYTES];
        for _ in 0..LINES {
            self.next_line(&mut line)?;
        }
        self.finish()?;
        self.rewind();
        Ok(())
    }

    fn input(&mut self) -> Result<u8, DecodeError> {
        if self.chunk_at == self.chunk_len {
            let left = self.length - self.position;
            if left == 0 {
                return Err(DecodeError::Truncated);
            }
            let take = (left as usize).min(CHUNK);
            self.source
                .read(self.position, &mut self.chunk[..take])
                .map_err(|()| DecodeError::Source)?;
            self.position += take as u32;
            self.chunk_at = 0;
            self.chunk_len = take;
        }
        let byte = self.chunk[self.chunk_at];
        self.chunk_at += 1;
        Ok(byte)
    }

    fn extend(&mut self, code: u8) -> Result<u32, DecodeError> {
        let mut total = u32::from(code);
        if code == 15 {
            loop {
                let more = self.input()?;
                total = total.saturating_add(u32::from(more));
                if more != 255 {
                    break;
                }
            }
        }
        Ok(total)
    }

    fn output(&mut self) -> Result<u8, DecodeError> {
        loop {
            if self.literals != 0 {
                self.literals -= 1;
                let byte = self.input()?;
                return Ok(self.emit(byte));
            }
            if self.matched != 0 {
                self.matched -= 1;
                let at = (self.produced as usize).wrapping_sub(self.offset) & (WINDOW - 1);
                return Ok(self.emit(self.window[at]));
            }
            if let Some(code) = self.pending_match.take() {
                let low = self.input()?;
                let high = self.input()?;
                let offset = usize::from(u16::from_le_bytes([low, high]));
                if offset == 0 || offset > WINDOW || offset as u32 > self.produced {
                    return Err(DecodeError::BadOffset);
                }
                self.offset = offset;
                self.matched = self.extend(code)?.saturating_add(4);
            } else {
                let token = self.input()?;
                self.literals = self.extend(token >> 4)?;
                self.pending_match = Some(token & 15);
            }
        }
    }

    fn emit(&mut self, byte: u8) -> u8 {
        self.window[self.produced as usize & (WINDOW - 1)] = byte;
        self.produced += 1;
        byte
    }

    /// Rozpakuj nastepna linie (2 bity na piksel).
    pub fn next_line(&mut self, line: &mut [u8; LINE_BYTES]) -> Result<(), DecodeError> {
        for index in 0..LINE_BYTES {
            let mut byte = self.output()?;
            if self.xor {
                byte ^= self.previous[index];
                self.previous[index] = byte;
            }
            line[index] = byte;
        }
        Ok(())
    }

    /// Po ostatniej linii: caly strumien ma byc zuzyty.
    pub fn finish(&self) -> Result<(), DecodeError> {
        let consumed = self.position == self.length && self.chunk_at == self.chunk_len;
        if consumed && self.literals == 0 && self.matched == 0 {
            Ok(())
        } else {
            Err(DecodeError::TrailingData)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plane {
    /// Komenda 0x10, bit 1 = czarny.
    Black,
    /// Komenda 0x11, bit 1 = czerwony.
    Red,
}

/// Wytnij z linii 2-bitowej jedna plaszczyzne panelu.
///
/// Na ekranie bialo-czarno-czerwonym zolty jest rysowany jako czerwony, na
/// bialo-czarnym oba kolory sa rysowane jako czarny.
pub fn extract_plane(
    line: &[u8; LINE_BYTES],
    plane: Plane,
    has_red: bool,
    out: &mut [u8; PLANE_LINE_BYTES],
) {
    for (index, target) in out.iter_mut().enumerate() {
        let pair = u16::from_be_bytes([line[index * 2], line[index * 2 + 1]]);
        let mut bits = 0u8;
        for pixel in 0..8 {
            let color = (pair >> (14 - 2 * pixel)) as u8 & 3;
            let set = match plane {
                Plane::Black => color == BLACK || (!has_red && color != WHITE),
                Plane::Red => has_red && color >= 2,
            };
            bits = (bits << 1) | u8::from(set);
        }
        *target = bits;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::IMAGE_BYTES;

    pub struct Slice<'a>(pub &'a [u8]);

    impl Source for Slice<'_> {
        fn read(&mut self, offset: u32, out: &mut [u8]) -> Result<(), ()> {
            let start = offset as usize;
            out.copy_from_slice(self.0.get(start..start + out.len()).ok_or(())?);
            Ok(())
        }
    }

    /// Ten sam algorytm co `lzCompress` w konwerterze.
    pub fn compress(src: &[u8]) -> Vec<u8> {
        fn push_len(out: &mut Vec<u8>, mut n: usize) {
            while n >= 255 {
                out.push(255);
                n -= 255;
            }
            out.push(n as u8);
        }
        let hash = |i: usize| {
            (u32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]])
                .wrapping_mul(2_654_435_761)
                >> 20) as usize
                & 0xFFF
        };
        let mut head = vec![usize::MAX; 4096];
        let (mut out, mut anchor, mut pos) = (Vec::new(), 0, 0);
        while pos + 4 <= src.len() {
            let h = hash(pos);
            let m = head[h];
            head[h] = pos;
            if m != usize::MAX && pos - m <= WINDOW && src[m..m + 4] == src[pos..pos + 4] {
                let mut len = 4;
                while pos + len < src.len() && src[m + len] == src[pos + len] {
                    len += 1;
                }
                let lit = pos - anchor;
                out.push(((lit.min(15) as u8) << 4) | (len - 4).min(15) as u8);
                if lit >= 15 {
                    push_len(&mut out, lit - 15);
                }
                out.extend_from_slice(&src[anchor..pos]);
                out.extend_from_slice(&((pos - m) as u16).to_le_bytes());
                if len - 4 >= 15 {
                    push_len(&mut out, len - 4 - 15);
                }
                let mut i = pos + 1;
                while i < pos + len && i + 4 <= src.len() {
                    head[hash(i)] = i;
                    i += 1;
                }
                pos += len;
                anchor = pos;
                continue;
            }
            pos += 1;
        }
        let rem = src.len() - anchor;
        if rem > 0 {
            out.push((rem.min(15) as u8) << 4);
            if rem >= 15 {
                push_len(&mut out, rem - 15);
            }
            out.extend_from_slice(&src[anchor..]);
        }
        out
    }

    pub fn xor_lines(raw: &[u8]) -> Vec<u8> {
        let mut out = raw.to_vec();
        for i in LINE_BYTES..raw.len() {
            out[i] = raw[i] ^ raw[i - LINE_BYTES];
        }
        out
    }

    pub fn noise(seed: u32, len: usize) -> Vec<u8> {
        let mut x = seed | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn picture(seed: u32) -> Vec<u8> {
        // Prostokaty na bialym tle, czyli typowa etykieta, i pasek szumu.
        let mut raw = vec![0x55u8; IMAGE_BYTES];
        let mut x = seed | 1;
        for _ in 0..40 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let line = (x >> 8) as usize % LINES;
            let height = 1 + (x >> 4) as usize % 60;
            let from = (x >> 18) as usize % LINE_BYTES;
            let to = (from + 1 + (x >> 24) as usize % 20).min(LINE_BYTES);
            let color = [0x00, 0xFF, 0xAA][(x >> 28) as usize % 3];
            for l in line..(line + height).min(LINES) {
                raw[l * LINE_BYTES + from..l * LINE_BYTES + to].fill(color);
            }
        }
        let speckle = noise(seed, 20 * LINE_BYTES);
        raw[300 * LINE_BYTES..320 * LINE_BYTES].copy_from_slice(&speckle);
        raw
    }

    fn decode(data: &[u8], format: u8) -> Result<Vec<u8>, DecodeError> {
        let mut source = Slice(data);
        let mut decoder = Decoder::new(&mut source, data.len() as u32, format);
        decoder.check()?;
        let mut out = Vec::new();
        let mut line = [0u8; LINE_BYTES];
        for _ in 0..LINES {
            decoder.next_line(&mut line)?;
            out.extend_from_slice(&line);
        }
        decoder.finish()?;
        Ok(out)
    }

    #[test]
    fn both_formats_round_trip() {
        for seed in 1..30 {
            let raw = picture(seed);
            assert!(decode(&compress(&raw), FORMAT_LZ).unwrap() == raw);
            assert!(decode(&compress(&xor_lines(&raw)), FORMAT_LZ_XOR).unwrap() == raw);
        }
        for raw in [vec![0x55; IMAGE_BYTES], noise(7, IMAGE_BYTES)] {
            assert!(decode(&compress(&raw), FORMAT_LZ).unwrap() == raw);
        }
    }

    #[test]
    fn damaged_streams_are_errors_not_panics() {
        let good = compress(&picture(3));
        for cut in [0, 1, 2, 3, good.len() / 2, good.len() - 1] {
            assert!(decode(&good[..cut], FORMAT_LZ).is_err());
        }
        let mut long = good.clone();
        long.push(0);
        assert_eq!(decode(&long, FORMAT_LZ), Err(DecodeError::TrailingData));
        // Dopasowanie przed poczatek danych.
        assert_eq!(decode(&[0x10, 0x55, 9, 0], FORMAT_LZ), Err(DecodeError::BadOffset));
        assert_eq!(decode(&[0x10, 0x55, 0, 0], FORMAT_LZ), Err(DecodeError::BadOffset));
        for seed in 1..400 {
            let mut bad = good.clone();
            let at = (seed as usize * 7919) % bad.len();
            bad[at] ^= noise(seed, 1)[0] | 1;
            let _ = decode(&bad, FORMAT_LZ);
            let _ = decode(&noise(seed, 3000), FORMAT_LZ_XOR);
        }
    }

    #[test]
    fn planes_follow_the_colors() {
        let mut line = [0u8; LINE_BYTES];
        line[0] = 0b00_01_10_11; // czarny, bialy, zolty, czerwony
        line[1] = 0b01_01_01_00;
        for byte in &mut line[2..] {
            *byte = 0x55;
        }
        let mut out = [0u8; PLANE_LINE_BYTES];
        extract_plane(&line, Plane::Black, true, &mut out);
        assert_eq!((out[0], out[1]), (0b1000_0001, 0));
        extract_plane(&line, Plane::Red, true, &mut out);
        assert_eq!((out[0], out[1]), (0b0011_0000, 0));
        extract_plane(&line, Plane::Black, false, &mut out);
        assert_eq!((out[0], out[1]), (0b1011_0001, 0));
        extract_plane(&line, Plane::Red, false, &mut out);
        assert_eq!(out, [0; PLANE_LINE_BYTES]);
    }
}
