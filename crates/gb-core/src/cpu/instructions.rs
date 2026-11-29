//! Decodificación y ejecución de los 256 opcodes base (sin prefijo `0xCB`).

use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::error::{GbError, GbResult};

/// Ejecuta un opcode base usando decodificación por campos de bits `x/y/z` y devuelve los T-cycles.
pub fn execute_base(cpu: &mut Cpu, bus: &mut Bus, opcode: u8) -> GbResult<u32> {
    let _ = (cpu, bus, opcode);
    Err(GbError::NotImplemented("cpu::instructions::execute_base"))
}
