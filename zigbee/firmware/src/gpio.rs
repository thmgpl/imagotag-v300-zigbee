//! Najprostsza obsluga pinow EFR32xG22. Sterownik GPIO ze stosu nie zna
//! przerwan z pinu 8 i nie pozwala szybko odwracac kierunku linii danych.

const GPIO: u32 = 0x4003_C000;
const SET: u32 = 0x1000;
const CLR: u32 = 0x2000;
const PORT_STRIDE: u32 = 0x30;
const MODEL: u32 = 0x04;
const MODEH: u32 = 0x0C;
const DOUT: u32 = 0x10;
const DIN: u32 = 0x14;
const LOCK: u32 = 0x300;
const UNLOCK: u32 = 0xA534;
const EXTIPSELL: u32 = 0x400;
const EXTIPINSELL: u32 = 0x408;
const EXTIRISE: u32 = 0x410;
const EXTIFALL: u32 = 0x414;
const IF: u32 = 0x420;
const IEN: u32 = 0x424;

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Mode {
    Disabled = 0,
    Input = 1,
    /// Kierunek podciagania wybiera stan wyjscia (`set`).
    InputPull = 2,
    PushPull = 4,
}

/// Pin: port 0 = A, 1 = B, 2 = C, 3 = D.
#[derive(Clone, Copy)]
pub struct Line {
    port: u32,
    pin: u32,
}

impl Line {
    pub const fn new(port: u32, pin: u32) -> Self {
        Self { port, pin }
    }

    const fn base(self) -> u32 {
        GPIO + self.port * PORT_STRIDE
    }

    #[inline(always)]
    pub fn set(self, high: bool) {
        write(
            self.base() + DOUT + if high { SET } else { CLR },
            1 << self.pin,
        );
    }

    #[inline(always)]
    pub fn get(self) -> bool {
        read(self.base() + DIN) & (1 << self.pin) != 0
    }

    pub fn mode(self, mode: Mode) {
        let (register, shift) = if self.pin < 8 {
            (self.base() + MODEL, self.pin * 4)
        } else {
            (self.base() + MODEH, (self.pin - 8) * 4)
        };
        write(GPIO + LOCK, UNLOCK);
        cortex_m::interrupt::free(|_| {
            write(
                register,
                (read(register) & !(0xF << shift)) | ((mode as u32) << shift),
            );
        });
    }

    /// Ustaw stan, a dopiero potem wlacz pin, zeby nie bylo impulsu.
    pub fn configure(self, mode: Mode, high: bool) {
        self.set(high);
        self.mode(mode);
    }

    /// Przerwanie od zbocza opadajacego na linii EXTI o numerze pinu.
    pub fn falling_interrupt(self) {
        let mask = 1 << self.pin;
        // Rejestry ..H sa zaraz za ..L i obejmuja linie 8-15.
        let bank = (self.pin / 8) * 4;
        let shift = (self.pin % 8) * 4;
        write(GPIO + LOCK, UNLOCK);
        write(GPIO + IEN + CLR, mask);
        cortex_m::interrupt::free(|_| {
            for (register, value) in [(EXTIPSELL, self.port), (EXTIPINSELL, self.pin % 4)] {
                let address = GPIO + register + bank;
                write(address, (read(address) & !(3 << shift)) | (value << shift));
            }
        });
        write(GPIO + EXTIRISE + CLR, mask);
        write(GPIO + EXTIFALL + SET, mask);
        write(GPIO + IF + CLR, mask);
        write(GPIO + IEN + SET, mask);
    }

    /// Skasuj zgloszenie przerwania; `true`, gdy bylo ustawione.
    pub fn take_interrupt(self) -> bool {
        let mask = 1 << self.pin;
        let pending = read(GPIO + IF) & mask != 0;
        if pending {
            write(GPIO + IF + CLR, mask);
        }
        pending
    }
}

#[inline(always)]
fn read(address: u32) -> u32 {
    // SAFETY: rejestry GPIO; zegar portu wlacza `Peripherals::take`.
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

#[inline(always)]
fn write(address: u32, value: u32) {
    // SAFETY: jak wyzej; piny naleza wylacznie do tego programu.
    unsafe { core::ptr::write_volatile(address as *mut u32, value) }
}
