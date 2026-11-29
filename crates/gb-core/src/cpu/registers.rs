//! Registros internos de la CPU LR35902 y máscaras del registro de flags `F`.

/// Máscara del flag Zero (bit 7 de F).
pub const FLAG_Z: u8 = 0b1000_0000;
/// Máscara del flag Subtract (bit 6 de F).
pub const FLAG_N: u8 = 0b0100_0000;
/// Máscara del flag Half-Carry (bit 5 de F).
pub const FLAG_H: u8 = 0b0010_0000;
/// Máscara del flag Carry (bit 4 de F).
pub const FLAG_C: u8 = 0b0001_0000;

/// Banco de registros de propósito general, puntero de pila (`SP`) y contador de programa (`PC`).
///
/// El nibble bajo del registro `F` es siempre `0` en hardware real; el setter `set_af` lo enmascara.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registers {
    pub a: u8,
    f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
}

impl Registers {
    /// Estado exacto tras ejecutar la boot ROM original de DMG ("Power-Up Sequence" de Pan Docs).
    #[must_use]
    pub const fn new_dmg_post_boot() -> Self {
        Self {
            a: 0x01,
            f: 0xB0,
            b: 0x00,
            c: 0x13,
            d: 0x00,
            e: 0xD8,
            h: 0x01,
            l: 0x4D,
            sp: 0xFFFE,
            pc: 0x0100,
        }
    }

    /// Estado al encender la consola cuando se mapea una boot ROM real en `0x0000..=0x00FF`.
    #[must_use]
    pub const fn new_boot_rom() -> Self {
        Self {
            a: 0x00,
            f: 0x00,
            b: 0x00,
            c: 0x00,
            d: 0x00,
            e: 0x00,
            h: 0x00,
            l: 0x00,
            sp: 0x0000,
            pc: 0x0000,
        }
    }

    /// Devuelve el registro de flags `F` (sus 4 bits inferiores valen siempre 0).
    #[must_use]
    pub const fn f(&self) -> u8 {
        self.f
    }

    /// Escribe el registro `F` forzando a 0 los 4 bits inferiores.
    pub fn set_f(&mut self, val: u8) {
        self.f = val & 0xF0;
    }

    /// Lee el par de 16 bits `AF`.
    #[must_use]
    pub const fn af(&self) -> u16 {
        ((self.a as u16) << 8) | (self.f as u16)
    }

    /// Escribe el par de 16 bits `AF` aplicando la máscara `0xF0` sobre `F`.
    pub fn set_af(&mut self, val: u16) {
        self.a = (val >> 8) as u8;
        self.f = (val as u8) & 0xF0;
    }
}
