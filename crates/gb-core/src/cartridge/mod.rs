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
        let _ = clock;
        let header = CartridgeHeader::parse(&rom)?;

        if header.cgb_flag == CgbFlag::CgbOnly {
            return Err(GbError::CgbOnlyUnsupported);
        }

        let mbc = match header.mapper {
            MapperKind::RomOnly => Mbc::Mbc0(Mbc0::new()),
            MapperKind::Mbc1 => Mbc::Mbc1(Mbc1::new()),
            MapperKind::Mbc2 => return Err(GbError::NotImplemented("mapper MBC2")),
            MapperKind::Mbc3 => return Err(GbError::NotImplemented("mapper MBC3")),
            MapperKind::Mbc5 => return Err(GbError::NotImplemented("mapper MBC5")),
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
            Mbc::Mbc2(_) | Mbc::Mbc3(_) | Mbc::Mbc5(_) => 0xFF,
        }
    }

    /// Escribe en registros de control del MBC (`0x0000..=0x7FFF`) o RAM externa (`0xA000..=0xBFFF`).
    pub fn write(&mut self, addr: u16, val: u8) {
        let modified_ram = match &mut self.mbc {
            Mbc::Mbc0(mbc) => mbc.write(addr, val, &mut self.ram),
            Mbc::Mbc1(mbc) => mbc.write(addr, val, &mut self.ram),
            Mbc::Mbc2(_) | Mbc::Mbc3(_) | Mbc::Mbc5(_) => false,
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
            Mbc::Mbc0(_) | Mbc::Mbc1(_) => {
                if self.ram.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(self.ram.clone()))
                }
            }
            Mbc::Mbc2(_) | Mbc::Mbc3(_) | Mbc::Mbc5(_) => {
                Err(GbError::NotImplemented("guardado MBC2/MBC3/MBC5"))
            }
        }
    }

    /// Carga datos previamente guardados desde un archivo `.sav`.
    pub fn load_save_data(&mut self, data: &[u8]) -> GbResult<()> {
        if !self.header.has_battery {
            return Ok(());
        }
        match &mut self.mbc {
            Mbc::Mbc0(_) | Mbc::Mbc1(_) => {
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
            Mbc::Mbc2(_) | Mbc::Mbc3(_) | Mbc::Mbc5(_) => {
                Err(GbError::NotImplemented("carga de guardado MBC2/MBC3/MBC5"))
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
}
