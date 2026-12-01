//! Mapper MBC2 (hasta 256 KiB de ROM y 512 nibbles x 4 bits de RAM interna).

/// Tamaño de cada banco de ROM conmutable en Game Boy (16 KiB).
const ROM_BANK_SIZE: usize = 16 * 1024;

/// Tamaño de la RAM interna de MBC2 (512 posiciones de 4 bits).
pub const MBC2_RAM_SIZE: usize = 512;

/// Estado de registros y RAM integrada de 512x4 bits de MBC2.
#[derive(Debug, Clone)]
pub struct Mbc2 {
    pub ram_enabled: bool,
    pub rom_bank: u8,
    pub internal_ram: Box<[u8; MBC2_RAM_SIZE]>,
}

impl Default for Mbc2 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mbc2 {
    /// Crea el controlador MBC2 en su estado inicial (RAM deshabilitada, banco ROM 1).
    #[must_use]
    pub fn new() -> Self {
        Self {
            ram_enabled: false,
            rom_bank: 1,
            internal_ram: Box::new([0; MBC2_RAM_SIZE]),
        }
    }

    /// Lee de ROM (`0x0000..=0x7FFF`) o de la RAM interna de 512x4 bits (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16, rom: &[u8]) -> u8 {
        let total_rom_banks = (rom.len() / ROM_BANK_SIZE).max(1);
        match addr {
            0x0000..=0x3FFF => rom.get(usize::from(addr)).copied().unwrap_or(0xFF),
            0x4000..=0x7FFF => {
                let bank = usize::from(self.rom_bank.max(1)) % total_rom_banks;
                let offset = bank * ROM_BANK_SIZE + usize::from(addr - 0x4000);
                rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled {
                    return 0xFF;
                }
                // Solo se decodifican los 9 bits bajos (espejo cada 512 bytes en A000..=BFFF).
                let index = usize::from(addr & 0x01FF);
                // Los 4 bits altos no existen en hardware y se leen a 1.
                0xF0 | (self.internal_ram[index] & 0x0F)
            }
            _ => 0xFF,
        }
    }

    /// Escribe en registros de control (`0x0000..=0x3FFF`) o RAM interna (`0xA000..=0xBFFF`).
    /// Devuelve `true` si se modificó la RAM interna.
    pub fn write(&mut self, addr: u16, val: u8) -> bool {
        match addr {
            0x0000..=0x3FFF => {
                // El bit 8 de la dirección distingue control de RAM (0) de banco ROM (1).
                if (addr & 0x0100) == 0 {
                    self.ram_enabled = (val & 0x0F) == 0x0A;
                } else {
                    let bank = val & 0x0F;
                    self.rom_bank = if bank == 0 { 1 } else { bank };
                }
                false
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled {
                    return false;
                }
                let index = usize::from(addr & 0x01FF);
                self.internal_ram[index] = val & 0x0F;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banked_rom(num_banks: usize) -> Vec<u8> {
        let mut rom = vec![0u8; num_banks * ROM_BANK_SIZE];
        for bank in 0..num_banks {
            rom[bank * ROM_BANK_SIZE] = bank as u8;
        }
        rom
    }

    #[test]
    fn addr_bit_8_selects_ram_enable_vs_rom_bank() {
        let rom = banked_rom(16); // 256 KiB
        let mut mbc = Mbc2::new();

        assert_eq!(mbc.read(0x0000, &rom), 0);
        assert_eq!(mbc.read(0x4000, &rom), 1);

        // Bit 8 = 1 (0x0100..): selecciona banco ROM (0 -> 1, 5 -> 5).
        mbc.write(0x2100, 5);
        assert_eq!(mbc.read(0x4000, &rom), 5);
        mbc.write(0x2100, 0x10); // Solo importan los 4 bits bajos -> 0 -> 1.
        assert_eq!(mbc.read(0x4000, &rom), 1);

        // Bit 8 = 0 (0x0000..): habilita/deshabilita RAM; no cambia el banco ROM.
        mbc.write(0x0100, 3);
        mbc.write(0x0000, 0x0A);
        assert!(mbc.ram_enabled);
        assert_eq!(mbc.read(0x4000, &rom), 3);

        mbc.write(0x0000, 0x00);
        assert!(!mbc.ram_enabled);
    }

    #[test]
    fn internal_ram_is_4bit_and_echoes_every_512_bytes() {
        let rom = banked_rom(2);
        let mut mbc = Mbc2::new();

        assert_eq!(mbc.read(0xA000, &rom), 0xFF);
        assert!(!mbc.write(0xA000, 0xAB));

        mbc.write(0x0000, 0x0A);
        assert!(mbc.write(0xA005, 0xAB));
        // Solo conserva el nibble bajo (0x0B) y devuelve bits altos a 1 (0xFB).
        assert_eq!(mbc.read(0xA005, &rom), 0xFB);
        // Espejo en 0xA205 y 0xBE05.
        assert_eq!(mbc.read(0xA205, &rom), 0xFB);
        assert_eq!(mbc.read(0xBE05, &rom), 0xFB);
    }
}
