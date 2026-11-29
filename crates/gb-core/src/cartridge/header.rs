//! Metadatos de la cabecera del cartucho (`0x0100..=0x014F`).

use crate::error::{GbError, GbResult};

/// Tamaño mínimo válido de una ROM de Game Boy (32 KiB = 2 bancos de 16 KiB).
pub const MIN_ROM_SIZE: usize = 32 * 1024;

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
    ///
    /// Si el checksum de cabecera (`0x014D`) falla, no devuelve error: deja
    /// `header_checksum_valid = false` para que el frontend avise sin bloquear.
    pub fn parse(rom: &[u8]) -> GbResult<Self> {
        if rom.len() < MIN_ROM_SIZE {
            return Err(GbError::InvalidRomSize {
                actual_bytes: rom.len(),
            });
        }

        let raw_cgb = rom[0x0143];
        let cgb_flag = match raw_cgb {
            0x80 => CgbFlag::DmgAndCgb,
            0xC0 => CgbFlag::CgbOnly,
            _ => CgbFlag::DmgOnly,
        };

        // En cartuchos con bit 7 activo en 0x0143, ese byte es el flag CGB y no parte del título.
        let title_end = if (raw_cgb & 0x80) != 0 {
            0x0142
        } else {
            0x0143
        };
        let title = parse_title(&rom[0x0134..=title_end]);

        let cartridge_type_code = rom[0x0147];
        let (mapper, has_battery, has_timer) = decode_cartridge_type(cartridge_type_code)?;

        let rom_size_code = rom[0x0148];
        let rom_size_bytes = decode_rom_size(rom_size_code).ok_or(GbError::InvalidRomSize {
            actual_bytes: rom.len(),
        })?;

        if rom.len() != rom_size_bytes {
            return Err(GbError::InvalidRomSize {
                actual_bytes: rom.len(),
            });
        }

        let ram_size_bytes = decode_ram_size(rom[0x0149]);

        let header_checksum = rom[0x014D];
        let expected_checksum = Self::compute_checksum(rom);
        let header_checksum_valid = header_checksum == expected_checksum;

        Ok(Self {
            title,
            cgb_flag,
            cartridge_type_code,
            mapper,
            has_battery,
            has_timer,
            rom_size_bytes,
            ram_size_bytes,
            header_checksum,
            header_checksum_valid,
        })
    }

    /// Calcula el checksum oficial de la cabecera sobre el rango `0x0134..=0x014C`.
    #[must_use]
    pub fn compute_checksum(rom: &[u8]) -> u8 {
        let Some(slice) = rom.get(0x0134..=0x014C) else {
            return 0;
        };
        let mut checksum: u8 = 0;
        for &byte in slice {
            checksum = checksum.wrapping_sub(byte).wrapping_sub(1);
        }
        checksum
    }

    /// Devuelve el nombre legible del código de cartucho (`0x0147`) según Pan Docs.
    #[must_use]
    pub const fn cartridge_type_name(&self) -> &'static str {
        match self.cartridge_type_code {
            0x00 => "ROM ONLY",
            0x01 => "MBC1",
            0x02 => "MBC1+RAM",
            0x03 => "MBC1+RAM+BATTERY",
            0x05 => "MBC2",
            0x06 => "MBC2+BATTERY",
            0x08 => "ROM+RAM",
            0x09 => "ROM+RAM+BATTERY",
            0x0F => "MBC3+TIMER+BATTERY",
            0x10 => "MBC3+TIMER+RAM+BATTERY",
            0x11 => "MBC3",
            0x12 => "MBC3+RAM",
            0x13 => "MBC3+RAM+BATTERY",
            0x19 => "MBC5",
            0x1A => "MBC5+RAM",
            0x1B => "MBC5+RAM+BATTERY",
            0x1C => "MBC5+RUMBLE",
            0x1D => "MBC5+RUMBLE+RAM",
            0x1E => "MBC5+RUMBLE+RAM+BATTERY",
            _ => "UNKNOWN",
        }
    }
}

/// Extrae el título ASCII deteniéndose en el primer byte nulo (`0x00`).
fn parse_title(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b == 0x00 {
            break;
        }
        if b.is_ascii_graphic() || b == b' ' {
            out.push(char::from(b));
        }
    }
    out.trim().to_string()
}

/// Decodifica el byte `0x0147` en familia de mapper, presencia de batería y RTC.
fn decode_cartridge_type(code: u8) -> GbResult<(MapperKind, bool, bool)> {
    match code {
        0x00 | 0x08 => Ok((MapperKind::RomOnly, false, false)),
        0x09 => Ok((MapperKind::RomOnly, true, false)),
        0x01 | 0x02 => Ok((MapperKind::Mbc1, false, false)),
        0x03 => Ok((MapperKind::Mbc1, true, false)),
        0x05 => Ok((MapperKind::Mbc2, false, false)),
        0x06 => Ok((MapperKind::Mbc2, true, false)),
        0x0F | 0x10 => Ok((MapperKind::Mbc3, true, true)),
        0x11 | 0x12 => Ok((MapperKind::Mbc3, false, false)),
        0x13 => Ok((MapperKind::Mbc3, true, false)),
        0x19 | 0x1A | 0x1C | 0x1D => Ok((MapperKind::Mbc5, false, false)),
        0x1B | 0x1E => Ok((MapperKind::Mbc5, true, false)),
        _ => Err(GbError::UnsupportedCartridgeType { code }),
    }
}

/// Convierte el código `0x0148` a bytes usando la fórmula `32 KiB << n` (`n` en `0..=8`).
const fn decode_rom_size(code: u8) -> Option<usize> {
    if code <= 0x08 {
        Some(MIN_ROM_SIZE << code)
    } else {
        None
    }
}

/// Convierte el código `0x0149` al tamaño de RAM externa en bytes según Pan Docs.
const fn decode_ram_size(code: u8) -> usize {
    match code {
        0x01 => 2 * 1024,
        0x02 => 8 * 1024,
        0x03 => 32 * 1024,
        0x04 => 128 * 1024,
        0x05 => 64 * 1024,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Construye una ROM sintética mínima con cabecera coherente y checksum calculado.
    fn build_test_rom(
        title: &[u8],
        cgb_byte: Option<u8>,
        cart_type: u8,
        rom_code: u8,
        ram_code: u8,
    ) -> Vec<u8> {
        let size = MIN_ROM_SIZE << rom_code;
        let mut rom = vec![0u8; size];
        let max_len = if cgb_byte.is_some() { 15 } else { 16 };
        let copy_len = title.len().min(max_len);
        rom[0x0134..0x0134 + copy_len].copy_from_slice(&title[..copy_len]);
        if let Some(cgb) = cgb_byte {
            rom[0x0143] = cgb;
        }
        rom[0x0147] = cart_type;
        rom[0x0148] = rom_code;
        rom[0x0149] = ram_code;
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        rom
    }

    #[test]
    fn parses_dmg_header_with_16_char_title_and_valid_checksum() {
        let rom = build_test_rom(b"SUPER MARIO LAND", None, 0x01, 0x01, 0x00);
        let header = CartridgeHeader::parse(&rom).unwrap();

        assert_eq!(header.title, "SUPER MARIO LAND");
        assert_eq!(header.cgb_flag, CgbFlag::DmgOnly);
        assert_eq!(header.mapper, MapperKind::Mbc1);
        assert!(!header.has_battery);
        assert!(!header.has_timer);
        assert_eq!(header.rom_size_bytes, 64 * 1024);
        assert_eq!(header.ram_size_bytes, 0);
        assert!(header.header_checksum_valid);
    }

    #[test]
    fn parses_dmg_cgb_dual_header_and_battery_ram() {
        let rom = build_test_rom(b"ZELDA\0IGNORED", Some(0x80), 0x03, 0x04, 0x03);
        let header = CartridgeHeader::parse(&rom).unwrap();

        assert_eq!(header.title, "ZELDA");
        assert_eq!(header.cgb_flag, CgbFlag::DmgAndCgb);
        assert_eq!(header.mapper, MapperKind::Mbc1);
        assert!(header.has_battery);
        assert_eq!(header.rom_size_bytes, 512 * 1024);
        assert_eq!(header.ram_size_bytes, 32 * 1024);
        assert!(header.header_checksum_valid);
    }

    #[test]
    fn invalid_checksum_marks_flag_false_without_blocking() {
        let mut rom = build_test_rom(b"BAD CHECKSUM", None, 0x00, 0x00, 0x00);
        rom[0x014D] ^= 0xFF;

        let header = CartridgeHeader::parse(&rom).unwrap();
        assert!(!header.header_checksum_valid);
    }

    #[test]
    fn rejects_too_small_or_mismatched_rom_and_unknown_type() {
        let tiny = vec![0u8; 1024];
        assert_eq!(
            CartridgeHeader::parse(&tiny),
            Err(GbError::InvalidRomSize { actual_bytes: 1024 })
        );

        // Cabecera declara 64 KiB (código 1) pero el archivo mide 32 KiB.
        let mut mismatched = vec![0u8; MIN_ROM_SIZE];
        mismatched[0x0147] = 0x01;
        mismatched[0x0148] = 0x01;
        assert_eq!(
            CartridgeHeader::parse(&mismatched),
            Err(GbError::InvalidRomSize {
                actual_bytes: MIN_ROM_SIZE
            })
        );

        // Código 0xFF (HuC1) fuera de los mappers soportados.
        let mut unsupported = vec![0u8; MIN_ROM_SIZE];
        unsupported[0x0147] = 0xFF;
        assert_eq!(
            CartridgeHeader::parse(&unsupported),
            Err(GbError::UnsupportedCartridgeType { code: 0xFF })
        );
    }
}
