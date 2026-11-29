//! Mapper MBC1 (hasta 2 MiB de ROM y 32 KiB de RAM con modos de banking 0/1).

/// Estado de registros internos de MBC1.
#[derive(Debug, Clone, Default)]
pub struct Mbc1 {
    pub ram_enabled: bool,
    pub rom_bank_low5: u8,
    pub upper_bits2: u8,
    pub banking_mode: u8,
}
