//! Puerto serie (Link Cable básico, registros SB 0xFF01 y SC 0xFF02).
//! Usado especialmente para capturar la salida de texto de los tests de Blargg.

use crate::interrupts::Interrupts;

/// Estado del puerto de transferencia serie.
#[derive(Debug, Clone, Default)]
pub struct Serial {
    /// Registro de datos SB (0xFF01).
    pub sb: u8,
    /// Registro de control SC (0xFF02).
    pub sc: u8,
    /// Bytes transmitidos pendientes de ser leídos por el frontend (`--serial`).
    pub output_buffer: Vec<u8>,
}

impl Serial {
    /// Crea una instancia limpia del puerto serie.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Avanza la transferencia serie `t_cycles` ciclos y solicita `Interrupt::Serial` al terminar.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        let _ = (t_cycles, interrupts);
    }

    /// Lee SB (0xFF01) o SC (0xFF02).
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe en SB (0xFF01) o SC (0xFF02).
    pub fn write(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }

    /// Extrae y vacía los bytes enviados por el puerto serie.
    pub fn take_output(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.output_buffer)
    }
}
