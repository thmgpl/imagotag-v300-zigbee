//! Rozpakowanie strumienia DEFLATE (RFC 1951) z oknem 8 KB.
//!
//! Okno jest zarazem buforem jednej strony pamieci procesora, wiec program
//! startowy potrzebuje na wszystko ok. 9 KB RAM-u. Pakuje `tag.py`
//! (`zlib`, okno 2^13).

pub const WINDOW: usize = 8 * 1024;
const LITERALS: usize = 288;
const DISTANCES: usize = 32;
const MAX_BITS: usize = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateError {
    /// Zrodlo sie skonczylo albo nie da sie odczytac.
    Input,
    /// Uszkodzone dane.
    Data,
    /// Odbiorca odmowil przyjecia danych.
    Output,
}

/// Kod Huffmana: liczba kodow kazdej dlugosci i symbole w kolejnosci kodow.
struct Table<const N: usize> {
    count: [u16; MAX_BITS + 1],
    symbol: [u16; N],
}

impl<const N: usize> Table<N> {
    const EMPTY: Self = Self {
        count: [0; MAX_BITS + 1],
        symbol: [0; N],
    };

    fn build(&mut self, lengths: &[u8]) -> Result<(), InflateError> {
        self.count = [0; MAX_BITS + 1];
        for &length in lengths {
            self.count[usize::from(length)] += 1;
        }
        self.count[0] = 0;
        let mut left = 1i32;
        let mut offsets = [0u16; MAX_BITS + 2];
        for bits in 1..=MAX_BITS {
            left = left * 2 - i32::from(self.count[bits]);
            // Wiecej kodow niz miejsca; zbyt malo kodow wykryje dekodowanie.
            if left < 0 {
                return Err(InflateError::Data);
            }
            offsets[bits + 1] = offsets[bits] + self.count[bits];
        }
        for (symbol, &length) in lengths.iter().enumerate() {
            if length != 0 {
                let place = &mut offsets[usize::from(length)];
                self.symbol[usize::from(*place)] = symbol as u16;
                *place += 1;
            }
        }
        Ok(())
    }
}

/// Pamiec robocza; w programie startowym statyczna.
pub struct Inflate {
    window: [u8; WINDOW],
    literals: Table<LITERALS>,
    distances: Table<DISTANCES>,
    lengths: [u8; LITERALS + DISTANCES],
}

struct Bits<'a> {
    next: &'a mut dyn FnMut() -> Option<u8>,
    hold: u32,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Result<u32, InflateError> {
        while self.count < count {
            let byte = (self.next)().ok_or(InflateError::Input)?;
            self.hold |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.hold & ((1 << count) - 1);
        self.hold >>= count;
        self.count -= count;
        Ok(value)
    }

    fn symbol<const N: usize>(&mut self, table: &Table<N>) -> Result<usize, InflateError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for &count in &table.count[1..] {
            code |= self.take(1)? as i32;
            let count = i32::from(count);
            if code - first < count {
                return Ok(usize::from(table.symbol[(index + code - first) as usize]));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(InflateError::Data)
    }
}

struct Output<'a> {
    window: &'a mut [u8; WINDOW],
    total: usize,
    page: &'a mut dyn FnMut(&[u8]) -> bool,
}

impl Output<'_> {
    fn push(&mut self, byte: u8) -> Result<(), InflateError> {
        self.window[self.total % WINDOW] = byte;
        self.total += 1;
        if self.total % WINDOW == 0 && !(self.page)(self.window) {
            return Err(InflateError::Output);
        }
        Ok(())
    }
}

impl Inflate {
    pub const fn new() -> Self {
        Self {
            window: [0; WINDOW],
            literals: Table::EMPTY,
            distances: Table::EMPTY,
            lengths: [0; LITERALS + DISTANCES],
        }
    }

    /// Rozpakuj calosc. `page` dostaje kolejne pelne strony po [`WINDOW`]
    /// bajtow i na koncu reszte. Zwraca dlugosc rozpakowanych danych.
    pub fn run(
        &mut self,
        next: &mut dyn FnMut() -> Option<u8>,
        page: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<usize, InflateError> {
        let Self { window, literals, distances, lengths } = self;
        let mut bits = Bits { next, hold: 0, count: 0 };
        let mut out = Output { window, total: 0, page };
        loop {
            let last = bits.take(1)? != 0;
            match bits.take(2)? {
                0 => stored(&mut bits, &mut out)?,
                kind @ (1 | 2) => {
                    if kind == 1 {
                        for (symbol, length) in lengths[..LITERALS].iter_mut().enumerate() {
                            *length = match symbol {
                                0..=143 => 8,
                                144..=255 => 9,
                                256..=279 => 7,
                                _ => 8,
                            };
                        }
                        literals.build(&lengths[..LITERALS])?;
                        lengths[..30].fill(5);
                        distances.build(&lengths[..30])?;
                    } else {
                        dynamic(&mut bits, literals, distances, lengths)?;
                    }
                    codes(&mut bits, &mut out, literals, distances)?;
                }
                _ => return Err(InflateError::Data),
            }
            if last {
                break;
            }
        }
        let rest = out.total % WINDOW;
        if rest != 0 && !(out.page)(&out.window[..rest]) {
            return Err(InflateError::Output);
        }
        Ok(out.total)
    }
}

fn stored(bits: &mut Bits, out: &mut Output) -> Result<(), InflateError> {
    bits.hold = 0;
    bits.count = 0;
    let length = bits.take(16)?;
    if bits.take(16)? != !length & 0xFFFF {
        return Err(InflateError::Data);
    }
    for _ in 0..length {
        out.push(bits.take(8)? as u8)?;
    }
    Ok(())
}

fn dynamic(
    bits: &mut Bits,
    literals: &mut Table<LITERALS>,
    distances: &mut Table<DISTANCES>,
    lengths: &mut [u8; LITERALS + DISTANCES],
) -> Result<(), InflateError> {
    const ORDER: [u8; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let literal_count = bits.take(5)? as usize + 257;
    let distance_count = bits.take(5)? as usize + 1;
    let code_count = bits.take(4)? as usize + 4;
    if literal_count > 286 || distance_count > 30 {
        return Err(InflateError::Data);
    }
    let mut code_lengths = [0u8; 19];
    for &place in &ORDER[..code_count] {
        code_lengths[usize::from(place)] = bits.take(3)? as u8;
    }
    literals.build(&code_lengths)?;
    let total = literal_count + distance_count;
    let mut at = 0;
    while at < total {
        let (value, repeat) = match bits.symbol(literals)? {
            16 if at > 0 => (lengths[at - 1], 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            length @ 0..=15 => (length as u8, 1),
            _ => return Err(InflateError::Data),
        };
        let end = at + repeat as usize;
        if end > total {
            return Err(InflateError::Data);
        }
        lengths[at..end].fill(value);
        at = end;
    }
    literals.build(&lengths[..literal_count])?;
    distances.build(&lengths[literal_count..total])
}

fn codes(
    bits: &mut Bits,
    out: &mut Output,
    literals: &Table<LITERALS>,
    distances: &Table<DISTANCES>,
) -> Result<(), InflateError> {
    const LENGTH_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227,
        258,
    ];
    const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const DISTANCE_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097,
        6145, 8193, 12289, 16385, 24577,
    ];
    loop {
        let symbol = bits.symbol(literals)?;
        match symbol {
            0..=255 => out.push(symbol as u8)?,
            256 => return Ok(()),
            _ => {
                let symbol = symbol - 257;
                let extra = *LENGTH_EXTRA.get(symbol).ok_or(InflateError::Data)?;
                let length = usize::from(LENGTH_BASE[symbol]) + bits.take(u32::from(extra))? as usize;
                let symbol = bits.symbol(distances)?;
                let base = *DISTANCE_BASE.get(symbol).ok_or(InflateError::Data)?;
                let extra = (symbol as u32 / 2).saturating_sub(1);
                let distance = usize::from(base) + bits.take(extra)? as usize;
                if distance > out.total || distance > WINDOW {
                    return Err(InflateError::Data);
                }
                for _ in 0..length {
                    let byte = out.window[(out.total - distance) % WINDOW];
                    out.push(byte)?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inflate(packed: &[u8]) -> Result<Vec<u8>, InflateError> {
        let mut bytes = packed.iter().copied();
        let mut out = Vec::new();
        let length = (&mut Inflate::new()).run(&mut || bytes.next(), &mut |page| {
            assert!(out.len() % WINDOW == 0);
            out.extend_from_slice(page);
            true
        })?;
        assert_eq!(length, out.len());
        Ok(out)
    }

    /// `zlib` z okna 2^13: `"%d,%d;" % (i * i % 97, i % 13)` dla i < 4000.
    const PACKED: &[u8] = &[237, 89, 91, 174, 93, 59, 8, 155, 208, 249, 88, 129, 132, 36, 218, 243, 159, 215, 197, 38, 144, 142, 225, 42, 63, 149, 170, 118, 179, 194, 195, 198, 192, 247, 247, 253, 218, 95, 251, 245, 63, 249, 237, 63, 253, 53, 251, 235, 63, 25, 127, 227, 167, 246, 103, 191, 190, 255, 230, 207, 250, 223, 250, 173, 246, 183, 127, 250, 215, 190, 159, 244, 191, 230, 63, 152, 127, 77, 126, 83, 252, 247, 226, 191, 215, 230, 6, 76, 220, 194, 30, 110, 65, 213, 45, 204, 207, 45, 52, 113, 11, 67, 221, 194, 54, 183, 208, 59, 76, 236, 70, 19, 10, 19, 187, 187, 137, 241, 185, 141, 5, 19, 195, 77, 200, 116, 19, 107, 185, 137, 209, 221, 132, 192, 196, 218, 110, 194, 248, 136, 1, 19, 141, 38, 150, 193, 132, 153, 155, 232, 11, 207, 16, 183, 209, 150, 219, 128, 31, 27, 175, 88, 195, 77, 76, 248, 49, 135, 155, 152, 234, 38, 38, 29, 241, 191, 187, 9, 255, 39, 55, 225, 255, 235, 195, 255, 111, 254, 195, 99, 193, 109, 117, 88, 29, 176, 111, 248, 212, 196, 87, 23, 30, 176, 241, 20, 55, 225, 175, 114, 19, 254, 64, 55, 49, 224, 200, 194, 43, 252, 253, 199, 147, 229, 38, 220, 183, 1, 47, 13, 14, 79, 248, 190, 16, 134, 141, 128, 184, 9, 143, 141, 155, 104, 52, 225, 17, 251, 16, 187, 134, 40, 158, 120, 122, 100, 61, 35, 8, 167, 192, 196, 116, 19, 130, 132, 192, 143, 197, 71, 88, 36, 132, 126, 40, 66, 225, 249, 107, 200, 100, 164, 180, 251, 239, 155, 255, 158, 217, 240, 95, 227, 199, 219, 127, 220, 248, 121, 97, 16, 148, 113, 116, 19, 97, 13, 134, 221, 22, 82, 129, 95, 251, 71, 207, 231, 145, 9, 133, 3, 254, 180, 141, 71, 182, 120, 111, 195, 211, 221, 66, 67, 61, 12, 58, 128, 207, 187, 155, 10, 135, 59, 92, 63, 65, 240, 112, 120, 54, 97, 2, 97, 244, 80, 181, 136, 90, 67, 0, 221, 132, 192, 4, 226, 138, 16, 11, 130, 173, 8, 123, 71, 2, 78, 42, 60, 41, 19, 233, 89, 72, 148, 167, 130, 37, 197, 87, 120, 26, 17, 70, 248, 129, 236, 34, 209, 130, 63, 20, 127, 237, 248, 135, 83, 16, 27, 169, 176, 180, 224, 182, 90, 84, 80, 195, 23, 80, 15, 136, 35, 106, 12, 15, 16, 60, 69, 241, 168, 142, 231, 157, 178, 92, 120, 133, 191, 255, 120, 178, 152, 204, 15, 38, 54, 29, 113, 151, 163, 210, 17, 6, 65, 64, 20, 161, 233, 8, 210, 1, 135, 178, 32, 70, 198, 83, 153, 78, 97, 56, 89, 15, 30, 248, 192, 219, 15, 126, 44, 60, 194, 152, 144, 157, 0, 245, 244, 77, 100, 50, 82, 74, 112, 17, 24, 145, 13, 192, 2, 185, 64, 73, 227, 243, 66, 108, 34, 142, 110, 193, 96, 107, 194, 106, 20, 147, 240, 215, 192, 117, 126, 30, 153, 192, 155, 240, 58, 193, 59, 21, 47, 238, 120, 251, 128, 23, 6, 127, 38, 60, 203, 138, 166, 3, 93, 111, 16, 6, 42, 26, 152, 48, 132, 209, 163, 165, 136, 91, 71, 4, 7, 98, 105, 136, 234, 68, 124, 15, 174, 90, 224, 202, 110, 42, 60, 45, 31, 51, 132, 92, 121, 42, 80, 82, 120, 197, 2, 75, 77, 248, 49, 17, 132, 169, 133, 110, 150, 229, 220, 183, 32, 54, 82, 97, 105, 65, 1, 171, 142, 87, 24, 66, 177, 16, 199, 6, 100, 232, 72, 142, 65, 253, 125, 196, 117, 150, 229, 194, 43, 80, 173, 225, 9, 8, 194, 125, 235, 112, 115, 192, 99, 131, 243, 19, 97, 56, 76, 55, 200, 49, 77, 46, 56, 148, 5, 49, 50, 158, 138, 116, 130, 99, 38, 234, 193, 227, 110, 72, 129, 191, 34, 217, 214, 34, 33, 251, 2, 84, 192, 82, 192, 45, 83, 10, 112, 1, 24, 204, 6, 96, 129, 92, 160, 164, 241, 121, 9, 108, 218, 165, 6, 35, 63, 181, 83, 76, 130, 95, 247, 153, 159, 71, 38, 20, 14, 24, 96, 181, 145, 9, 13, 146, 252, 46, 61, 13, 58, 96, 85, 209, 112, 160, 107, 6, 97, 160, 162, 129, 9, 67, 24, 61, 84, 155, 184, 254, 24, 192, 36, 201, 69, 138, 41, 92, 53, 226, 202, 50, 21, 158, 20, 67, 122, 38, 18, 229, 169, 64, 73, 241, 21, 235, 31, 170, 158, 8, 2, 24, 252, 160, 27, 101, 57, 119, 22, 196, 70, 42, 44, 45, 40, 96, 213, 249, 10, 179, 219, 48, 26, 144, 161, 35, 57, 102, 129, 38, 69, 178, 44, 23, 94, 33, 51, 61, 1, 65, 0, 215, 31, 75, 186, 218, 22, 193, 213, 147, 233, 6, 56, 166, 73, 130, 67, 89, 16, 35, 227, 169, 72, 39, 57, 102, 202, 109, 158, 130, 132, 104, 178, 173, 49, 33, 59, 1, 42, 96, 169, 102, 39, 165, 0, 23, 129, 17, 217, 32, 44, 144, 139, 228, 121, 33, 54, 45, 169, 193, 200, 79, 237, 20, 147, 224, 215, 125, 222, 207, 51, 19, 10, 7, 76, 178, 215, 40, 73, 242, 75, 122, 26, 116, 192, 170, 162, 225, 64, 215, 27, 132, 193, 138, 6, 38, 108, 100, 199, 91, 4, 69, 79, 146, 92, 164, 152, 194, 85, 35, 174, 236, 166, 2, 105, 33, 24, 63, 228, 42, 26, 239, 198, 43, 86, 81, 245, 100, 239, 214, 66, 55, 202, 114, 238, 91, 16, 155, 169, 176, 180, 192, 238, 223, 217, 253, 45, 27, 70, 3, 50, 116, 36, 199, 44, 208, 164, 200, 45, 203, 197, 87, 200, 76, 79, 64, 16, 238, 156, 194, 207, 108, 91, 4, 87, 79, 166, 27, 224, 152, 38, 23, 28, 26, 5, 49, 50, 158, 212, 66, 224, 152, 41, 217, 60, 5, 9, 209, 100, 91, 99, 66, 246, 5, 168, 144, 165, 154, 157, 148, 2, 92, 0, 198, 119, 58, 55, 126, 188, 147, 231, 133, 216, 180, 75, 13, 22, 252, 212, 78, 49, 9, 126, 221, 103, 126, 30, 153, 80, 56, 96, 146, 189, 70, 73, 146, 223, 165, 167, 17, 14, 88, 85, 52, 28, 232, 154, 65, 160, 128, 1, 38, 108, 100, 199, 91, 4, 69, 191, 36, 185, 130, 98, 10, 87, 141, 184, 178, 76, 5, 101, 148, 130, 100, 218, 58, 141, 119, 83, 192, 252, 67, 213, 51, 122, 183, 22, 186, 81, 150, 115, 103, 65, 80, 204, 89, 90, 96, 247, 239, 236, 254, 118, 27, 70, 35, 50, 116, 36, 199, 44, 208, 164, 72, 150, 37, 37, 165, 204, 244, 4, 4, 225, 190, 109, 150, 116, 181, 173, 0, 87, 79, 166, 27, 224, 152, 38, 9, 14, 10, 219, 61, 50, 158, 212, 66, 224, 152, 41, 183, 121, 10, 19, 162, 201, 182, 198, 132, 236, 4, 40, 197, 117, 179, 147, 82, 128, 11, 192, 248, 170, 115, 243, 199, 59, 121, 94, 136, 77, 75, 106, 48, 242, 83, 59, 197, 68, 29, 216, 103, 125, 158, 153, 80, 58, 96, 146, 189, 70, 73, 146, 95, 210, 211, 160, 3, 86, 21, 77, 53, 170, 21, 132, 16, 48, 196, 132, 141, 236, 120, 139, 160, 232, 73, 146, 139, 20, 83, 184, 162, 38, 94, 86, 169, 8, 25, 165, 36, 153, 182, 78, 227, 221, 20, 48, 69, 213, 147, 189, 91, 11, 221, 84, 230, 187, 10, 34, 196, 156, 149, 5, 118, 255, 206, 238, 111, 217, 48, 26, 144, 161, 35, 57, 134, 243, 129, 72, 149, 101, 72, 74, 153, 229, 9, 8, 194, 189, 227, 192, 145, 109, 139, 224, 234, 201, 116, 156, 82, 154, 20, 56, 66, 216, 238, 81, 241, 164, 22, 2, 199, 76, 201, 230, 41, 72, 136, 38, 219, 114, 82, 234, 187, 0, 26, 226, 186, 89, 166, 20, 224, 2, 48, 190, 211, 185, 241, 227, 157, 60, 47, 196, 166, 21, 53, 132, 172, 95, 45, 139, 137, 58, 176, 207, 252, 60, 50, 161, 112, 192, 36, 123, 141, 146, 36, 191, 162, 167, 24, 45, 182, 221, 138, 166, 26, 213, 12, 2, 5, 12, 7, 156, 145, 29, 111, 17, 20, 189, 72, 50, 6, 28, 187, 184, 162, 38, 94, 150, 169, 160, 140, 82, 144, 76, 91, 167, 241, 110, 10, 152, 75, 213, 103, 204, 210, 139, 110, 42, 243, 157, 5, 65, 49, 103, 105, 129, 221, 191, 179, 251, 91, 53, 140, 24, 246, 116, 20, 199, 112, 62, 16, 201, 178, 164, 164, 148, 153, 158, 128, 32, 220, 183, 5, 47, 171, 109, 5, 184, 122, 49, 29, 167, 148, 38, 9, 14, 10, 219, 61, 50, 158, 212, 66, 224, 152, 41, 213, 60, 99, 240, 213, 98, 91, 78, 74, 125, 39, 64, 41, 174, 155, 157, 148, 2, 92, 0, 198, 151, 157, 155, 63, 222, 197, 243, 156, 209, 212, 146, 26, 40, 235, 87, 59, 197, 68, 29, 216, 103, 126, 158, 153, 80, 58, 96, 82, 189, 134, 115, 226, 252, 146, 158, 56, 90, 108, 171, 138, 166, 26, 213, 12, 66, 8, 152, 24, 112, 70, 117, 60, 78, 171, 163, 39, 73, 114, 192, 177, 194, 21, 53, 241, 178, 76, 69, 200, 40, 37, 201, 180, 149, 141, 151, 51, 243, 42, 170, 142, 49, 75, 11, 221, 84, 230, 59, 11, 34, 196, 156, 93, 11, 236, 254, 156, 220, 205, 178, 97, 112, 216, 211, 145, 28, 195, 249, 64, 36, 203, 50, 36, 165, 204, 235, 201, 202, 253, 193, 238, 213, 182, 8, 174, 158, 76, 199, 41, 165, 73, 130, 35, 132, 237, 30, 55, 158, 212, 66, 224, 152, 41, 217, 60, 57, 248, 106, 178, 45, 39, 165, 190, 19, 160, 33, 174, 155, 85, 74, 251, 89, 163, 124, 167, 115, 227, 199, 59, 121, 158, 51, 154, 90, 82, 67, 200, 250, 213, 170, 152, 168, 3, 81, 98, 241, 249, 26, 250, 77, 178, 215, 112, 78, 156, 95, 210, 83, 140, 22, 219, 254, 169, 104, 170, 81, 205, 32, 80, 192, 112, 192, 25, 217, 241, 56, 173, 142, 158, 36, 25, 3, 142, 253, 131, 43, 106, 98, 192, 45, 82, 209, 107, 5, 210, 214, 105, 188, 156, 153, 87, 81, 245, 25, 179, 244, 31, 116, 83, 153, 239, 44, 8, 138, 57, 75, 11, 236, 254, 156, 220, 205, 178, 97, 196, 176, 167, 227, 114, 12, 231, 3, 80, 79, 148, 37, 37, 37, 215, 65, 244, 100, 229, 254, 96, 247, 106, 91, 1, 174, 126, 153, 142, 83, 74, 147, 4, 7, 133, 45, 151, 82, 86, 90, 8, 28, 51, 37, 155, 103, 12, 190, 122, 217, 150, 147, 18, 72, 56, 0, 74, 113, 205, 197, 216, 62, 98, 12, 192, 248, 78, 231, 142, 133, 214, 229, 121, 206, 104, 106, 73, 13, 148, 245, 171, 157, 98, 162, 14, 228, 14, 135, 159, 191, 67, 191, 201, 237, 53, 156, 19, 209, 130, 130, 158, 56, 90, 108, 171, 138, 110, 181, 73, 234, 41, 96, 98, 192, 25, 183, 227, 113, 90, 69, 35, 12, 146, 228, 128, 99, 133, 43, 106, 98, 238, 179, 152, 138, 126, 87, 32, 109, 85, 227, 229, 204, 188, 138, 170, 99, 204, 210, 66, 119, 109, 213, 88, 16, 20, 115, 118, 45, 68, 247, 231, 228, 14, 81, 16, 13, 131, 195, 158, 142, 228, 24, 206, 7, 220, 237, 177, 44, 41, 41, 99, 29, 20, 158, 172, 218, 31, 236, 94, 109, 139, 224, 234, 201, 116, 156, 82, 184, 97, 36, 56, 40, 108, 99, 41, 101, 255, 104, 33, 112, 204, 148, 108, 158, 28, 124, 53, 217, 150, 147, 18, 183, 156, 90, 226, 58, 22, 99, 187, 196, 24, 128, 241, 157, 206, 205, 133, 86, 242, 60, 103, 52, 181, 164, 6, 202, 250, 88, 201, 233, 213, 129, 220, 225, 240, 243, 53, 244, 155, 100, 175, 225, 156, 56, 191, 164, 39, 142, 22, 177, 22, 60, 21, 221, 238, 38, 169, 167, 128, 225, 128, 51, 178, 227, 113, 90, 29, 61, 73, 146, 3, 142, 253, 131, 171, 208, 196, 220, 103, 49, 21, 189, 86, 32, 109, 157, 198, 203, 153, 121, 21, 85, 199, 152, 165, 255, 160, 251, 110, 213, 88, 16, 20, 115, 150, 22, 216, 253, 57, 185, 155, 101, 195, 104, 119, 81, 27, 28, 19, 243, 1, 119, 123, 44, 75, 74, 74, 174, 131, 232, 201, 202, 253, 193, 238, 213, 182, 218, 93, 23, 219, 157, 82, 184, 97, 36, 56, 40, 108, 185, 148, 178, 210, 66, 224, 152, 41, 217, 60, 57, 248, 234, 101, 219, 152, 148, 184, 229, 212, 18, 215, 92, 140, 237, 35, 198, 0, 140, 239, 116, 110, 46, 180, 46, 207, 199, 140, 198, 253, 42, 169, 129, 178, 158, 43, 57, 77, 29, 200, 29, 14, 63, 95, 67, 191, 201, 237, 53, 49, 39, 114, 199, 75, 122, 226, 104, 193, 181, 96, 84, 116, 171, 77, 82, 79, 1, 195, 1, 103, 220, 142, 23, 211, 42, 55, 205, 36, 73, 14, 56, 86, 184, 162, 38, 230, 62, 139, 169, 232, 181, 2, 105, 171, 26, 111, 204, 204, 171, 168, 58, 198, 44, 45, 116, 215, 86, 141, 5, 65, 49, 103, 101, 33, 186, 127, 76, 238, 220, 186, 179, 97, 180, 90, 212, 146, 99, 56, 31, 112, 183, 199, 178, 164, 164, 228, 58, 40, 60, 89, 119, 127, 192, 221, 127, 180, 173, 86, 235, 98, 203, 41, 133, 27, 70, 130, 131, 194, 150, 75, 41, 251, 71, 11, 73, 93, 32, 216, 60, 57, 248, 106, 178, 45, 39, 37, 110, 57, 181, 196, 53, 23, 99, 187, 196, 24, 129, 241, 189, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 59, 128, 188, 3, 200, 255, 253, 0, 242, 31];

    #[test]
    fn unpacks_zlib_output() {
        let text: String = (0..4000).map(|i| format!("{},{};", i * i % 97, i % 13)).collect();
        assert_eq!(inflate(PACKED).unwrap(), text.as_bytes());
        // Kazde uciecie jest bledem.
        for length in 0..PACKED.len() {
            assert!(inflate(&PACKED[..length]).is_err(), "{length}");
        }
    }

    /// Uszkodzone dane nie moga wywolac bledu programu.
    #[test]
    fn survives_damage() {
        let mut bytes = PACKED.to_vec();
        for at in 0..bytes.len() {
            for flip in [1, 0x10, 0xFF] {
                bytes[at] ^= flip;
                let mut left = 200_000usize;
                let mut source = bytes.iter().copied();
                let _ = (&mut Inflate::new()).run(&mut || source.next(), &mut |page| {
                    left = left.saturating_sub(page.len());
                    left > 0
                });
                bytes[at] ^= flip;
            }
        }
    }

    /// Pary plikow `*.raw` i `*.z` z folderu `INFLATE_DIR`.
    #[test]
    fn unpacks_files() {
        let Ok(dir) = std::env::var("INFLATE_DIR") else { return };
        let mut count = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|name| name == "z") {
                let raw = std::fs::read(path.with_extension("raw")).unwrap();
                assert!(inflate(&std::fs::read(&path).unwrap()).unwrap() == raw, "{path:?}");
                count += 1;
            }
        }
        println!("sprawdzone pliki: {count}");
        assert!(count > 0);
    }
}
