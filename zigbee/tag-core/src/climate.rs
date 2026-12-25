//! Ekran klimatu, ktory etykieta rysuje sama: duzy czarny panel z pierwszym
//! czujnikiem i siatka do czterech pokoi. Kazdy ma wykres z osia godzin.
//!
//! Przez Zigbee ida same liczby (ok. 300 B zamiast kilku KB obrazu). Trafiaja
//! do tego samego magazynu co obrazy, jako format 3:
//!
//! ```text
//! 0  wersja = 2
//! 1  flagi: bit 0 = obrot o 180 stopni
//! 2  liczba czujnikow 1..=5
//! 3  punkty na wykres 0 albo 2..=64
//! 4  minuta doby u16 (0xFFFF = brak zegara)
//! 6  godziny na wykresie 1..=168
//! 7  zero
//! dalej kazdy czujnik:
//!    dlugosc nazwy, nazwa UTF-8 (do 24 B)
//!    temperatura i16, minimum i16, maksimum i16 (0,1 stopnia; 0x8000 = brak)
//!    wilgotnosc u8 (255 = brak)
//!    flagi: bit 0 = alarm temperatury, bit 1 = alarm wilgotnosci
//!    progi u8, u8 w skali punktow: punkt < pierwszy albo >= drugi jest poza
//!      zakresem i ma czerwone pole; 0 i 255 = bez progow
//!    punkty u8: 0..=254 od dolu do gory wykresu, 255 = przerwa
//! ```

use core::fmt::Write;

use crate::epd::Colors;
use crate::climate_font::{HERO, NAME, SIGN, SMALL, TEMP, TINY};
use crate::image::{DecodeError, Source};
use crate::{BLACK, LINE_BYTES, LINE_PIXELS, LINES, RED, WHITE, YELLOW};

pub const FORMAT_CLIMATE: u8 = 3;
pub const SENSORS: usize = 5;
pub const POINTS: usize = 64;
pub const NAME_BYTES: usize = 24;
const HEADER: usize = 8;
const FIXED: usize = 11;
/// Najdluzszy mozliwy zapis.
pub const MAX_LENGTH: u32 = (HEADER + SENSORS * (FIXED + NAME_BYTES + POINTS)) as u32;
const NO_VALUE: i16 = i16::MIN;
const GAP: u8 = 255;

/// Czcionka zapisana kolumnami, bo panel tez dostaje obraz kolumnami.
pub struct Font {
    /// Wiersze od gory bitmapy do linii pisma.
    pub ascent: i32,
    /// Bajty jednej kolumny, najstarszy bit na gorze.
    pub stride: usize,
    /// Posortowane.
    pub chars: &'static [char],
    /// Pierwsza kolumna kazdego znaku i koniec ostatniego.
    pub starts: &'static [u16],
    pub data: &'static [u8],
}

impl Font {
    /// Zakres kolumn znaku; nieznany znak jest pomijany.
    fn columns(&self, char: char) -> (i32, i32) {
        match self.chars.binary_search(&char) {
            Ok(index) => (i32::from(self.starts[index]), i32::from(self.starts[index + 1])),
            Err(_) => (0, 0),
        }
    }

    fn width(&self, text: &str) -> i32 {
        text.chars()
            .map(|char| {
                let (start, end) = self.columns(char);
                end - start
            })
            .sum()
    }
}

#[derive(Clone, Copy)]
struct Sensor {
    name: [u8; NAME_BYTES],
    name_length: usize,
    now: Option<i16>,
    low: Option<i16>,
    high: Option<i16>,
    humidity: Option<u8>,
    temperature_alarm: bool,
    humidity_alarm: bool,
    /// Punkt ponizej pierwszego albo od drugiego w gore jest poza zakresem.
    limits: (u8, u8),
    points: [u8; POINTS],
}

impl Sensor {
    const EMPTY: Self = Self {
        name: [0; NAME_BYTES],
        name_length: 0,
        now: None,
        low: None,
        high: None,
        humidity: None,
        temperature_alarm: false,
        humidity_alarm: false,
        limits: (0, GAP),
        points: [GAP; POINTS],
    };

    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_length]).unwrap_or("")
    }
}

/// Zajmuje ok. 600 B.
pub struct Climate {
    sensors: [Sensor; SENSORS],
    count: usize,
    points: usize,
    minute: Option<u16>,
    hours: u8,
    rotated: bool,
    colors: Colors,
}

struct Reader<'a> {
    source: &'a mut dyn Source,
    length: u32,
    at: u32,
}

impl Reader<'_> {
    fn take(&mut self, out: &mut [u8]) -> Result<(), DecodeError> {
        let end = self.at + out.len() as u32;
        if end > self.length {
            return Err(DecodeError::Truncated);
        }
        self.source.read(self.at, out).map_err(|()| DecodeError::Source)?;
        self.at = end;
        Ok(())
    }
}

impl Climate {
    /// Odczytaj i sprawdz calosc przed wlaczeniem panelu.
    pub fn read(source: &mut dyn Source, length: u32) -> Result<Self, DecodeError> {
        let mut reader = Reader { source, length, at: 0 };
        let mut header = [0u8; HEADER];
        reader.take(&mut header)?;
        let [version, flags, count, points, minute_low, minute_high, hours, _] = header;
        let count = usize::from(count);
        let points = usize::from(points);
        if version != 2
            || !(1..=SENSORS).contains(&count)
            || points == 1
            || points > POINTS
            || !(1..=168).contains(&hours)
        {
            return Err(DecodeError::BadLayout);
        }
        let minute = u16::from_le_bytes([minute_low, minute_high]);
        let mut climate = Self {
            sensors: [Sensor::EMPTY; SENSORS],
            count,
            points,
            minute: (minute < 24 * 60).then_some(minute),
            hours,
            rotated: flags & 1 != 0,
            colors: Colors::BlackWhiteYellowRed,
        };
        for sensor in &mut climate.sensors[..count] {
            let mut size = [0u8];
            reader.take(&mut size)?;
            sensor.name_length = usize::from(size[0]);
            let name = sensor
                .name
                .get_mut(..sensor.name_length)
                .ok_or(DecodeError::BadLayout)?;
            reader.take(name)?;
            if core::str::from_utf8(name).is_err() {
                return Err(DecodeError::BadLayout);
            }
            let mut fixed = [0u8; FIXED - 1];
            reader.take(&mut fixed)?;
            let [t0, t1, l0, l1, h0, h1, humidity, flags, cold, hot] = fixed;
            let value = |low, high| Some(i16::from_le_bytes([low, high])).filter(|&v| v != NO_VALUE);
            sensor.now = value(t0, t1);
            sensor.low = value(l0, l1);
            sensor.high = value(h0, h1);
            sensor.humidity = Some(humidity).filter(|&v| v <= 100);
            sensor.temperature_alarm = flags & 1 != 0;
            sensor.humidity_alarm = flags & 2 != 0;
            sensor.limits = (cold, hot);
            reader.take(&mut sensor.points[..points])?;
        }
        if reader.at != length {
            return Err(DecodeError::TrailingData);
        }
        Ok(climate)
    }

    /// Linia natywna panelu, 2 bity na piksel.
    pub fn line(&self, native: usize, out: &mut [u8; LINE_BYTES]) {
        let x = if self.rotated { native } else { LINES - 1 - native };
        let mut column = Column {
            x: x as i32,
            pixels: [WHITE; LINE_PIXELS],
        };
        self.draw(&mut column);
        if self.rotated {
            column.pixels.reverse();
        }
        for (byte, four) in out.iter_mut().zip(column.pixels.chunks_exact(4)) {
            *byte = four[0] << 6 | four[1] << 4 | four[2] << 2 | four[3];
        }
    }

    /// Bez zoltego wykresy sa szare, a bez czerwonego okresy alarmu sa pelne.
    pub fn set_colors(&mut self, colors: Colors) {
        self.colors = colors;
    }

    /// Kolor liczby. Na panelu bez czerwonego zostaje zwykly, bo czerwony
    /// zamienia sie tam w czarny i na czarnym tle by zniknal.
    fn alarm(&self, on: bool, normal: u8) -> u8 {
        if on && self.colors != Colors::BlackWhite { RED } else { normal }
    }

    fn draw(&self, c: &mut Column) {
        let rooms = self.count as i32 - 1;
        let panel = if rooms == 0 { LINES as i32 } else { PANEL };
        if c.x < panel {
            c.fill(0, panel, 0, HEIGHT, BLACK);
            self.draw_main(c, &self.sensors[0], panel);
            return;
        }
        // Siatka: do dwoch pokoi jedna kolumna, dalej dwie. Ostatni nieparzysty
        // pokoj zajmuje caly wiersz.
        let columns = if rooms <= 2 { 1 } else { 2 };
        let rows = (rooms + columns - 1) / columns;
        let (width, height) = ((LINES as i32 - PANEL) / columns, HEIGHT / rows);
        for room in 0..rooms {
            let (column, row) = (room % columns, room / columns);
            let left = PANEL + column * width;
            let right = if room == rooms - 1 { LINES as i32 } else { left + width };
            let top = row * height;
            if row > 0 {
                c.fill(left, right, top - 1, top + 1, BLACK);
            }
            if column > 0 {
                c.fill(left - 1, left + 1, top, top + height, BLACK);
            }
            let cell = Area { left: left + 12, right: right - 12, top, bottom: top + height };
            if (left..right).contains(&c.x) {
                self.draw_room(c, &self.sensors[room as usize + 1], cell);
            }
        }
    }

    fn draw_main(&self, c: &mut Column, sensor: &Sensor, panel: i32) {
        const LEFT: i32 = 14;
        const BASE: i32 = 116;
        let accent = if self.colors == Colors::BlackWhiteYellowRed { YELLOW } else { WHITE };
        let color = self.alarm(sensor.temperature_alarm, WHITE);
        let edge = panel - LEFT;
        let mut right = edge;
        if let Some(minute) = self.minute {
            let mut clock = Text::new();
            let _ = write!(clock, "{:02}:{:02}", minute / 60, minute % 60);
            right -= SMALL.width(&clock);
            c.text(&SMALL, right, 30, &clock, accent);
        }
        c.name(LEFT, 30, right - 10, sensor.name(), WHITE);

        let (mut whole, tenths) = split(sensor.now);
        if sensor.now.is_none() {
            c.text(&HERO, LEFT - 3, BASE, &whole, WHITE);
        } else if HERO.width(&whole) + HERO.width(&tenths) + HERO.width("°") <= edge - LEFT + 3 {
            let _ = whole.push_str(&tenths);
            let x = c.text(&HERO, LEFT - 3, BASE, &whole, color);
            c.text(&HERO, x, BASE + HERO_DEGREE, "°", accent);
        } else {
            // Np. -12,8: dziesiate mniejsze, pod znakiem stopnia.
            let x = c.text(&HERO, LEFT - 3, BASE, &whole, color) + 2;
            c.text(&TEMP, x, BASE - 31 + TEMP_DEGREE, "°", accent);
            c.text(&TEMP, x, BASE, &tenths, color);
        }

        c.humidity(LEFT, 143, sensor, WHITE, self.alarm(sensor.humidity_alarm, WHITE));
        let mut right = edge;
        for (value, up) in [(sensor.low, false), (sensor.high, true)] {
            right = c.extreme(right, 143, value, up, WHITE, accent) - 10;
        }

        let area = Area { left: LEFT, right: edge, top: 156, bottom: 230 };
        if let Some(y) = self.draw_chart(c, sensor, area, WHITE) {
            c.dot(area.right - 1, y, 7, BLACK);
            c.dot(area.right - 1, y, 5, WHITE);
        }
        self.draw_hours(c, area, &SMALL, 252, WHITE);
        c.text_up(&SIGN, edge, SIGN_BOTTOM, SIGNATURE, WHITE);
    }

    fn draw_room(&self, c: &mut Column, sensor: &Sensor, cell: Area) {
        let Area { left, right, top, bottom } = cell;
        let mut name_right = right;
        if sensor.humidity.is_some() {
            name_right -= Column::humidity_width(sensor);
            c.humidity(name_right, top + 25, sensor, BLACK, self.alarm(sensor.humidity_alarm, BLACK));
        }
        c.name(left, top + 26, name_right - 8, sensor.name(), BLACK);

        let mut extremes = right;
        for (value, up, at, mark) in [(sensor.high, true, 49, RED), (sensor.low, false, 71, BLACK)] {
            extremes = extremes.min(c.extreme(right, top + at, value, up, BLACK, mark));
        }

        let color = self.alarm(sensor.temperature_alarm, BLACK);
        let (mut text, tenths) = split(sensor.now);
        let _ = text.push_str(&tenths);
        let x = c.text(&TEMP, left - 2, top + 76, &text, color);
        // Przy np. -22,8 na znak stopnia nie ma juz miejsca.
        if sensor.now.is_some() && x + TEMP.width("°") <= extremes + 4 {
            c.text(&TEMP, x, top + 76 + TEMP_DEGREE, "°", color);
        }

        let area = Area { left, right, top: top + 80, bottom: bottom - 20 };
        if let Some(y) = self.draw_chart(c, sensor, area, BLACK) {
            c.dot(area.right - 1, y, 6, WHITE);
            c.dot(area.right - 1, y, 4, RED);
        }
        self.draw_hours(c, area, &TINY, bottom - 4, BLACK);
    }

    /// Os czasu pod wykresem: kreski i pelne godziny zegarowe.
    fn draw_hours(&self, c: &mut Column, area: Area, font: &Font, baseline: i32, color: u8) {
        let Some(minute) = self.minute else { return };
        if self.points < 2 {
            return;
        }
        c.fill(area.left, area.right, area.bottom, area.bottom + 1, color);
        let span = i32::from(self.hours) * 60;
        let length = area.right - area.left - 1;
        // Podpis co `step`, mala kreska co `small` godzin.
        let (step, small) = match self.hours {
            0..=8 => (1, 1),
            9..=26 => (3, 1),
            27..=48 => (6, 3),
            49..=72 => (12, 6),
            _ => (24, 12),
        };
        let (step, small) = (step * 60, small * 60);
        let mut ago = i32::from(minute) % small;
        while ago <= span {
            let x = area.right - 1 - ago * length / span;
            let clock = (i32::from(minute) - ago).rem_euclid(1440);
            if clock % step == 0 {
                c.fill(x - 1, x + 1, area.bottom, area.bottom + 4, color);
                let mut hour = Text::new();
                let _ = write!(hour, "{}", clock / 60);
                let width = font.width(&hour);
                let left = x - width / 2;
                if left >= area.left - 6 && left + width <= area.right + 6 {
                    c.text(font, left, baseline, &hour, color);
                }
            } else {
                c.fill(x, x + 1, area.bottom, area.bottom + 3, color);
            }
            ago += small;
        }
    }

    /// Pole pod krzywa i krzywa grubosci 3 px. Pole jest czerwone tylko tam,
    /// gdzie temperatura byla poza zakresem. Zwraca wysokosc konca krzywej.
    fn draw_chart(&self, c: &mut Column, sensor: &Sensor, area: Area, line: u8) -> Option<i32> {
        if self.points < 2 {
            return None;
        }
        let points = &sensor.points[..self.points];
        // Polozenie w polowkach piksela, zeby stroma linia nie miala przerw.
        let steps = 2 * (area.right - area.left - 1);
        let value = |half: i32| -> Option<i32> {
            let place = half.clamp(0, steps) * (self.points as i32 - 1);
            let index = (place / steps) as usize;
            let part = place % steps;
            let a = points[index];
            let b = points[(index + 1).min(self.points - 1)];
            if a == GAP || (part != 0 && b == GAP) {
                return None;
            }
            Some(i32::from(a) * (steps - part) + i32::from(b) * part)
        };
        // Pod najnizszym punktem zostaje pas koloru, zeby bylo widac takze
        // okres, w ktorym bylo za zimno.
        let base = area.bottom - (area.bottom - area.top) / 4;
        let height = |half: i32| -> Option<i32> {
            Some(base - value(half)? * (base - area.top - 2) / (254 * steps))
        };
        if (area.left..area.right).contains(&c.x) {
            let half = 2 * (c.x - area.left);
            if let (Some(value), Some(y)) = (value(half), height(half)) {
                let from = height(half - 1).unwrap_or(y);
                let to = height(half + 1).unwrap_or(y);
                let (cold, hot) = sensor.limits;
                let solid = if value < i32::from(cold) * steps || value >= i32::from(hot) * steps {
                    Some(self.alarm(true, line))
                } else {
                    (self.colors == Colors::BlackWhiteYellowRed).then_some(YELLOW)
                };
                if let Some(color) = solid {
                    c.fill(c.x, c.x + 1, y, area.bottom, color);
                } else {
                    // Co czwarty piksel: z odleglosci wyglada jak szary.
                    for y in y..area.bottom {
                        if c.x % 2 == 0 && (y + c.x / 2 % 2) % 2 == 0 {
                            c.fill(c.x, c.x + 1, y, y + 1, line);
                        }
                    }
                }
                c.fill(c.x, c.x + 1, y.min(from).min(to) - 1, y.max(from).max(to) + 2, line);
            }
        }
        height(steps)
    }
}

const HEIGHT: i32 = LINE_PIXELS as i32;
/// Szerokosc czarnego panelu.
const PANEL: i32 = 256;
/// O tyle nizej znak stopnia konczy sie rowno z gora cyfr, a nie nad nimi.
const HERO_DEGREE: i32 = 12;
const TEMP_DEGREE: i32 = 8;
/// Podpis na prawym marginesie czarnego panelu, obok duzej temperatury.
const SIGNATURE: &str = "thmg.pl";
const SIGN_BOTTOM: i32 = 84;

type Text = heapless::String<16>;

#[derive(Clone, Copy)]
struct Area {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

/// Liczba rozdzielona na calosci i ",dziesiate".
fn split(value: Option<i16>) -> (Text, Text) {
    let (mut whole, mut tenths) = (Text::new(), Text::new());
    if let Some(value) = value {
        let size = value.unsigned_abs();
        let sign = if value < 0 { "−" } else { "" };
        let _ = write!(whole, "{sign}{}", size / 10);
        let _ = write!(tenths, ",{}", size % 10);
    } else {
        let _ = whole.push_str("−−");
    }
    (whole, tenths)
}

/// Jedna kolumna obrazu. Kazda operacja rysuje tylko to, co w niej lezy.
struct Column {
    x: i32,
    pixels: [u8; LINE_PIXELS],
}

impl Column {
    fn fill(&mut self, left: i32, right: i32, top: i32, bottom: i32, color: u8) {
        if (left..right).contains(&self.x) {
            let top = top.clamp(0, HEIGHT) as usize;
            let bottom = bottom.clamp(0, HEIGHT) as usize;
            if top < bottom {
                self.pixels[top..bottom].fill(color);
            }
        }
    }

    fn dot(&mut self, x: i32, y: i32, radius: i32, color: u8) {
        for dy in -radius..=radius {
            let dx = self.x - x;
            if dx * dx + dy * dy <= radius * radius + radius / 2 {
                self.fill(self.x, self.x + 1, y + dy, y + dy + 1, color);
            }
        }
    }

    /// Zwraca x za tekstem.
    fn text(&mut self, font: &Font, x: i32, baseline: i32, text: &str, color: u8) -> i32 {
        let mut x = x;
        for char in text.chars() {
            let (start, end) = font.columns(char);
            let inside = self.x - x;
            if inside >= 0 && inside < end - start {
                let at = (start + inside) as usize * font.stride;
                for (part, byte) in font.data[at..at + font.stride].iter().enumerate() {
                    for bit in 0..8 {
                        let y = baseline - font.ascent + part as i32 * 8 + bit;
                        if byte & (0x80 >> bit) != 0 && (0..HEIGHT).contains(&y) {
                            self.pixels[y as usize] = color;
                        }
                    }
                }
            }
            x += end - start;
        }
        x
    }

    /// Maly tekst czytany z dolu do gory; `left` to gora liter, `bottom` poczatek.
    fn text_up(&mut self, font: &Font, left: i32, bottom: i32, text: &str, color: u8) {
        let row = self.x - left;
        if row < 0 || row >= font.stride as i32 * 8 {
            return;
        }
        let mut y = bottom;
        for char in text.chars() {
            let (start, end) = font.columns(char);
            for column in start..end {
                let byte = font.data[column as usize * font.stride + row as usize / 8];
                if byte & (0x80 >> (row % 8)) != 0 {
                    self.fill(self.x, self.x + 1, y - 1, y, color);
                }
                y -= 1;
            }
        }
    }

    /// Nazwa przycieta do szerokosci, z wielokropkiem.
    fn name(&mut self, left: i32, baseline: i32, right: i32, name: &str, color: u8) {
        let space = right - left;
        if NAME.width(name) <= space {
            self.text(&NAME, left, baseline, name, color);
            return;
        }
        let dots = NAME.width("…");
        let mut width = 0;
        let mut end = 0;
        for (at, char) in name.char_indices() {
            let (from, to) = NAME.columns(char);
            width += to - from;
            if width + dots > space {
                break;
            }
            end = at + char.len_utf8();
        }
        let x = self.text(&NAME, left, baseline, name[..end].trim_end(), color);
        self.text(&NAME, x, baseline, "…", color);
    }

    /// Kropla ma zawsze zwykly kolor: czerwona wygladala jak krew.
    fn humidity(&mut self, x: i32, baseline: i32, sensor: &Sensor, drop: u8, color: u8) {
        let Some(humidity) = sensor.humidity else { return };
        /// Polowa szerokosci kropli w kolejnych wierszach.
        const DROP: [i32; 15] = [0, 0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 5, 4, 3, 2];
        for (row, half) in DROP.into_iter().enumerate() {
            let y = baseline - 15 + row as i32;
            self.fill(x + 5 - half, x + 6 + half, y, y + 1, drop);
        }
        let mut text = Text::new();
        let _ = write!(text, "{humidity}%");
        self.text(&SMALL, x + 16, baseline, &text, color);
    }

    fn humidity_width(sensor: &Sensor) -> i32 {
        let mut text = Text::new();
        let _ = write!(text, "{}%", sensor.humidity.unwrap_or(0));
        16 + SMALL.width(&text)
    }

    /// Minimum albo maksimum doby, wyrownane do prawej. Zwraca lewy brzeg.
    fn extreme(&mut self, right: i32, baseline: i32, value: Option<i16>, up: bool, color: u8, mark: u8) -> i32 {
        if value.is_none() {
            return right;
        }
        let (mut text, tenths) = split(value);
        let _ = text.push_str(&tenths);
        let x = right - SMALL.width(&text);
        self.text(&SMALL, x, baseline, &text, color);
        for row in 0..6 {
            let half = if up { row } else { 5 - row };
            let y = baseline - 11 + row;
            self.fill(x - 11 - half, x - 10 + half, y, y + 1, mark);
        }
        x - 16
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Slice<'a>(&'a [u8]);
    impl Source for Slice<'_> {
        fn read(&mut self, offset: u32, out: &mut [u8]) -> Result<(), ()> {
            let at = offset as usize;
            out.copy_from_slice(self.0.get(at..at + out.len()).ok_or(())?);
            Ok(())
        }
    }

    pub fn sample(flags: u8, sensors: &[(&str, i16, u8, u8, f32)]) -> Vec<u8> {
        let points = 48;
        let mut out = vec![2, flags, sensors.len() as u8, points, 64, 0, 24, 0];
        for &(name, now, humidity, alarm, phase) in sensors {
            out.push(name.len() as u8);
            out.extend(name.bytes());
            for value in [now, now - 13, now + 21] {
                out.extend(value.to_le_bytes());
            }
            out.extend([humidity, alarm]);
            out.extend(if alarm & 1 != 0 { [60, 190] } else { [0, 255] });
            out.extend((0..points).map(|i| {
                let t = f32::from(i) / 47.0 * 6.28 + phase;
                (127.0 + 90.0 * t.sin() + 36.0 * (t * 2.3).sin()) as u8
            }));
        }
        out
    }

    fn read(bytes: &[u8]) -> Result<Climate, DecodeError> {
        Climate::read(&mut Slice(bytes), bytes.len() as u32)
    }

    fn render(climate: &Climate) -> Vec<u8> {
        let mut screen = vec![0; 720 * 256];
        let mut line = [0u8; LINE_BYTES];
        for native in 0..LINES {
            climate.line(native, &mut line);
            for y in 0..256 {
                screen[y * 720 + 719 - native] = line[y / 4] >> (6 - 2 * (y % 4)) & 3;
            }
        }
        screen
    }

    fn save(name: &str, screen: &[u8]) {
        if let Ok(dir) = std::env::var("CLIMATE_PPM") {
            let mut out = b"P6 720 256 255\n".to_vec();
            for color in screen {
                out.extend_from_slice([&[0, 0, 0], &[255, 255, 255], &[255, 220, 0], &[200, 0, 0]][usize::from(*color)]);
            }
            std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
        }
    }

    const HOME: [(&str, i16, u8, u8, f32); 5] = [
        ("ZEWNĄTRZ", 49, 95, 0, 4.0),
        ("GÓRA", 220, 49, 0, 0.5),
        ("MDÓŁ", 200, 45, 0, 2.0),
        ("HDÓŁ", 268, 68, 3, 3.4),
        ("KLATKA", 127, 59, 0, 5.2),
    ];

    #[test]
    fn draws_home() {
        let screen = render(&read(&sample(0, &HOME)).unwrap());
        save("dom", &screen);
        let turned = render(&read(&sample(1, &HOME)).unwrap());
        assert!(screen.iter().eq(turned.iter().rev()));
        let mut frost = HOME;
        frost[0] = ("Na zewnątrz domu", -128, 100, 0, 1.0);
        frost[1] = ("Pokój dzienny na górze", 221, 101, 0, 1.0);
        frost[2].1 = -101;
        save("mroz", &render(&read(&sample(0, &frost)).unwrap()));
        save("trzy", &render(&read(&sample(0, &HOME[..3])).unwrap()));
        save("jeden", &render(&read(&sample(0, &HOME[..1])).unwrap()));
    }

    #[test]
    fn missing_values() {
        let mut bytes = sample(0, &HOME);
        bytes[4..6].copy_from_slice(&[0xFF, 0xFF]);
        let name = usize::from(bytes[8]);
        for value in bytes[9 + name..15 + name].chunks_exact_mut(2) {
            value.copy_from_slice(&NO_VALUE.to_le_bytes());
        }
        bytes[15 + name] = 255;
        bytes[19 + name..19 + name + 48].fill(GAP);
        save("brak", &render(&read(&bytes).unwrap()));
        let mut plain = read(&sample(0, &HOME)).unwrap();
        plain.set_colors(Colors::BlackWhiteRed);
        let screen = render(&plain);
        assert!(!screen.contains(&YELLOW));
        save("bez_zoltego", &screen);
        let mut cold = HOME;
        cold[0].3 = 3;
        let mut plain = read(&sample(0, &cold)).unwrap();
        save("mroz_alarm", &render(&plain));
        plain.set_colors(Colors::BlackWhite);
        save("czarno_bialy", &render(&plain));
    }

    /// Margines z podpisem wyglada tak samo przy kazdej temperaturze.
    #[test]
    fn signature_stays_clear() {
        let mut bytes = sample(0, &HOME);
        bytes[4..6].copy_from_slice(&(14u16 * 60 + 30).to_le_bytes());
        save("podpis", &render(&read(&bytes).unwrap()));
        let margin = |now: i16| {
            let climate = read(&sample(0, &[("Bardzo długa nazwa", now, 100, 0, 1.0), HOME[1]])).unwrap();
            let mut line = [0u8; LINE_BYTES];
            let mut out = vec![];
            for x in PANEL - 14..PANEL {
                climate.line(LINES - 1 - x as usize, &mut line);
                out.extend((30..100).map(|y| line[y / 4] >> (6 - 2 * (y % 4)) & 3));
            }
            out
        };
        let usual = margin(49);
        let ink: u32 = SIGNATURE
            .chars()
            .map(|char| {
                let (start, end) = SIGN.columns(char);
                assert!(start < end, "brak znaku {char}");
                SIGN.data[start as usize * SIGN.stride..end as usize * SIGN.stride]
                    .iter()
                    .map(|byte| byte.count_ones())
                    .sum::<u32>()
            })
            .sum();
        assert_eq!(usual.iter().filter(|&&pixel| pixel == WHITE).count() as u32, ink);
        for now in -450..=500 {
            assert!(margin(now) == usual, "{now}");
        }
    }

    /// Pole wykresu jest czerwone tylko ponizej i powyzej progow.
    #[test]
    fn marks_only_periods_outside_limits() {
        let mut bytes = sample(0, &HOME[..2]);
        let points = bytes.len() - 48;
        for (at, point) in bytes[points..].iter_mut().enumerate() {
            *point = 5 * at as u8;
        }
        let bottom = |bytes: &[u8]| {
            // Jeden pokoj: wykres od 268 do 708, ostatni wiersz pola to 235.
            let screen = render(&read(bytes).unwrap());
            screen[235 * 720 + 280..235 * 720 + 690].to_vec()
        };
        let all = |row: &[u8], color| row.iter().all(|&pixel| pixel == color);
        assert!(all(&bottom(&bytes), YELLOW));
        // Punkt rosnie od 0 do 235 na 440 px: 47 wypada po 88 px, 188 po 352 px.
        bytes[points - 2..points].copy_from_slice(&[47, 188]);
        let row = bottom(&bytes);
        assert!(all(&row[..74], RED) && all(&row[78..338], YELLOW) && all(&row[342..], RED));
        // Caly wykres poza zakresem.
        for limits in [[255, 255], [0, 0]] {
            bytes[points - 2..points].copy_from_slice(&limits);
            assert!(all(&bottom(&bytes), RED));
        }
    }

    #[test]
    fn rejects_damaged_data() {
        let good = sample(0, &HOME);
        assert!(good.len() as u32 <= MAX_LENGTH);
        for length in 0..good.len() {
            assert!(read(&good[..length]).is_err());
        }
        let mut long = good.clone();
        long.push(0);
        assert_eq!(read(&long).err(), Some(DecodeError::TrailingData));
        for (at, value) in [(0, 1), (2, 0), (2, 6), (3, 1), (3, 65), (6, 0), (8, 25), (9, 0xFF)] {
            let mut bad = good.clone();
            bad[at] = value;
            assert!(read(&bad).is_err(), "{at}={value}");
        }
    }

    /// Dowolne bajty w polach liczbowych nie moga wywolac bledu programu.
    #[test]
    fn survives_any_numbers() {
        let mut seed = 1u32;
        for _ in 0..40 {
            let mut bytes = sample(0, &HOME);
            let mut at = 8;
            for _ in 0..5 {
                at += 1 + usize::from(bytes[at]);
                for byte in &mut bytes[at..at + 58] {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *byte = (seed >> 24) as u8;
                }
                at += 58;
            }
            bytes[4] = seed as u8;
            bytes[6] = 1 + (seed >> 8) as u8 % 168;
            render(&read(&bytes).unwrap());
        }
    }
}
