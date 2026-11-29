//! Unidad de procesamiento gráfico (PPU) de Game Boy DMG: 160x144 píxeles y 4 tonos.

use crate::interrupts::Interrupts;

/// Ancho visible de la pantalla LCD en píxeles.
pub const SCREEN_WIDTH: usize = 160;
/// Alto visible de la pantalla LCD en píxeles.
pub const SCREEN_HEIGHT: usize = 144;
/// Tamaño de la Video RAM en DMG (8 KiB en 0x8000..=0x9FFF).
pub const VRAM_SIZE: usize = 8 * 1024;
/// Tamaño de la Object Attribute Memory (160 bytes, 40 sprites en 0xFE00..=0xFE9F).
pub const OAM_SIZE: usize = 160;

/// Modos de estado internos de la PPU durante cada línea de escaneo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PpuMode {
    /// Modo 0: Horizontal Blank.
    HBlank = 0,
    /// Modo 1: Vertical Blank (líneas 144..=153).
    VBlank = 1,
    /// Modo 2: Escaneo de OAM (80 T-cycles).
    OamScan = 2,
    /// Modo 3: Transferencia de píxeles al LCD.
    Drawing = 3,
}

/// Estado completo de la PPU (VRAM, OAM, registros LCD y framebuffer de salida).
pub struct Ppu {
    pub vram: [u8; VRAM_SIZE],
    pub oam: [u8; OAM_SIZE],
    pub mode: PpuMode,
    pub line_cycles: u32,
    pub ly: u8,
    frame_buffer: [u8; SCREEN_WIDTH * SCREEN_HEIGHT],
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    /// Crea la PPU en su estado inicial post-boot DMG.
    #[must_use]
    pub fn new() -> Self {
        Self {
            vram: [0; VRAM_SIZE],
            oam: [0; OAM_SIZE],
            mode: PpuMode::OamScan,
            line_cycles: 0,
            ly: 0,
            frame_buffer: [0; SCREEN_WIDTH * SCREEN_HEIGHT],
        }
    }

    /// Avanza la PPU `t_cycles` ciclos y solicita interrupciones VBlank o STAT si procede.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        let _ = (t_cycles, interrupts);
    }

    /// Devuelve una referencia al framebuffer actual (valores de paleta 0..=3 por píxel).
    #[must_use]
    pub fn framebuffer(&self) -> &[u8; SCREEN_WIDTH * SCREEN_HEIGHT] {
        &self.frame_buffer
    }

    /// Lee un registro de vídeo o memoria gestionada por la PPU.
    #[must_use]
    pub fn read_reg(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe en un registro de vídeo gestionado por la PPU.
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }
}
