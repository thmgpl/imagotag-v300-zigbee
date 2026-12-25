//! Czesc firmware'u, ktora nie dotyka rejestrow: dekoder obrazu, magazyn
//! obrazow w zewnetrznym flashu, sekwencja panelu 5,81" i klaster Zigbee.
//! Dzieki temu mozna ja testowac na komputerze (`cargo test`).

#![cfg_attr(not(test), no_std)]

pub mod battery;
pub mod climate;
mod climate_font;
pub mod cluster;
pub mod crc;
pub mod epd;
pub mod image;
pub mod inflate;
pub mod splash;
mod splash_font;
pub mod store;
pub mod update;

/// Linie natywne panelu (kolumny obrazu w poziomie).
pub const LINES: usize = 720;
/// Piksele w jednej linii natywnej.
pub const LINE_PIXELS: usize = 256;
/// Bajty linii obrazu: 2 bity na piksel, pierwszy piksel w bitach 7..6.
pub const LINE_BYTES: usize = LINE_PIXELS / 4;
/// Bajty linii jednej plaszczyzny panelu: 1 bit na piksel, MSB pierwszy.
pub const PLANE_LINE_BYTES: usize = LINE_PIXELS / 8;
/// Caly obraz po rozpakowaniu.
pub const IMAGE_BYTES: usize = LINES * LINE_BYTES;

pub const BLACK: u8 = 0;
pub const WHITE: u8 = 1;
pub const YELLOW: u8 = 2;
pub const RED: u8 = 3;
