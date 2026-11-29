//! Entrada del mando (Joypad, registro P1/JOYP en 0xFF00).
//!
//! El registro tiene dos líneas de selección activas en bajo (bits 4 y 5) y
//! devuelve en los bits 0-3 el estado de la línea seleccionada, también activo
//! en bajo. La interrupción de Joypad se pide en el flanco de bajada de
//! cualquier línea seleccionada (pulsar un botón o seleccionar una línea que ya
//! tenía un botón pulsado).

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

impl JoypadButton {
    /// Posición del botón dentro de `pressed_mask` (0-3 direcciones, 4-7 acción).
    #[must_use]
    pub const fn index(self) -> u8 {
        self as u8
    }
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
    /// Nibble bajo de las líneas seleccionadas en la última actualización.
    last_lines: u8,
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
            last_lines: 0x0F,
        }
    }

    /// Actualiza el estado de un botón desde el frontend (teclado o táctil).
    pub fn set_button(&mut self, button: JoypadButton, pressed: bool) {
        let bit = 1 << button.index();
        if pressed {
            self.pressed_mask |= bit;
        } else {
            self.pressed_mask &= !bit;
        }
        self.update_interrupt();
    }

    /// Lee el estado actual del registro 0xFF00 (activo en 0).
    #[must_use]
    pub fn read(&self) -> u8 {
        // Bits 6-7 siempre leen 1; los bits no seleccionados también.
        0xC0 | (self.select_bits & 0x30) | self.selected_lines()
    }

    /// Escribe los bits de selección (bits 4-5) en el registro 0xFF00.
    pub fn write(&mut self, val: u8) {
        self.select_bits = val & 0x30;
        self.update_interrupt();
    }

    /// Consume el flag de interrupción pendiente (lo usa el `Bus` al avanzar).
    pub fn take_interrupt(&mut self) -> bool {
        let requested = self.interrupt_requested;
        self.interrupt_requested = false;
        requested
    }

    /// Estado de los 4 bits bajos según las líneas seleccionadas (0 = pulsado).
    fn selected_lines(&self) -> u8 {
        let mut lines = 0x0F;
        if self.select_bits & 0x10 == 0 {
            // P14 = 0: seleccionadas las direcciones (bits 0-3 de pressed_mask).
            lines &= !(self.pressed_mask & 0x0F);
        }
        if self.select_bits & 0x20 == 0 {
            // P15 = 0: seleccionados A/B/Select/Start (bits 4-7 de pressed_mask).
            lines &= !((self.pressed_mask >> 4) & 0x0F);
        }
        lines
    }

    /// Detecta el flanco de bajada de las líneas seleccionadas.
    fn update_interrupt(&mut self) {
        let lines = self.selected_lines();
        if (self.last_lines & !lines) != 0 {
            self.interrupt_requested = true;
        }
        self.last_lines = lines;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unselected_lines_read_high() {
        let joypad = Joypad::new();
        assert_eq!(joypad.read(), 0xFF);
    }

    #[test]
    fn directions_and_actions_are_mapped_to_their_lines() {
        let mut joypad = Joypad::new();

        // Selecciona direcciones (P14=0) y pulsa Right (bit 0) y Up (bit 2).
        joypad.write(0x20);
        joypad.set_button(JoypadButton::Right, true);
        joypad.set_button(JoypadButton::Up, true);
        assert_eq!(joypad.read(), 0xEA);

        // Selecciona acciones (P15=0): A (bit 4) y Start (bit 7).
        joypad.write(0x10);
        joypad.set_button(JoypadButton::A, true);
        joypad.set_button(JoypadButton::Start, true);
        assert_eq!(joypad.read(), 0xD6);

        // Con ambas líneas seleccionadas se combinan los dos nibbles.
        joypad.write(0x00);
        assert_eq!(joypad.read(), 0xC2);

        // Bits 6-7 siempre a 1 aunque se escriba 0 en la selección.
        assert_eq!(joypad.read() & 0xC0, 0xC0);
    }

    #[test]
    fn pressing_a_selected_button_requests_one_interrupt() {
        let mut joypad = Joypad::new();
        joypad.write(0x20);

        joypad.set_button(JoypadButton::Left, true);
        assert!(joypad.take_interrupt());
        assert!(!joypad.take_interrupt());

        // Soltar no genera interrupción.
        joypad.set_button(JoypadButton::Left, false);
        assert!(!joypad.take_interrupt());
    }

    #[test]
    fn pressing_without_selection_does_not_interrupt_until_line_is_selected() {
        let mut joypad = Joypad::new();
        joypad.set_button(JoypadButton::A, true);
        assert!(!joypad.take_interrupt());

        // Al seleccionar la línea de acciones, la señal baja y se pide la interrupción.
        joypad.write(0x10);
        assert!(joypad.take_interrupt());
    }

    #[test]
    fn releasing_a_button_does_not_trigger_a_falling_edge() {
        let mut joypad = Joypad::new();
        joypad.write(0x20);
        joypad.set_button(JoypadButton::Down, true);
        assert!(joypad.take_interrupt());

        joypad.set_button(JoypadButton::Down, false);
        assert!(!joypad.take_interrupt());
        assert_eq!(joypad.read(), 0xEF);
    }
}
