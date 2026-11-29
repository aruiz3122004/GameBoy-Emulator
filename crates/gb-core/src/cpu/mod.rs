//! Procesador Sharp LR35902 (híbrido entre Intel 8080 y Zilog Z80).

pub mod cb;
pub mod disasm;
pub mod instructions;
pub mod registers;

use crate::bus::Bus;
use crate::error::{GbError, GbResult};
use registers::Registers;

/// Estado completo de la CPU DMG.
#[derive(Debug, Clone)]
pub struct Cpu {
    /// Banco de registros de 8 y 16 bits.
    pub regs: Registers,
    /// Interrupt Master Enable (habilitación global de interrupciones).
    pub ime: bool,
    /// Retraso de una instrucción al ejecutar `EI`.
    pub ei_pending: bool,
    /// Indica si la CPU está detenida esperando interrupción (`HALT`).
    pub halted: bool,
    /// Indica si debe reproducirse el HALT bug en la siguiente lectura de PC.
    pub halt_bug: bool,
}

impl Cpu {
    /// Inicializa la CPU en el estado de arranque (0x0000 con boot ROM o post-boot 0x0100).
    #[must_use]
    pub fn new(has_boot_rom: bool) -> Self {
        let regs = if has_boot_rom {
            Registers::new_boot_rom()
        } else {
            Registers::new_dmg_post_boot()
        };
        Self {
            regs,
            ime: false,
            ei_pending: false,
            halted: false,
            halt_bug: false,
        }
    }

    /// Ejecuta un paso de CPU (interrupción pendiente o siguiente opcode) y devuelve los T-cycles.
    pub fn step(&mut self, bus: &mut Bus) -> GbResult<u32> {
        let _ = bus;
        Err(GbError::NotImplemented("Cpu::step"))
    }
}
