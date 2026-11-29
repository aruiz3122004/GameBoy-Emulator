//! Mapper MBC5 (banco ROM de 9 bits hasta 8 MiB y hasta 128 KiB de RAM).

/// Estado de registros internos de MBC5.
#[derive(Debug, Clone, Default)]
pub struct Mbc5 {
    pub ram_enabled: bool,
    pub rom_bank: u16,
    pub ram_bank: u8,
}
