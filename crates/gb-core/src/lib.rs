//! Núcleo puro y determinista del emulador Game Boy original (DMG) `rustboy`.
//!
//! Este crate no depende del sistema operativo, ventanas, audio ni `std::time`,
//! lo que garantiza determinismo exacto y compatibilidad directa con WebAssembly.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

pub mod apu;
pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod debug;
pub mod error;
pub mod gameboy;
pub mod interrupts;
pub mod joypad;
pub mod ppu;
pub mod serial;
pub mod timer;

pub use error::{GbError, GbResult};
pub use gameboy::GameBoy;
