//! Bus central de memoria e interconexión de periféricos (0x0000..=0xFFFF).

use crate::apu::Apu;
use crate::cartridge::Cartridge;
use crate::interrupts::Interrupts;
use crate::joypad::Joypad;
use crate::ppu::Ppu;
use crate::serial::Serial;
use crate::timer::Timer;

/// Tamaño de la Work RAM interna de DMG (8 KiB en 0xC000..=0xDFFF).
pub const WRAM_SIZE: usize = 8 * 1024;

/// Tamaño de la High RAM rápida (127 bytes en 0xFF80..=0xFFFE).
pub const HRAM_SIZE: usize = 127;

/// Bus de direcciones de 16 bits.
///
/// Decisión de propiedad: `Bus` posee todos los periféricos mapeados en memoria.
/// Así cualquier lectura o escritura de la CPU se resuelve en un único `match` sin referencias circulares.
pub struct Bus {
    pub cartridge: Cartridge,
    pub ppu: Ppu,
    pub apu: Apu,
    pub timer: Timer,
    pub joypad: Joypad,
    pub serial: Serial,
    pub interrupts: Interrupts,
    pub wram: [u8; WRAM_SIZE],
    pub hram: [u8; HRAM_SIZE],
    pub boot_rom: Option<[u8; 256]>,
    pub boot_rom_enabled: bool,
}

impl Bus {
    /// Construye el bus con el cartucho cargado y la boot ROM opcional.
    #[must_use]
    pub fn new(cartridge: Cartridge, boot_rom: Option<[u8; 256]>) -> Self {
        let boot_rom_enabled = boot_rom.is_some();
        Self {
            cartridge,
            ppu: Ppu::new(),
            apu: Apu::new(),
            timer: Timer::new(),
            joypad: Joypad::new(),
            serial: Serial::new(),
            interrupts: Interrupts::new(),
            wram: [0; WRAM_SIZE],
            hram: [0; HRAM_SIZE],
            boot_rom,
            boot_rom_enabled,
        }
    }

    /// Lee un byte del mapa de memoria de 16 bits.
    #[must_use]
    pub fn read8(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe un byte en el mapa de memoria de 16 bits.
    pub fn write8(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }

    /// Avanza todos los periféricos del bus `t_cycles` ciclos de reloj.
    pub fn tick(&mut self, t_cycles: u32) {
        self.timer.tick(t_cycles, &mut self.interrupts);
        self.ppu.tick(t_cycles, &mut self.interrupts);
        self.apu.tick(t_cycles);
        self.serial.tick(t_cycles, &mut self.interrupts);
    }
}
