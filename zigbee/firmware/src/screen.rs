//! Rysowanie: wysyla obraz do panelu (ok. 3 s), a potem czeka na koniec
//! odswiezania (ok. 50 s) miedzy krokami sieci Zigbee.

use core::cell::Cell;

use cortex_m::interrupt::Mutex;
use embassy_time::{Duration, Instant};
use tag_core::battery::MIN_REFRESH_MV;
use tag_core::climate::{Climate, FORMAT_CLIMATE};
use tag_core::cluster::{PanelCluster, PanelStatus};
use tag_core::epd::{
    BUSY_STABLE_MS, Epd, Generation, PanelError, REFRESH_BLIND_MS, REFRESH_TIMEOUT_MS,
};
use tag_core::image::Decoder;
use tag_core::splash::Splash;

use crate::board::PanelLines;
use crate::diag::{self, Field};
use crate::platform;
use crate::spi_flash::ExtFlash;

type Panel = PanelCluster<ExtFlash>;

/// Praca panelu z wlaczona przetwornica, widoczna takze poza [`Screen`].
#[derive(Clone, Copy)]
struct Booster {
    generation: Generation,
    /// `false`: sekwencja wylaczania poszla, trwa rozladowanie.
    refreshing: bool,
}

static BOOSTER: Mutex<Cell<Option<Booster>>> = Mutex::new(Cell::new(None));

fn set_booster(booster: Option<Booster>) {
    cortex_m::interrupt::free(|cs| BOOSTER.borrow(cs).set(booster));
}

/// Dokoncz odswiezanie i wylacz przetwornice po kolei. Potrzebne przed kazdym
/// restartem, bo ten od razu odcina zasilanie panelu. Restart przez watchdog i
/// zanik napiecia sa poza kontrola programu.
pub fn settle() {
    let booster = cortex_m::interrupt::free(|cs| BOOSTER.borrow(cs).take());
    if let Some(Booster { generation, refreshing }) = booster {
        Epd::resume(PanelLines::resume(), generation).settle(refreshing);
    }
}

/// Restart z zamierzenia: po aktualizacji albo na zadanie stosu Zigbee.
pub fn reset() -> ! {
    settle();
    efr32s2_hal::reset::system_reset()
}

#[derive(Clone, Copy)]
enum Content {
    Splash,
    Image { crc: u32 },
}

struct Running {
    content: Content,
    started: Instant,
    seen_low: bool,
    high_since: Option<Instant>,
}

pub struct Screen {
    epd: Epd<PanelLines>,
    ieee: [u8; 8],
    running: Option<Running>,
    /// Kiedy mozna odciac zasilanie panelu po odswiezeniu.
    power_off_at: Option<Instant>,
}

impl Screen {
    pub const fn new(ieee: [u8; 8]) -> Self {
        Self {
            epd: Epd::new(PanelLines::new()),
            ieee,
            running: None,
            power_off_at: None,
        }
    }

    /// Rozpoznaj panel. Bez wysokiego napiecia, obraz sie nie zmienia.
    pub fn probe(&mut self, panel: &mut Panel) -> bool {
        let result = self.epd.probe();
        diag::set(
            Field::PanelProbe,
            match result {
                Ok(_) => 1,
                Err(PanelError::UnknownOtp) => 2,
                Err(_) => 3,
            },
        );
        let [a, b, c] = self.epd.id();
        diag::set(Field::PanelId, u32::from_be_bytes([0, a, b, c]));
        let text = self.epd.panel_text();
        diag::text(Field::PanelText, 4, &text);
        if result.is_err() {
            Self::status(panel, PanelStatus::PanelUnknown);
            return false;
        }
        panel.set_panel(self.epd.colors(), &text);
        true
    }

    fn status(panel: &mut Panel, status: PanelStatus) {
        diag::set(Field::ScreenStatus, status as u32);
        panel.set_status(status);
    }

    pub fn show_splash(&mut self, panel: &mut Panel) {
        self.begin(panel, Content::Splash);
    }

    /// Wywolywane po kazdym kroku sieci.
    pub fn service(&mut self, panel: &mut Panel) {
        if self.running.is_some() {
            self.poll(panel);
        } else if let Some(at) = self.power_off_at {
            if Instant::now() >= at {
                self.epd.power_off();
                self.power_off_at = None;
                set_booster(None);
            }
        } else if panel.take_show()
            && let Some(info) = panel.images.active()
        {
            self.begin(panel, Content::Image { crc: info.crc });
        }
    }

    /// Jak dlugo mozna spac, gdy trwa odswiezanie.
    pub fn wait_limit_ms(&self) -> Option<u32> {
        match &self.running {
            Some(running) if running.high_since.is_some() => Some(BUSY_STABLE_MS + 50),
            Some(_) => Some(1_000),
            None => self.power_off_at.map(|_| 1_000),
        }
    }

    #[inline(never)]
    fn begin(&mut self, panel: &mut Panel, content: Content) {
        let mv = platform::battery_mv();
        if mv != 0 && mv < MIN_REFRESH_MV {
            Self::status(panel, PanelStatus::LowBatterySkip);
            return;
        }
        if self.epd.generation().is_none() && !self.probe(panel) {
            return;
        }
        let started = match content {
            Content::Splash => self.draw_splash(),
            Content::Image { .. } => match panel.images.active() {
                Some(info) if info.format == FORMAT_CLIMATE => self.draw_climate(panel),
                _ => self.draw_image(panel),
            },
        };
        match started {
            Ok(()) => {
                self.note_booster(true);
                Self::status(panel, PanelStatus::Refreshing);
                self.running = Some(Running {
                    content,
                    started: Instant::now(),
                    seen_low: false,
                    high_since: None,
                });
            }
            Err(PanelError::Image) => Self::status(panel, PanelStatus::ImageError),
            Err(_) => {
                panel.note_busy_timeout();
                diag::set(Field::ScreenStatus, PanelStatus::BusyTimeout as u32);
            }
        }
    }

    fn note_booster(&self, refreshing: bool) {
        set_booster(self.epd.generation().map(|generation| Booster { generation, refreshing }));
    }

    #[inline(never)]
    fn draw_splash(&mut self) -> Result<(), PanelError> {
        let text = self.epd.panel_text();
        let splash = Splash::new(&text, self.epd.colors(), self.ieee);
        self.epd.start(platform::celsius(), |line, out| {
            splash.line(line, out);
            Ok(())
        })
    }

    #[inline(never)]
    fn draw_image(&mut self, panel: &mut Panel) -> Result<(), PanelError> {
        let epd = &mut self.epd;
        panel
            .images
            .with_active(|mut source, info| {
                diag::set(Field::ImageLength, info.length);
                let mut decoder = Decoder::new(&mut source, info.length, info.format);
                decoder.check().map_err(|_| PanelError::Image)?;
                epd.start(platform::celsius(), |line, out| {
                    if line == 0 {
                        decoder.rewind();
                    }
                    decoder.next_line(out).map_err(|_| ())
                })
            })
            .unwrap_or(Err(PanelError::Image))
    }

    /// Ekran rysowany na miejscu z samych liczb.
    #[inline(never)]
    fn draw_climate(&mut self, panel: &mut Panel) -> Result<(), PanelError> {
        let mut climate = panel
            .images
            .with_active(|source, info| {
                diag::set(Field::ImageLength, info.length);
                Climate::read(source, info.length)
            })
            .and_then(Result::ok)
            .ok_or(PanelError::Image)?;
        climate.set_colors(self.epd.colors());
        self.epd.start(platform::celsius(), |line, out| {
            climate.line(line, out);
            Ok(())
        })
    }

    fn poll(&mut self, panel: &mut Panel) {
        let Some(running) = &mut self.running else {
            return;
        };
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(running.started).as_millis() as u32;
        if self.epd.busy_high() {
            running.high_since.get_or_insert(now);
        } else {
            running.seen_low = true;
            running.high_since = None;
        }
        let stable = running
            .high_since
            .is_some_and(|since| (now - since).as_millis() >= u64::from(BUSY_STABLE_MS));
        let finished = if running.seen_low {
            stable
        } else {
            // Linia BUSY nie reaguje (np. urwany pad 11): stala przerwa.
            elapsed >= REFRESH_BLIND_MS
        };
        let failed = !finished && elapsed >= REFRESH_TIMEOUT_MS;
        if !finished && !failed {
            return;
        }

        let content = running.content;
        diag::set(Field::BusySeenLow, u32::from(running.seen_low));
        diag::set(Field::LastRefreshMs, elapsed);
        self.running = None;
        match self.epd.finish() {
            0 => {
                self.epd.power_off();
                set_booster(None);
            }
            rest => {
                // Od teraz, a nie od `now`: `finish` trwa od 0,4 do 5,4 s.
                self.power_off_at = Some(Instant::now() + Duration::from_millis(u64::from(rest)));
                self.note_booster(false);
            }
        }
        if failed {
            panel.note_busy_timeout();
            diag::set(Field::ScreenStatus, PanelStatus::BusyTimeout as u32);
            return;
        }
        diag::add(Field::Refreshes);
        match content {
            Content::Splash => panel.images.mark_splash_shown(),
            Content::Image { crc } => panel.note_refreshed(crc),
        }
        Self::status(panel, PanelStatus::Ok);
    }
}
