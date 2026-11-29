//! Mapper MBC0 (ROM directa de 32 KiB sin conmutación de bancos).

/// Estado del cartucho sin mapper (solo lectura directa en `0x0000..=0x7FFF`
/// y RAM opcional fija en `0xA000..=0xBFFF`).
#[derive(Debug, Clone, Default)]
pub struct Mbc0;

impl Mbc0 {
    /// Crea una instancia del mapper directo sin bancos.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Lee un byte desde la ROM (`0x0000..=0x7FFF`) o RAM opcional (`0xA000..=0xBFFF`).
    #[must_use]
    pub fn read(&self, addr: u16, rom: &[u8], ram: &[u8]) -> u8 {
        match addr {
            0x0000..=0x7FFF => rom.get(usize::from(addr)).copied().unwrap_or(0xFF),
            0xA000..=0xBFFF => {
                let offset = usize::from(addr - 0xA000);
                ram.get(offset).copied().unwrap_or(0xFF)
            }
            _ => 0xFF,
        }
    }

    /// Gestiona escrituras: la ROM es de solo lectura; devuelve `true` si modificó la RAM.
    pub fn write(&mut self, addr: u16, val: u8, ram: &mut [u8]) -> bool {
        if let 0xA000..=0xBFFF = addr {
            let offset = usize::from(addr - 0xA000);
            if let Some(slot) = ram.get_mut(offset) {
                *slot = val;
                return true;
            }
        }
        false
    }
}
