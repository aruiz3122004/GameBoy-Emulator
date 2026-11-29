//! Entrada del mando (Joypad, registro P1/JOYP en 0xFF00).

/// Los 8 botones físicos de la Game Boy original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoypadButton {
    Right,
    Left,
    Up,
    Down,
    A,
    B,
    Select,
    Start,
}

/// Estado de la matriz de botones y líneas de selección P14/P15 (activo en bajo).
#[derive(Debug, Clone)]
pub struct Joypad {
    /// Bits de selección escritos por el juego (bits 4 y 5 de 0xFF00).
    pub select_bits: u8,
    /// Máscara interna de botones actualmente pulsados (1 = pulsado).
    pub pressed_mask: u8,
    /// Flag interno cuando una línea activa cae de 1 a 0 para pedir interrupción.
    pub interrupt_requested: bool,
}

impl Default for Joypad {
    fn default() -> Self {
        Self::new()
    }
}

impl Joypad {
    /// Crea el joypad sin botones pulsados y líneas deseleccionadas.
    #[must_use]
    pub fn new() -> Self {
        Self {
            select_bits: 0x30,
            pressed_mask: 0x00,
            interrupt_requested: false,
        }
    }

    /// Actualiza el estado de un botón desde el frontend (teclado o táctil).
    pub fn set_button(&mut self, button: JoypadButton, pressed: bool) {
        let _ = (button, pressed);
    }

    /// Lee el estado actual del registro 0xFF00 (activo en 0).
    #[must_use]
    pub fn read(&self) -> u8 {
        0xFF
    }

    /// Escribe los bits de selección (bits 4-5) en el registro 0xFF00.
    pub fn write(&mut self, val: u8) {
        self.select_bits = val & 0x30;
    }
}
