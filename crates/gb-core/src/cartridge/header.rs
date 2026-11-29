//! Metadatos de la cabecera del cartucho (`0x0100..=0x014F`).

use crate::error::{GbError, GbResult};

/// Nivel de compatibilidad con Game Boy Color indicado en `0x0143`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgbFlag {
    /// Juego clásico DMG sin funciones CGB.
    DmgOnly,
    /// Compatible tanto con DMG como con CGB (`0x80`).
    DmgAndCgb,
    /// Exclusivo de Game Boy Color (`0xC0`, rechazado con aviso claro).
    CgbOnly,
}

/// Familia de controlador de memoria detectada en `0x0147`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapperKind {
    RomOnly,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

/// Información decodificada de la cabecera interna de la ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartridgeHeader {
    pub title: String,
    pub cgb_flag: CgbFlag,
    pub cartridge_type_code: u8,
    pub mapper: MapperKind,
    pub has_battery: bool,
    pub has_timer: bool,
    pub rom_size_bytes: usize,
    pub ram_size_bytes: usize,
    pub header_checksum: u8,
    pub header_checksum_valid: bool,
}

impl CartridgeHeader {
    /// Extrae y valida la cabecera desde los bytes crudos de la ROM.
    pub fn parse(rom: &[u8]) -> GbResult<Self> {
        let _ = rom;
        Err(GbError::NotImplemented("CartridgeHeader::parse"))
    }
}
