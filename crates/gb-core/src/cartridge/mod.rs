//! Subsistema de cartucho: parser de cabecera, mappers MBC0/1/2/3/5 y guardado `.sav`.

pub mod header;
pub mod mbc0;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;
pub mod mbc5;

use crate::error::{GbError, GbResult};
use header::CartridgeHeader;
use mbc0::Mbc0;
use mbc1::Mbc1;
use mbc2::Mbc2;
use mbc3::Mbc3;
use mbc5::Mbc5;

/// Reloj inyectable para el Real-Time Clock (RTC) de MBC3.
///
/// Decisión de diseño: evitamos `std::time` dentro de `gb-core` para conservar
/// determinismo absoluto en tests y compatibilidad directa con `wasm32-unknown-unknown`.
pub trait Clock {
    /// Devuelve el tiempo actual en segundos Unix desde el epoch.
    fn now_unix_secs(&self) -> u64;
}

/// Despacho cerrado de controladores de bancos de memoria (MBC).
///
/// Decisión de diseño: usamos un `enum` en lugar de `Box<dyn Mbc>` porque el conjunto de
/// mappers DMG es fijo (5 tipos); esto elimina indirección virtual en cada acceso de memoria,
/// evita asignaciones dinámicas y simplifica el clonado/serialización para save states.
pub enum Mbc {
    Mbc0(Mbc0),
    Mbc1(Mbc1),
    Mbc2(Mbc2),
    Mbc3(Mbc3),
    Mbc5(Mbc5),
}

/// Cartucho insertado en la consola: metadatos de cabecera, ROM, RAM y mapper activo.
pub struct Cartridge {
    pub header: CartridgeHeader,
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub mbc: Mbc,
    pub ram_dirty: bool,
}

impl Cartridge {
    /// Analiza los bytes de una ROM y construye el cartucho con el mapper adecuado.
    pub fn from_rom(rom: Vec<u8>, clock: Option<Box<dyn Clock>>) -> GbResult<Self> {
        let _ = (rom, clock);
        Err(GbError::NotImplemented("Cartridge::from_rom"))
    }

    /// Lee un byte de la región ROM (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe en registros de control del MBC (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    pub fn write(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }

    /// Exporta la RAM respaldada por batería (y estado RTC en MBC3) para guardar en `.sav`.
    pub fn save_data(&self) -> GbResult<Option<Vec<u8>>> {
        Err(GbError::NotImplemented("Cartridge::save_data"))
    }

    /// Carga datos previamente guardados desde un archivo `.sav`.
    pub fn load_save_data(&mut self, data: &[u8]) -> GbResult<()> {
        let _ = data;
        Err(GbError::NotImplemented("Cartridge::load_save_data"))
    }
}
