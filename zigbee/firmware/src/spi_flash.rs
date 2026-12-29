//! Zewnetrzna pamiec Winbond W25Q40 (512 KB), SPI programowe, tryb 0.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use tag_core::store::Nor;

use crate::board::delay_us;
use crate::gpio::{Line, Mode};

const FLASH_CS: Line = Line::new(0, 5);
const FLASH_CLK: Line = Line::new(0, 0);
const FLASH_MOSI: Line = Line::new(1, 0);
const FLASH_MISO: Line = Line::new(0, 4);

const CAPACITY: u32 = 512 * 1024;
const BUSY: u8 = 1;

/// Wspolny dla wszystkich uchwytow, bo pamiec jest jedna.
static ASLEEP: AtomicBool = AtomicBool::new(true);

/// Uchwyt mozna kopiowac: magazyn obrazow i aktualizacja uzywaja roznych
/// obszarow, a kazda operacja konczy sie przed nastepna.
#[derive(Clone, Copy)]
pub struct ExtFlash {
    present: bool,
}

impl ExtFlash {
    /// Wybudz pamiec i odczytaj jej identyfikator JEDEC.
    pub fn init() -> (Self, [u8; 3]) {
        FLASH_CS.configure(Mode::PushPull, true);
        FLASH_CLK.configure(Mode::PushPull, false);
        FLASH_MOSI.configure(Mode::PushPull, false);
        FLASH_MISO.configure(Mode::InputPull, false);
        ASLEEP.store(true, Relaxed);
        let mut flash = Self { present: true };
        flash.wake();
        // Po resecie w trakcie kasowania pamiec konczy je jeszcze do 300 ms i
        // do tego czasu pomija inne polecenia, takze odczyt identyfikatora.
        let _ = flash.wait_idle(1_000, 500_000);
        let mut id = [0u8; 3];
        flash.transfer(&[0x9F], &[], &mut id);
        // Pojemnosc to 2^id[2]; potrzebne jest co najmniej 512 KB.
        flash.present = id[0] != 0 && id[0] != 0xFF && (0x13..=0x18).contains(&id[2]);
        (flash, id)
    }

    pub const fn present(&self) -> bool {
        self.present
    }

    /// Uspij pamiec (ok. 1 uA). Kazda operacja sama ja wybudzi.
    ///
    /// Zajeta pamiec pominelaby polecenie, wiec wtedy zostaje oznaczona jako
    /// wybudzona i nastepne wywolanie probuje znowu.
    pub fn sleep(&mut self) {
        if !ASLEEP.load(Relaxed) && self.wait_idle(100, 20_000).is_ok() {
            self.transfer(&[0xB9], &[], &mut []);
            ASLEEP.store(true, Relaxed);
        }
    }

    /// Uspij pamiec niezaleznie od tego, co robil z nia program.
    pub fn power_down() {
        let (mut flash, _) = Self::init();
        flash.sleep();
    }

    fn wake(&mut self) {
        if ASLEEP.load(Relaxed) {
            self.transfer(&[0xAB], &[], &mut []);
            delay_us(50);
            ASLEEP.store(false, Relaxed);
        }
    }

    fn transfer(&mut self, command: &[u8], data: &[u8], out: &mut [u8]) {
        FLASH_CS.set(false);
        for &byte in command.iter().chain(data) {
            for bit in (0..8).rev() {
                FLASH_MOSI.set(byte >> bit & 1 != 0);
                FLASH_CLK.set(true);
                cortex_m::asm::nop();
                FLASH_CLK.set(false);
            }
        }
        FLASH_MOSI.set(false);
        for byte in out {
            for _ in 0..8 {
                cortex_m::asm::nop();
                *byte = *byte << 1 | u8::from(FLASH_MISO.get());
                FLASH_CLK.set(true);
                cortex_m::asm::nop();
                FLASH_CLK.set(false);
            }
        }
        FLASH_CS.set(true);
    }

    fn check(&mut self, address: u32, length: usize) -> Result<(), ()> {
        if !self.present || address + length as u32 > CAPACITY {
            return Err(());
        }
        self.wake();
        Ok(())
    }

    fn wait_idle(&mut self, step_us: u32, timeout_us: u32) -> Result<(), ()> {
        let mut waited = 0;
        while waited < timeout_us {
            let mut status = [0u8];
            self.transfer(&[0x05], &[], &mut status);
            if status[0] & BUSY == 0 {
                return Ok(());
            }
            delay_us(step_us);
            waited += step_us;
        }
        Err(())
    }

    fn verify(&mut self, address: u32, data: &[u8]) -> Result<(), ()> {
        let mut back = [0u8; 32];
        for (index, part) in data.chunks(32).enumerate() {
            self.transfer(
                &with_address(0x03, address + index as u32 * 32),
                &[],
                &mut back[..part.len()],
            );
            if back[..part.len()] != *part {
                return Err(());
            }
        }
        Ok(())
    }
}

const fn with_address(command: u8, address: u32) -> [u8; 4] {
    let [_, a, b, c] = address.to_be_bytes();
    [command, a, b, c]
}

impl Nor for ExtFlash {
    fn read(&mut self, address: u32, out: &mut [u8]) -> Result<(), ()> {
        self.check(address, out.len())?;
        self.transfer(&with_address(0x03, address), &[], out);
        Ok(())
    }

    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), ()> {
        self.check(address, data.len())?;
        self.transfer(&[0x06], &[], &mut []);
        self.transfer(&with_address(0x02, address), data, &mut []);
        self.wait_idle(50, 20_000)?;
        self.verify(address, data)
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), ()> {
        self.check(address, 4096)?;
        self.transfer(&[0x06], &[], &mut []);
        self.transfer(&with_address(0x20, address), &[], &mut []);
        self.wait_idle(1_000, 1_000_000)
    }
}
