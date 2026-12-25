//! Program startowy etykiety. Przy kazdym starcie sprawdza w pamieci
//! zewnetrznej, czy jest nowy program do zainstalowania albo nieudany do
//! wycofania (`tag_core::update`), i uruchamia program etykiety.

#![no_std]
#![no_main]

#[path = "../../firmware/src/gpio.rs"]
#[allow(dead_code)]
mod gpio;
#[path = "../../firmware/src/spi_flash.rs"]
#[allow(dead_code)]
mod spi_flash;

mod board {
    /// Procesor startuje z zegarem 19 MHz; zapas nie szkodzi.
    pub fn delay_us(us: u32) {
        cortex_m::asm::delay(us * 20);
    }
}

use core::ptr::{addr_of_mut, read_volatile};

use efr32s2_hal::flash::Efr32s2Flash;
use efr32s2_hal::peripherals::Peripherals;
#[allow(unused_imports)]
use efr32s2_hal::vectors::__INTERRUPTS;
use embedded_storage::nor_flash::NorFlash;
use gpio::{Line, Mode};
use spi_flash::ExtFlash;
use tag_core::crc::crc32;
use tag_core::inflate::Inflate;
use tag_core::update::{self, Boot, PROGRAM_PAGE, PROGRAM_SIZE, PROGRAM_START, Program};

/// HIGH = panel bez zasilania.
const PANEL_OFF: Line = Line::new(2, 6);

struct Internal(Efr32s2Flash);

impl Program for Internal {
    fn write_page(&mut self, offset: u32, data: &[u8]) -> Result<(), ()> {
        if offset % PROGRAM_PAGE != 0 || offset >= PROGRAM_SIZE || data.len() as u32 > PROGRAM_PAGE {
            return Err(());
        }
        let start = PROGRAM_START + offset;
        self.0.erase(start, start + PROGRAM_PAGE).map_err(|_| ())?;
        let (words, rest) = data.split_at(data.len() & !3);
        self.0.write(start, words).map_err(|_| ())?;
        if !rest.is_empty() {
            let mut last = [0xFF; 4];
            last[..rest.len()].copy_from_slice(rest);
            self.0.write(start + words.len() as u32, &last).map_err(|_| ())?;
        }
        Ok(())
    }

    fn crc(&mut self, length: u32) -> u32 {
        // SAFETY: pamiec programu jest zawsze widoczna pod tym adresem, a
        // w czasie obliczania nikt jej nie zapisuje.
        crc32(unsafe {
            core::slice::from_raw_parts(PROGRAM_START as *const u8, length.min(PROGRAM_SIZE) as usize)
        })
    }
}

#[cortex_m_rt::entry]
fn main() -> ! {
    static mut INFLATE: Inflate = Inflate::new();

    let Some(chip) = Peripherals::take() else { halt() };
    PANEL_OFF.configure(Mode::PushPull, true);
    let (mut flash, _) = ExtFlash::init();
    // Bez pamieci zewnetrznej nie ma czego instalowac.
    if flash.present() && update::boot(&mut flash, &mut Internal(chip.flash), INFLATE) == Boot::Incomplete {
        halt();
    }
    start_program()
}

fn start_program() -> ! {
    let table = PROGRAM_START as *const u32;
    // SAFETY: poczatek obszaru programu; tablica wektorow jest sprawdzana
    // przed skokiem, a przerwania nie sa jeszcze wlaczone.
    unsafe {
        if !update::vectors_valid(read_volatile(table), read_volatile(table.add(1))) {
            halt();
        }
        let scb = cortex_m::peripheral::SCB::PTR.cast_mut();
        addr_of_mut!((*scb).vtor).cast::<u32>().write_volatile(PROGRAM_START);
        cortex_m::asm::dsb();
        cortex_m::asm::isb();
        cortex_m::asm::bootload(table)
    }
}

/// Nie ma czego uruchomic. Wlozenie baterii od nowa ponawia probe.
fn halt() -> ! {
    cortex_m::interrupt::disable();
    loop {
        cortex_m::asm::wfi();
    }
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    halt()
}
