//! Subsistema de cartucho: parser de cabecera, mappers MBC0/1/2/3/5 y guardado `.sav`.

pub mod header;
pub mod mbc0;
pub mod mbc1;
pub mod mbc2;
pub mod mbc3;
pub mod mbc5;

use crate::error::{GbError, GbResult};
use header::{CartridgeHeader, CgbFlag, MapperKind};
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
        let header = CartridgeHeader::parse(&rom)?;

        if header.cgb_flag == CgbFlag::CgbOnly {
            return Err(GbError::CgbOnlyUnsupported);
        }

        let mbc = match header.mapper {
            MapperKind::RomOnly => Mbc::Mbc0(Mbc0::new()),
            MapperKind::Mbc1 => Mbc::Mbc1(Mbc1::new()),
            MapperKind::Mbc2 => Mbc::Mbc2(Mbc2::new()),
            MapperKind::Mbc3 => Mbc::Mbc3(Mbc3::new(header.has_timer, clock)),
            MapperKind::Mbc5 => Mbc::Mbc5(Mbc5::new()),
        };

        let ram = vec![0u8; header.ram_size_bytes];

        Ok(Self {
            header,
            rom,
            ram,
            mbc,
            ram_dirty: false,
        })
    }

    /// Lee un byte de la región ROM (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        match &self.mbc {
            Mbc::Mbc0(mbc) => mbc.read(addr, &self.rom, &self.ram),
            Mbc::Mbc1(mbc) => mbc.read(addr, &self.rom, &self.ram),
            Mbc::Mbc2(mbc) => mbc.read(addr, &self.rom),
            Mbc::Mbc3(mbc) => mbc.read(addr, &self.rom, &self.ram),
            Mbc::Mbc5(mbc) => mbc.read(addr, &self.rom, &self.ram),
        }
    }

    /// Escribe en registros de control del MBC (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    pub fn write(&mut self, addr: u16, val: u8) {
        let modified_ram = match &mut self.mbc {
            Mbc::Mbc0(mbc) => mbc.write(addr, val, &mut self.ram),
            Mbc::Mbc1(mbc) => mbc.write(addr, val, &mut self.ram),
            Mbc::Mbc2(mbc) => mbc.write(addr, val),
            Mbc::Mbc3(mbc) => mbc.write(addr, val, &mut self.ram),
            Mbc::Mbc5(mbc) => mbc.write(addr, val, &mut self.ram),
        };
        if modified_ram {
            self.ram_dirty = true;
        }
    }

    /// Exporta la RAM respaldada por batería (y estado RTC en MBC3) para guardar en `.sav`.
    pub fn save_data(&self) -> GbResult<Option<Vec<u8>>> {
        if !self.header.has_battery {
            return Ok(None);
        }
        match &self.mbc {
            Mbc::Mbc0(_) | Mbc::Mbc1(_) | Mbc::Mbc5(_) => {
                if self.ram.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(self.ram.clone()))
                }
            }
            Mbc::Mbc2(mbc) => Ok(Some(mbc.internal_ram.to_vec())),
            Mbc::Mbc3(mbc) => {
                if !mbc.has_timer && self.ram.is_empty() {
                    return Ok(None);
                }
                let mut out = self.ram.clone();
                mbc.append_rtc_save_data(&mut out);
                Ok(Some(out))
            }
        }
    }

    /// Carga datos previamente guardados desde un archivo `.sav`.
    pub fn load_save_data(&mut self, data: &[u8]) -> GbResult<()> {
        if !self.header.has_battery {
            return Ok(());
        }
        match &mut self.mbc {
            Mbc::Mbc0(_) | Mbc::Mbc1(_) | Mbc::Mbc5(_) => {
                if data.len() != self.ram.len() {
                    return Err(GbError::InvalidSaveDataSize {
                        expected: self.ram.len(),
                        actual: data.len(),
                    });
                }
                self.ram.copy_from_slice(data);
                self.ram_dirty = false;
                Ok(())
            }
            Mbc::Mbc2(mbc) => {
                if data.len() != mbc2::MBC2_RAM_SIZE {
                    return Err(GbError::InvalidSaveDataSize {
                        expected: mbc2::MBC2_RAM_SIZE,
                        actual: data.len(),
                    });
                }
                for (dst, &src) in mbc.internal_ram.iter_mut().zip(data.iter()) {
                    *dst = src & 0x0F;
                }
                self.ram_dirty = false;
                Ok(())
            }
            Mbc::Mbc3(mbc) => {
                if data.len() < self.ram.len() {
                    let extra = if mbc.has_timer {
                        mbc3::MBC3_RTC_SAVE_SIZE
                    } else {
                        0
                    };
                    return Err(GbError::InvalidSaveDataSize {
                        expected: self.ram.len() + extra,
                        actual: data.len(),
                    });
                }
                let (ram_part, rtc_part) = data.split_at(self.ram.len());
                if !mbc.load_rtc_save_data(rtc_part) {
                    let extra = if mbc.has_timer {
                        mbc3::MBC3_RTC_SAVE_SIZE
                    } else {
                        0
                    };
                    return Err(GbError::InvalidSaveDataSize {
                        expected: self.ram.len() + extra,
                        actual: data.len(),
                    });
                }
                self.ram.copy_from_slice(ram_part);
                self.ram_dirty = false;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use header::MIN_ROM_SIZE;

    fn make_rom(cart_type: u8, rom_code: u8, ram_code: u8, cgb: u8) -> Vec<u8> {
        let mut rom = vec![0u8; MIN_ROM_SIZE << rom_code];
        rom[0x0143] = cgb;
        rom[0x0147] = cart_type;
        rom[0x0148] = rom_code;
        rom[0x0149] = ram_code;
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        rom
    }

    #[test]
    fn mbc0_reads_rom_and_ignores_rom_writes() {
        let mut rom = make_rom(0x00, 0x00, 0x00, 0x00);
        rom[0x0100] = 0xC3;
        rom[0x7FFF] = 0x99;

        let mut cart = Cartridge::from_rom(rom, None).unwrap();
        assert_eq!(cart.read(0x0100), 0xC3);
        assert_eq!(cart.read(0x7FFF), 0x99);
        assert_eq!(cart.read(0xA000), 0xFF);

        cart.write(0x0100, 0x00);
        assert_eq!(cart.read(0x0100), 0xC3);
    }

    #[test]
    fn rejects_cgb_only_cartridge() {
        let rom = make_rom(0x01, 0x00, 0x00, 0xC0);
        assert!(matches!(
            Cartridge::from_rom(rom, None),
            Err(GbError::CgbOnlyUnsupported)
        ));
    }

    #[test]
    fn mbc1_battery_save_roundtrip_and_dirty_flag() {
        let rom = make_rom(0x03, 0x01, 0x02, 0x00); // MBC1+RAM+BATTERY, 64 KiB ROM, 8 KiB RAM
        let mut cart = Cartridge::from_rom(rom, None).unwrap();
        assert!(!cart.ram_dirty);

        cart.write(0x0000, 0x0A); // Habilita RAM
        cart.write(0xA005, 0x5A);
        assert!(cart.ram_dirty);

        let saved = cart.save_data().unwrap().unwrap();
        assert_eq!(saved.len(), 8 * 1024);
        assert_eq!(saved[5], 0x5A);

        let mut cart2 = Cartridge::from_rom(make_rom(0x03, 0x01, 0x02, 0x00), None).unwrap();
        cart2.load_save_data(&saved).unwrap();
        cart2.write(0x0000, 0x0A);
        assert_eq!(cart2.read(0xA005), 0x5A);
    }

    #[test]
    fn mbc2_battery_save_roundtrip() {
        let rom = make_rom(0x06, 0x01, 0x00, 0x00); // MBC2+BATTERY
        let mut cart = Cartridge::from_rom(rom, None).unwrap();
        cart.write(0x0000, 0x0A);
        cart.write(0xA010, 0x7C);
        assert!(cart.ram_dirty);

        let saved = cart.save_data().unwrap().unwrap();
        assert_eq!(saved.len(), mbc2::MBC2_RAM_SIZE);

        let mut cart2 = Cartridge::from_rom(make_rom(0x06, 0x01, 0x00, 0x00), None).unwrap();
        cart2.load_save_data(&saved).unwrap();
        cart2.write(0x0000, 0x0A);
        assert_eq!(cart2.read(0xA010), 0xFC);
    }

    #[test]
    fn mbc3_timer_and_mbc5_battery_save_roundtrip() {
        // MBC3+TIMER+RAM+BATTERY (0x10)
        let rom3 = make_rom(0x10, 0x01, 0x02, 0x00);
        let mut cart3 = Cartridge::from_rom(rom3, None).unwrap();
        cart3.write(0x0000, 0x0A);
        cart3.write(0x4000, 0x00);
        cart3.write(0xA001, 0x42);
        let saved3 = cart3.save_data().unwrap().unwrap();
        assert_eq!(saved3.len(), 8 * 1024 + mbc3::MBC3_RTC_SAVE_SIZE);

        let mut cart3_reloaded =
            Cartridge::from_rom(make_rom(0x10, 0x01, 0x02, 0x00), None).unwrap();
        cart3_reloaded.load_save_data(&saved3).unwrap();
        cart3_reloaded.write(0x0000, 0x0A);
        assert_eq!(cart3_reloaded.read(0xA001), 0x42);

        // MBC5+RAM+BATTERY (0x1B)
        let rom5 = make_rom(0x1B, 0x01, 0x03, 0x00);
        let mut cart5 = Cartridge::from_rom(rom5, None).unwrap();
        cart5.write(0x0000, 0x0A);
        cart5.write(0x4000, 0x02);
        cart5.write(0xA003, 0x9E);
        let saved5 = cart5.save_data().unwrap().unwrap();
        assert_eq!(saved5.len(), 32 * 1024);

        let mut cart5_reloaded =
            Cartridge::from_rom(make_rom(0x1B, 0x01, 0x03, 0x00), None).unwrap();
        cart5_reloaded.load_save_data(&saved5).unwrap();
        cart5_reloaded.write(0x0000, 0x0A);
        cart5_reloaded.write(0x4000, 0x02);
        assert_eq!(cart5_reloaded.read(0xA003), 0x9E);
    }
}
