//! Mapper MBC1 (hasta 2 MiB de ROM y 32 KiB de RAM con modos de banking 0/1).

/// Tamaño de cada banco de ROM conmutable en Game Boy (16 KiB).
const ROM_BANK_SIZE: usize = 16 * 1024;

/// Tamaño de cada banco de RAM externa en Game Boy (8 KiB).
const RAM_BANK_SIZE: usize = 8 * 1024;

/// Estado de registros internos de MBC1.
#[derive(Debug, Clone, Default)]
pub struct Mbc1 {
    pub ram_enabled: bool,
    pub rom_bank_low5: u8,
    pub upper_bits2: u8,
    pub banking_mode: u8,
}

impl Mbc1 {
    /// Crea el controlador MBC1 en su estado de encendido inicial (banco ROM 1, modo 0).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ram_enabled: false,
            rom_bank_low5: 1,
            upper_bits2: 0,
            banking_mode: 0,
        }
    }

    /// Calcula el banco efectivo para la ventana baja `0x0000..=0x3FFF`.
    ///
    /// En modo 0 siempre apunta al banco 0; en modo 1 usa los 2 bits altos desplazados
    /// (`0x00`, `0x20`, `0x40` o `0x60`) enmascarados al número real de bancos de la ROM.
    #[must_use]
    pub fn rom_bank_zero(&self, total_rom_banks: usize) -> usize {
        let banks = total_rom_banks.max(1);
        if (self.banking_mode & 0x01) == 0 {
            0
        } else {
            let raw_bank = usize::from(self.upper_bits2 & 0x03) << 5;
            raw_bank % banks
        }
    }

    /// Calcula el banco efectivo para la ventana alta `0x4000..=0x7FFF`.
    ///
    /// Regla hardware crítica (Pan Docs / Mooneye): la traducción `0 -> 1` examina
    /// los 5 bits completos del registro bajo *antes* de aplicar la máscara del
    /// tamaño físico de la ROM. Así, escribir `0x10` en una ROM de 256 KiB (16 bancos)
    /// supera la comprobación `!= 0` y al enmascarar con `0x0F` mapea el banco 0.
    #[must_use]
    pub fn rom_bank_high(&self, total_rom_banks: usize) -> usize {
        let banks = total_rom_banks.max(1);
        let low5_raw = self.rom_bank_low5 & 0x1F;
        let low5 = if low5_raw == 0 { 1 } else { low5_raw };
        let raw_bank = (usize::from(self.upper_bits2 & 0x03) << 5) | usize::from(low5);
        raw_bank % banks
    }

    /// Lee de ROM (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16, rom: &[u8], ram: &[u8]) -> u8 {
        let total_rom_banks = (rom.len() / ROM_BANK_SIZE).max(1);
        match addr {
            0x0000..=0x3FFF => {
                let bank = self.rom_bank_zero(total_rom_banks);
                let offset = bank * ROM_BANK_SIZE + usize::from(addr);
                rom.get(offset).copied().unwrap_or(0xFF)
            }
            0x4000..=0x7FFF => {
                let bank = self.rom_bank_high(total_rom_banks);
                let offset = bank * ROM_BANK_SIZE + usize::from(addr - 0x4000);
                rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled || ram.is_empty() {
                    return 0xFF;
                }
                let offset = self.effective_ram_offset(addr, ram.len());
                ram.get(offset).copied().unwrap_or(0xFF)
            }
            _ => 0xFF,
        }
    }

    /// Escribe en registros de control (`0x0000..=0x7FFF`) o en RAM externa (`0xA000..=0xBFFF`).
    /// Devuelve `true` si se modificó el contenido de la RAM externa.
    pub fn write(&mut self, addr: u16, val: u8, ram: &mut [u8]) -> bool {
        match addr {
            // Habilitación de RAM: solo el nibble inferior 0x0A la activa.
            0x0000..=0x1FFF => {
                self.ram_enabled = (val & 0x0F) == 0x0A;
                false
            }
            // Selector de banco ROM (5 bits inferiores).
            0x2000..=0x3FFF => {
                self.rom_bank_low5 = val & 0x1F;
                false
            }
            // Selector de banco RAM o bits 5-6 del banco ROM.
            0x4000..=0x5FFF => {
                self.upper_bits2 = val & 0x03;
                false
            }
            // Modo de banking: 0 = ROM simple / RAM fija en 0, 1 = ROM/RAM avanzada.
            0x6000..=0x7FFF => {
                self.banking_mode = val & 0x01;
                false
            }
            0xA000..=0xBFFF => {
                if !self.ram_enabled || ram.is_empty() {
                    return false;
                }
                let offset = self.effective_ram_offset(addr, ram.len());
                if let Some(slot) = ram.get_mut(offset) {
                    *slot = val;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Calcula el desplazamiento real en RAM respetando el modo 0/1 y el tamaño físico del chip.
    fn effective_ram_offset(&self, addr: u16, ram_len: usize) -> usize {
        let ram_bank = if (self.banking_mode & 0x01) == 0 {
            0
        } else {
            usize::from(self.upper_bits2 & 0x03)
        };
        let raw_offset = ram_bank * RAM_BANK_SIZE + usize::from(addr - 0xA000);
        raw_offset % ram_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crea una ROM donde el primer byte de cada banco de 16 KiB almacena su propio índice.
    fn banked_rom(num_banks: usize) -> Vec<u8> {
        let mut rom = vec![0u8; num_banks * ROM_BANK_SIZE];
        for bank in 0..num_banks {
            rom[bank * ROM_BANK_SIZE] = bank as u8;
        }
        rom
    }

    #[test]
    fn remaps_bank_zero_to_one_including_upper_bit_multiples() {
        let rom = banked_rom(128); // 2 MiB (bancos 0..=127)
        let mut ram = [];
        let mut mbc = Mbc1::new();

        // Al arrancar lee el banco 0 en 0x0000 y el banco 1 en 0x4000.
        assert_eq!(mbc.read(0x0000, &rom, &ram), 0);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 1);

        // Escribir 0x00 o 0x20 deja los 5 bits bajos en 0, por lo que se traduce a 1.
        mbc.write(0x2000, 0x00, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 1);

        mbc.write(0x2000, 0x20, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 1);

        // Con upper_bits2 = 1..=3 y low5 = 0, los bancos 0x20/0x40/0x60 pasan a 0x21/0x41/0x61.
        for upper in 1u8..=3 {
            mbc.write(0x4000, upper, &mut ram);
            mbc.write(0x2000, 0x00, &mut ram);
            assert_eq!(mbc.read(0x4000, &rom, &ram), (upper << 5) | 1);
        }
    }

    #[test]
    fn masks_rom_banks_after_five_bit_zero_translation() {
        // 64 KiB = 4 bancos (máscara efectiva 0x03).
        let rom_64k = banked_rom(4);
        let mut ram = [];
        let mut mbc = Mbc1::new();

        // Banco 5 (0b00101 != 0) -> enmascarado con 0x03 da banco 1.
        mbc.write(0x2000, 5, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom_64k, &ram), 1);

        // Banco 4 (0b00100 != 0 en el registro de 5 bits) -> evita el 0->1 y al enmascarar da banco 0.
        mbc.write(0x2000, 4, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom_64k, &ram), 0);

        // 256 KiB = 16 bancos: escribir 0x10 selecciona banco 0 en 0x4000..=0x7FFF.
        let rom_256k = banked_rom(16);
        mbc.write(0x2000, 0x10, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom_256k, &ram), 0);
    }

    #[test]
    fn mode_0_vs_mode_1_switches_low_rom_window_and_ram_banks() {
        let rom = banked_rom(128); // 2 MiB
        let mut ram = vec![0u8; 32 * 1024]; // 4 bancos de 8 KiB
        let mut mbc = Mbc1::new();

        // Con RAM deshabilitada devuelve 0xFF e ignora escrituras.
        assert_eq!(mbc.read(0xA000, &rom, &ram), 0xFF);
        assert!(!mbc.write(0xA000, 0x42, &mut ram));

        // Cualquier valor con nibble bajo 0x0A habilita la RAM.
        mbc.write(0x0000, 0xFA, &mut ram);
        assert!(mbc.ram_enabled);

        // En modo 1 podemos escribir un marcador distinto en cada uno de los 4 bancos de RAM.
        mbc.write(0x6000, 1, &mut ram);
        for bank in 0u8..4 {
            mbc.write(0x4000, bank, &mut ram);
            assert!(mbc.write(0xA000, 0xB0 + bank, &mut ram));
            // Además, 0x0000..=0x3FFF refleja el banco 0x00, 0x20, 0x40, 0x60.
            assert_eq!(mbc.read(0x0000, &rom, &ram), bank << 5);
        }

        // Con upper_bits2 = 3 en modo 1 leemos banco RAM 3 (0xB3) y ROM baja 0x60.
        assert_eq!(mbc.read(0xA000, &rom, &ram), 0xB3);
        assert_eq!(mbc.read(0x0000, &rom, &ram), 0x60);

        // Al volver a modo 0, 0x0000 vuelve al banco 0 y 0xA000 vuelve al banco RAM 0 (0xB0),
        // pero 0x4000 sigue usando upper_bits2 (0x60 | 1 = 0x61).
        mbc.write(0x6000, 0, &mut ram);
        assert_eq!(mbc.read(0x0000, &rom, &ram), 0x00);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 0xB0);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 0x61);

        // Cualquier valor sin nibble 0x0A deshabilita la RAM.
        mbc.write(0x0000, 0x00, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 0xFF);
    }

    #[test]
    fn wraps_ram_bank_on_8kib_cartridge_in_mode_1() {
        let rom = banked_rom(4);
        let mut ram = vec![0u8; 8 * 1024]; // Solo 1 banco físico de 8 KiB
        let mut mbc = Mbc1::new();

        mbc.write(0x0000, 0x0A, &mut ram);
        mbc.write(0x6000, 1, &mut ram);
        mbc.write(0x4000, 0, &mut ram);
        mbc.write(0xA123, 0x77, &mut ram);

        // Seleccionar el banco 3 de RAM en modo 1 hace espejo sobre los únicos 8 KiB presentes.
        mbc.write(0x4000, 3, &mut ram);
        assert_eq!(mbc.read(0xA123, &rom, &ram), 0x77);
    }
}
