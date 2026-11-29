//! Decodificación y ejecución de los 256 opcodes extendidos con prefijo `0xCB`.

use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::error::{GbError, GbResult};

/// Ejecuta una instrucción `0xCB` (rotaciones, desplazamientos y bits) y devuelve los T-cycles.
pub fn execute_cb(cpu: &mut Cpu, bus: &mut Bus, cb_opcode: u8) -> GbResult<u32> {
    let _ = (cpu, bus, cb_opcode);
    Err(GbError::NotImplemented("cpu::cb::execute_cb"))
}
