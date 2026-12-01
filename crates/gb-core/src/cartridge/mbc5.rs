//! Mapper MBC5 (banco ROM de 9 bits hasta 8 MiB y hasta 128 KiB de RAM).

/// Tamaño de cada banco de ROM conmutable en Game Boy (16 KiB).
const ROM_BANK_SIZE: usize = 16 * 1024;

/// Tamaño de cada banco de RAM externa en Game Boy (8 KiB).
const RAM_BANK_SIZE: usize = 8 * 1024;

/// Estado de registros internos de MBC5.
#[derive(Debug, Clone)]
pub struct Mbc5 {
    pub ram_enabled: bool,
    pub rom_bank: u16,
    pub ram_bank: u8,
}

impl Default for Mbc5 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mbc5 {
    /// Crea el controlador MBC5 en su estado inicial (banco ROM 1, RAM deshabilitada).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ram_enabled: false,
            rom_bank: 1,
            ram_bank: 0,
        }
    }

    /// Lee de ROM (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16, rom: &[u8], ram: &[u8]) -> u8 {
        let total_rom_banks = (rom.len() / ROM_BANK_SIZE).max(1);
        match addr {
            0x0000..=0x3FFF => rom.get(usize::from(addr)).copied().unwrap_or(0xFF),
            0x4000..=0x7FFF => {
                // En MBC5 el banco 0 NO se remapea a 1: es válido seleccionar el banco 0.
                let bank = usize::from(self.rom_bank) % total_rom_banks;
                let offset = bank * ROM_BANK_SIZE + usize::from(addr - 0x4000);
                rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled || ram.is_empty() {
                    return 0xFF;
                }
                let offset = (usize::from(self.ram_bank & 0x0F) * RAM_BANK_SIZE
                    + usize::from(addr - 0xA000))
                    % ram.len();
                ram.get(offset).copied().unwrap_or(0xFF)
            }
            _ => 0xFF,
        }
    }

    /// Escribe en registros de control (`0x0000..=0x5FFF`) o en RAM externa (`0xA000..=0xBFFF`).
    /// Devuelve `true` si se modificó la RAM externa.
    pub fn write(&mut self, addr: u16, val: u8, ram: &mut [u8]) -> bool {
        match addr {
            0x0000..=0x1FFF => {
                self.ram_enabled = (val & 0x0F) == 0x0A;
                false
            }
            0x2000..=0x2FFF => {
                self.rom_bank = (self.rom_bank & 0x0100) | u16::from(val);
                false
            }
            0x3000..=0x3FFF => {
                self.rom_bank = (self.rom_bank & 0x00FF) | (u16::from(val & 0x01) << 8);
                false
            }
            0x4000..=0x5FFF => {
                self.ram_bank = val & 0x0F;
                false
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled || ram.is_empty() {
                    return false;
                }
                let offset = (usize::from(self.ram_bank & 0x0F) * RAM_BANK_SIZE
                    + usize::from(addr - 0xA000))
                    % ram.len();
                if let Some(slot) = ram.get_mut(offset) {
                    *slot = val;
                    return true;
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banked_rom_u16(num_banks: usize) -> Vec<u8> {
        let mut rom = vec![0u8; num_banks * ROM_BANK_SIZE];
        for bank in 0..num_banks {
            let bytes = (bank as u16).to_le_bytes();
            rom[bank * ROM_BANK_SIZE] = bytes[0];
            rom[bank * ROM_BANK_SIZE + 1] = bytes[1];
        }
        rom
    }

    #[test]
    fn nine_bit_rom_bank_allows_bank_zero_and_up_to_511() {
        let rom = banked_rom_u16(512); // 8 MiB
        let mut ram = [];
        let mut mbc = Mbc5::new();

        // Banco 0 en 0x4000..=0x7FFF es válido en MBC5 (sin remapeo 0->1).
        mbc.write(0x2000, 0x00, &mut ram);
        mbc.write(0x3000, 0x00, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 0x00);
        assert_eq!(mbc.read(0x4001, &rom, &ram), 0x00);

        // Banco 0x123 = 291.
        mbc.write(0x2000, 0x23, &mut ram);
        mbc.write(0x3000, 0x01, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 0x23);
        assert_eq!(mbc.read(0x4001, &rom, &ram), 0x01);
    }

    #[test]
    fn ram_banking_supports_128kib() {
        let rom = banked_rom_u16(2);
        let mut ram = vec![0u8; 128 * 1024]; // 16 bancos de 8 KiB
        let mut mbc = Mbc5::new();

        mbc.write(0x0000, 0x0A, &mut ram);
        for bank in 0u8..16 {
            mbc.write(0x4000, bank, &mut ram);
            assert!(mbc.write(0xA000, 0xE0 + bank, &mut ram));
        }
        for bank in 0u8..16 {
            mbc.write(0x4000, bank, &mut ram);
            assert_eq!(mbc.read(0xA000, &rom, &ram), 0xE0 + bank);
        }
    }
}
