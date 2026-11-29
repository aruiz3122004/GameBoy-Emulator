//! Desensamblador legible de instrucciones LR35902 para `--trace` y el depurador.

use crate::bus::Bus;
use crate::error::{GbError, GbResult};

/// Resultado de desensamblar una instrucción en una dirección dada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisassembledInstr {
    /// Dirección de inicio de la instrucción.
    pub addr: u16,
    /// texto ensamblador formateado (ej. `LD A,(HL+)`).
    pub mnemonic: String,
    /// Longitud total en bytes de la instrucción (1, 2 o 3).
    pub byte_len: u8,
}

/// Desensambla la instrucción situada en `pc` leyendo del `Bus` sin efectos secundarios.
pub fn disassemble(bus: &Bus, pc: u16) -> GbResult<DisassembledInstr> {
    let _ = (bus, pc);
    Err(GbError::NotImplemented("cpu::disasm::disassemble"))
}
