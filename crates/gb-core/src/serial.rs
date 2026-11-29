//! Puerto serie (Link Cable básico, registros SB 0xFF01 y SC 0xFF02).
//! Usado especialmente para capturar la salida de texto de los tests de Blargg.
//!
//! Implementación mínima: no hay otra consola conectada. Al iniciar una
//! transferencia con reloj interno (SC = 0x81) el byte de SB se copia al
//! buffer de salida; tras 8 bits a 8192 Hz (4096 T-cycles) SB pasa a 0xFF
//! (lo que se "recibe" sin cable), se limpia el bit 7 de SC y se solicita la
//! interrupción Serial.

use crate::interrupts::{Interrupt, Interrupts};

/// T-cycles de una transferencia completa: 8 bits * 512 T-cycles por bit.
const TRANSFER_CYCLES: u32 = 8 * 512;

/// Capacidad reservada del buffer de salida para no reasignar en el bucle.
const OUTPUT_CAPACITY: usize = 4096;

/// Estado del puerto de transferencia serie.
#[derive(Debug, Clone)]
pub struct Serial {
    /// Registro de datos SB (0xFF01).
    pub sb: u8,
    /// Registro de control SC (0xFF02).
    pub sc: u8,
    /// Bytes transmitidos pendientes de ser leídos por el frontend (`--serial`).
    pub output_buffer: Vec<u8>,
    /// T-cycles que faltan para terminar la transferencia en curso (0 = inactiva).
    remaining_cycles: u32,
}

impl Default for Serial {
    fn default() -> Self {
        Self::new()
    }
}

impl Serial {
    /// Crea una instancia limpia del puerto serie.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sb: 0,
            sc: 0,
            output_buffer: Vec::with_capacity(OUTPUT_CAPACITY),
            remaining_cycles: 0,
        }
    }

    /// Avanza la transferencia serie `t_cycles` ciclos y solicita `Interrupt::Serial` al terminar.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        if self.remaining_cycles == 0 {
            return;
        }
        if t_cycles >= self.remaining_cycles {
            self.remaining_cycles = 0;
            self.sb = 0xFF;
            self.sc &= 0x7F;
            interrupts.request(Interrupt::Serial);
        } else {
            self.remaining_cycles -= t_cycles;
        }
    }

    /// Lee SB (0xFF01) o SC (0xFF02). En SC solo existen los bits 7 y 0.
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        if addr == 0xFF01 {
            self.sb
        } else {
            self.sc | 0x7E
        }
    }

    /// Escribe en SB (0xFF01) o SC (0xFF02).
    pub fn write(&mut self, addr: u16, val: u8) {
        if addr == 0xFF01 {
            self.sb = val;
            return;
        }
        self.sc = val & 0x81;
        // Bit 7 = iniciar transferencia; bit 0 = reloj interno.
        if val & 0x81 == 0x81 {
            self.output_buffer.push(self.sb);
            self.remaining_cycles = TRANSFER_CYCLES;
        }
    }

    /// Extrae y vacía los bytes enviados por el puerto serie.
    pub fn take_output(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.output_buffer)
    }
}
