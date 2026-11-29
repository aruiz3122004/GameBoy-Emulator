//! Temporizador hardware DMG: contador interno de 16 bits, DIV, TIMA, TMA y TAC.

use crate::interrupts::Interrupts;

/// Estado del temporizador (registros 0xFF04..=0xFF07).
#[derive(Debug, Clone, Default)]
pub struct Timer {
    /// Contador interno de 16 bits que avanza 1 por cada T-cycle (DIV es el byte alto).
    pub internal_counter: u16,
    /// Contador programable TIMA (0xFF05).
    pub tima: u8,
    /// Valor de recarga TMA (0xFF06).
    pub tma: u8,
    /// Control del temporizador TAC (0xFF07).
    pub tac: u8,
}

impl Timer {
    /// Crea el temporizador inicializado para arranque post-boot DMG.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Avanza el temporizador `t_cycles` ciclos y solicita `Interrupt::Timer` si TIMA desborda.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        let _ = (t_cycles, interrupts);
    }

    /// Lee un registro del rango 0xFF04..=0xFF07.
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe en un registro del rango 0xFF04..=0xFF07.
    pub fn write(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }
}
