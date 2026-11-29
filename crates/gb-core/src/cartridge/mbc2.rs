//! Mapper MBC2 (hasta 256 KiB de ROM y 512 nibbles x 4 bits de RAM interna).

/// Estado de registros y RAM integrada de 512x4 bits de MBC2.
#[derive(Debug, Clone)]
pub struct Mbc2 {
    pub ram_enabled: bool,
    pub rom_bank: u8,
    pub internal_ram: Box<[u8; 512]>,
}

impl Default for Mbc2 {
    fn default() -> Self {
        Self {
            ram_enabled: false,
            rom_bank: 1,
            internal_ram: Box::new([0; 512]),
        }
    }
}
