//! Ekran startowy: pokazuje, ze firmware i panel dzialaja, zanim etykieta
//! dolaczy do sieci. Rysowany jest raz, dopoki nie ma zadnego obrazu.

use crate::splash_font::{GLYPH_HEIGHT, GLYPH_WIDTH, GLYPHS};
use crate::epd::Colors;
use crate::{BLACK, LINE_BYTES, LINES, RED, WHITE, YELLOW};

const SCALE: usize = 2;
pub const CELL_WIDTH: usize = GLYPH_WIDTH * SCALE;
pub const CELL_HEIGHT: usize = GLYPH_HEIGHT * SCALE;
/// Znaki w jednym wierszu.
pub const COLUMNS: usize = LINES / CELL_WIDTH;
const ROWS: usize = 5;
const ROW_PITCH: usize = 42;
const BAR_TOP: usize = ROWS * ROW_PITCH + 4;

pub struct Splash {
    rows: [[u8; COLUMNS]; ROWS],
    colors: Colors,
}

impl Splash {
    pub fn new(panel: &[u8], colors: Colors, ieee: [u8; 8]) -> Self {
        let mut rows = [[b' '; COLUMNS]; ROWS];
        put(&mut rows[0], 1, b"ETYKIETA ZIGBEE GOTOWA");
        let at = put(&mut rows[1], 1, b"PANEL ");
        put(&mut rows[1], at, panel);
        put(
            &mut rows[2],
            1,
            match colors {
                Colors::BlackWhite => b"BIALY CZARNY",
                Colors::BlackWhiteRed => b"BIALY CZARNY CZERWONY",
                Colors::BlackWhiteYellowRed => b"BIALY CZARNY ZOLTY CZERWONY",
            },
        );
        let mut at = put(&mut rows[3], 1, b"IEEE ");
        // Adres jest trzymany od najmlodszego bajtu.
        for byte in ieee.into_iter().rev() {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            at = put(
                &mut rows[3],
                at,
                &[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]],
            );
        }
        put(&mut rows[4], 1, b"WLACZ PAROWANIE W Z2M");
        Self { rows, colors }
    }

    /// Kolor piksela w ukladzie poziomym (x w prawo, y w dol).
    pub fn pixel(&self, x: usize, y: usize) -> u8 {
        if y >= BAR_TOP {
            let four = self.colors == Colors::BlackWhiteYellowRed;
            return match x * if four { 4 } else { 3 } / LINES {
                0 => BLACK,
                1 => RED,
                2 if four => YELLOW,
                _ if (x / 8 + y / 8) % 2 == 0 => BLACK,
                _ => WHITE,
            };
        }
        let row = y / ROW_PITCH;
        let inside = y % ROW_PITCH;
        let (ink, paper) = match row {
            0 => (WHITE, BLACK),
            2 => (RED, WHITE),
            _ => (BLACK, WHITE),
        };
        let column = x / CELL_WIDTH;
        if inside >= CELL_HEIGHT || row >= ROWS || column >= COLUMNS {
            return paper;
        }
        let glyph = glyph(self.rows[row][column]);
        let bits = glyph[inside / SCALE];
        if bits >> (GLYPH_WIDTH - 1 - (x % CELL_WIDTH) / SCALE) & 1 != 0 {
            ink
        } else {
            paper
        }
    }

    /// Linia natywna panelu, 2 bity na piksel.
    pub fn line(&self, native: usize, out: &mut [u8; LINE_BYTES]) {
        let x = LINES - 1 - native;
        for (index, byte) in out.iter_mut().enumerate() {
            let y = index * 4;
            *byte = self.pixel(x, y) << 6
                | self.pixel(x, y + 1) << 4
                | self.pixel(x, y + 2) << 2
                | self.pixel(x, y + 3);
        }
    }
}

fn put(row: &mut [u8; COLUMNS], at: usize, text: &[u8]) -> usize {
    let mut at = at;
    for &byte in text {
        if at < COLUMNS {
            row[at] = byte;
            at += 1;
        }
    }
    at
}

fn glyph(byte: u8) -> &'static [u16; GLYPH_HEIGHT] {
    let index = match byte {
        b'0'..=b'9' => usize::from(byte - b'0') + 1,
        b'A'..=b'Z' => usize::from(byte - b'A') + 11,
        b'?' => 37,
        _ => 0,
    };
    &GLYPHS[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_fits_and_preview() {
        let splash = Splash::new(b"S12581JS0G12AB", Colors::BlackWhiteRed, [0x56, 0x34, 0x12, 0xFE, 0xFF, 0x6F, 0x0D, 0x00]);
        assert_eq!(COLUMNS, 30);
        assert!(splash.rows[3].starts_with(b" IEEE 000D6FFFFE123456 "));
        assert!(splash.rows[1].starts_with(b" PANEL S12581JS0G12AB "));
        let four = Splash::new(b"BWRY ID 0D0401", Colors::BlackWhiteYellowRed, [0; 8]);
        assert!(four.rows[2].starts_with(b" BIALY CZARNY ZOLTY CZERWONY "));
        assert_eq!([0, 200, 400].map(|x| four.pixel(x, 255)), [BLACK, RED, YELLOW]);
        let splash = if std::env::var("SPLASH_BWRY").is_ok() { four } else { splash };
        // Linia natywna 0 to prawy brzeg ekranu.
        let mut line = [0u8; LINE_BYTES];
        splash.line(0, &mut line);
        assert_eq!(line[0] >> 6, splash.pixel(719, 0));
        if let Ok(path) = std::env::var("SPLASH_PPM") {
            let mut out = b"P6 720 256 255\n".to_vec();
            for y in 0..256 {
                for x in 0..720 {
                    out.extend_from_slice(match splash.pixel(x, y) {
                        BLACK => &[0, 0, 0],
                        RED => &[200, 0, 0],
                        YELLOW => &[230, 190, 0],
                        _ => &[255, 255, 255],
                    });
                }
            }
            std::fs::write(path, out).unwrap();
        }
    }
}
