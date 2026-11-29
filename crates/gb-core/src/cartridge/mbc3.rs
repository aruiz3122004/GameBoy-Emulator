//! Mapper MBC3 (hasta 2 MiB de ROM, 32 KiB de RAM y reloj en tiempo real RTC con latch).

use crate::cartridge::Clock;

/// Estado de registros de bancos y reloj RTC de MBC3.
pub struct Mbc3 {
    pub ram_and_rtc_enabled: bool,
    pub rom_bank: u8,
    pub ram_bank_or_rtc_reg: u8,
    pub clock: Option<Box<dyn Clock>>,
}
