//! Decodificación y ejecución de los 256 opcodes base (sin prefijo `0xCB`).
//!
//! Se usa la decodificación por campos de bits clásica del Z80:
//!
//! ```text
//!   bits:  7 6 | 5 4 3 | 2 1 0
//!          x   |   y   |   z        con  p = y >> 1  y  q = y & 1
//! ```
//!
//! Los ciclos salen de `BASE_CYCLES` (caso "rama no tomada"); los saltos
//! condicionales tomados suman un extra fijo documentado en cada instrucción.

use super::alu;
use super::cb::execute_cb;
use super::registers::{FLAG_C, FLAG_Z};
use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::error::{GbError, GbResult};

/// T-cycles de cada opcode base. Para condicionales es el coste de la rama NO tomada.
/// Los 11 opcodes ilegales (y `0xCB`, que se cuenta en `cb.rs`) valen 0.
#[rustfmt::skip]
pub const BASE_CYCLES: [u8; 256] = [
//  x0  x1  x2  x3  x4  x5  x6  x7  x8  x9  xA  xB  xC  xD  xE  xF
     4, 12,  8,  8,  4,  4,  8,  4, 20,  8,  8,  8,  4,  4,  8,  4, // 0x
     4, 12,  8,  8,  4,  4,  8,  4, 12,  8,  8,  8,  4,  4,  8,  4, // 1x
     8, 12,  8,  8,  4,  4,  8,  4,  8,  8,  8,  8,  4,  4,  8,  4, // 2x
     8, 12,  8,  8, 12, 12, 12,  4,  8,  8,  8,  8,  4,  4,  8,  4, // 3x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // 4x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // 5x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // 6x
     8,  8,  8,  8,  8,  8,  4,  8,  4,  4,  4,  4,  4,  4,  8,  4, // 7x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // 8x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // 9x
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // Ax
     4,  4,  4,  4,  4,  4,  8,  4,  4,  4,  4,  4,  4,  4,  8,  4, // Bx
     8, 12, 12, 16, 12, 16,  8, 16,  8, 16, 12,  0, 12, 24,  8, 16, // Cx
     8, 12, 12,  0, 12, 16,  8, 16,  8, 16, 12,  0, 12,  0,  8, 16, // Dx
    12, 12,  8,  0,  0, 16,  8, 16, 16,  4, 16,  0,  0,  0,  8, 16, // Ex
    12, 12,  8,  4,  0, 16,  8, 16, 12,  8, 16,  4,  0,  0,  8, 16, // Fx
];

/// Extra de `JR cc,e8` cuando se toma el salto (8 -> 12).
const JR_TAKEN_EXTRA: u32 = 4;
/// Extra de `JP cc,a16` cuando se toma el salto (12 -> 16).
const JP_TAKEN_EXTRA: u32 = 4;
/// Extra de `CALL cc,a16` cuando se toma la llamada (12 -> 24).
const CALL_TAKEN_EXTRA: u32 = 12;
/// Extra de `RET cc` cuando se toma el retorno (8 -> 20).
const RET_TAKEN_EXTRA: u32 = 12;

/// Campos de bits de un opcode: `x` (7-6), `y` (5-3), `z` (2-0), `p = y >> 1`, `q = y & 1`.
#[derive(Debug, Clone, Copy)]
struct Fields {
    x: u8,
    y: u8,
    z: u8,
    p: u8,
    q: u8,
}

impl Fields {
    const fn decode(opcode: u8) -> Self {
        let y = (opcode >> 3) & 0x07;
        Self {
            x: opcode >> 6,
            y,
            z: opcode & 0x07,
            p: y >> 1,
            q: y & 0x01,
        }
    }
}

/// Ejecuta un opcode base usando decodificación por campos de bits `x/y/z` y devuelve los T-cycles.
///
/// `opcode_pc` es la dirección donde estaba el opcode (se usa en el error de opcode ilegal).
pub fn execute_base(cpu: &mut Cpu, bus: &mut Bus, opcode: u8, opcode_pc: u16) -> GbResult<u32> {
    let f = Fields::decode(opcode);
    let base = u32::from(BASE_CYCLES[usize::from(opcode)]);

    match f.x {
        0 => Ok(execute_x0(cpu, bus, f, base)),
        1 => {
            if opcode == 0x76 {
                cpu.enter_halt(bus);
            } else {
                // LD r[y], r[z]
                let v = cpu.read_r(bus, f.z);
                cpu.write_r(bus, f.y, v);
            }
            Ok(base)
        }
        2 => {
            // ALU[y] A, r[z]
            let v = cpu.read_r(bus, f.z);
            alu::alu_op(&mut cpu.regs, f.y, v);
            Ok(base)
        }
        _ => execute_x3(cpu, bus, f, base, opcode, opcode_pc),
    }
}

/// Bloque `x = 0`: cargas de 16 bits, INC/DEC, saltos relativos y operaciones sobre A.
fn execute_x0(cpu: &mut Cpu, bus: &mut Bus, f: Fields, base: u32) -> u32 {
    match f.z {
        0 => match f.y {
            // NOP
            0 => base,
            // LD (a16),SP: guarda SP en little-endian.
            1 => {
                let addr = cpu.fetch16(bus);
                let [lo, hi] = cpu.regs.sp.to_le_bytes();
                bus.write8(addr, lo);
                bus.write8(addr.wrapping_add(1), hi);
                base
            }
            // STOP: ver `Cpu::stop`.
            2 => {
                cpu.stop(bus);
                base
            }
            // JR e8 incondicional.
            3 => {
                let offset = cpu.fetch8(bus);
                cpu.jump_relative(offset);
                base
            }
            // JR cc,e8 (y = 4..=7 -> cc = y - 4).
            _ => {
                let offset = cpu.fetch8(bus);
                if cpu.condition(f.y - 4) {
                    cpu.jump_relative(offset);
                    base + JR_TAKEN_EXTRA
                } else {
                    base
                }
            }
        },
        1 => {
            if f.q == 0 {
                // LD rr,d16
                let v = cpu.fetch16(bus);
                cpu.write_rp(f.p, v);
            } else {
                // ADD HL,rr
                let v = cpu.read_rp(f.p);
                alu::add16_hl(&mut cpu.regs, v);
            }
            base
        }
        2 => {
            // Cargas indirectas con A: (BC), (DE), (HL+), (HL-).
            let addr = match f.p {
                0 => cpu.regs.bc(),
                1 => cpu.regs.de(),
                2 => {
                    let hl = cpu.regs.hl();
                    cpu.regs.set_hl(hl.wrapping_add(1));
                    hl
                }
                _ => {
                    let hl = cpu.regs.hl();
                    cpu.regs.set_hl(hl.wrapping_sub(1));
                    hl
                }
            };
            if f.q == 0 {
                bus.write8(addr, cpu.regs.a);
            } else {
                cpu.regs.a = bus.read8(addr);
            }
            base
        }
        3 => {
            // INC rr / DEC rr: no tocan flags.
            let v = cpu.read_rp(f.p);
            let result = if f.q == 0 {
                v.wrapping_add(1)
            } else {
                v.wrapping_sub(1)
            };
            cpu.write_rp(f.p, result);
            base
        }
        4 => {
            // INC r
            let v = cpu.read_r(bus, f.y);
            let result = alu::inc8(&mut cpu.regs, v);
            cpu.write_r(bus, f.y, result);
            base
        }
        5 => {
            // DEC r
            let v = cpu.read_r(bus, f.y);
            let result = alu::dec8(&mut cpu.regs, v);
            cpu.write_r(bus, f.y, result);
            base
        }
        6 => {
            // LD r,d8
            let v = cpu.fetch8(bus);
            cpu.write_r(bus, f.y, v);
            base
        }
        _ => {
            // Operaciones sobre A y flags.
            match f.y {
                0 => alu::rlca(&mut cpu.regs),
                1 => alu::rrca(&mut cpu.regs),
                2 => alu::rla(&mut cpu.regs),
                3 => alu::rra(&mut cpu.regs),
                4 => alu::daa(&mut cpu.regs),
                5 => alu::cpl(&mut cpu.regs),
                6 => alu::scf(&mut cpu.regs),
                _ => alu::ccf(&mut cpu.regs),
            }
            base
        }
    }
}

/// Bloque `x = 3`: retornos, pila, saltos absolutos, llamadas, LDH y ALU inmediata.
fn execute_x3(
    cpu: &mut Cpu,
    bus: &mut Bus,
    f: Fields,
    base: u32,
    opcode: u8,
    opcode_pc: u16,
) -> GbResult<u32> {
    let illegal = GbError::IllegalOpcode {
        opcode,
        pc: opcode_pc,
    };
    match f.z {
        0 => match f.y {
            // RET cc
            0..=3 => {
                if cpu.condition(f.y) {
                    cpu.regs.pc = cpu.pop16(bus);
                    Ok(base + RET_TAKEN_EXTRA)
                } else {
                    Ok(base)
                }
            }
            // LDH (a8),A  ->  (0xFF00 + a8)
            4 => {
                let offset = cpu.fetch8(bus);
                bus.write8(0xFF00 | u16::from(offset), cpu.regs.a);
                Ok(base)
            }
            // ADD SP,e8
            5 => {
                let offset = cpu.fetch8(bus);
                cpu.regs.sp = alu::sp_plus_e8(&mut cpu.regs, offset);
                Ok(base)
            }
            // LDH A,(a8)
            6 => {
                let offset = cpu.fetch8(bus);
                cpu.regs.a = bus.read8(0xFF00 | u16::from(offset));
                Ok(base)
            }
            // LD HL,SP+e8
            _ => {
                let offset = cpu.fetch8(bus);
                let v = alu::sp_plus_e8(&mut cpu.regs, offset);
                cpu.regs.set_hl(v);
                Ok(base)
            }
        },
        1 => {
            if f.q == 0 {
                // POP rr (con AF el setter enmascara el nibble bajo de F).
                let v = cpu.pop16(bus);
                cpu.write_rp2(f.p, v);
            } else {
                match f.p {
                    // RET
                    0 => cpu.regs.pc = cpu.pop16(bus),
                    // RETI: activa IME de inmediato (sin retraso, a diferencia de EI).
                    1 => {
                        cpu.regs.pc = cpu.pop16(bus);
                        cpu.ime = true;
                        cpu.ei_pending = false;
                    }
                    // JP HL
                    2 => cpu.regs.pc = cpu.regs.hl(),
                    // LD SP,HL
                    _ => cpu.regs.sp = cpu.regs.hl(),
                }
            }
            Ok(base)
        }
        2 => match f.y {
            // JP cc,a16
            0..=3 => {
                let addr = cpu.fetch16(bus);
                if cpu.condition(f.y) {
                    cpu.regs.pc = addr;
                    Ok(base + JP_TAKEN_EXTRA)
                } else {
                    Ok(base)
                }
            }
            // LD (C),A  ->  (0xFF00 + C)
            4 => {
                bus.write8(0xFF00 | u16::from(cpu.regs.c), cpu.regs.a);
                Ok(base)
            }
            // LD (a16),A
            5 => {
                let addr = cpu.fetch16(bus);
                bus.write8(addr, cpu.regs.a);
                Ok(base)
            }
            // LD A,(C)
            6 => {
                cpu.regs.a = bus.read8(0xFF00 | u16::from(cpu.regs.c));
                Ok(base)
            }
            // LD A,(a16)
            _ => {
                let addr = cpu.fetch16(bus);
                cpu.regs.a = bus.read8(addr);
                Ok(base)
            }
        },
        3 => match f.y {
            // JP a16
            0 => {
                cpu.regs.pc = cpu.fetch16(bus);
                Ok(base)
            }
            // Prefijo CB: su módulo devuelve los ciclos totales (prefijo incluido).
            1 => {
                let cb_opcode = cpu.fetch8(bus);
                execute_cb(cpu, bus, cb_opcode)
            }
            // DI: efecto inmediato y cancela un EI pendiente.
            6 => {
                cpu.ime = false;
                cpu.ei_pending = false;
                Ok(base)
            }
            // EI: IME se activa tras la SIGUIENTE instrucción (lo resuelve `Cpu::step`).
            7 => {
                cpu.ei_pending = true;
                Ok(base)
            }
            // 0xD3, 0xDB, 0xE3, 0xEB: ilegales.
            _ => Err(illegal),
        },
        4 => {
            // CALL cc,a16 (solo y = 0..=3; E4, EC, F4 y FC son ilegales).
            if f.y > 3 {
                return Err(illegal);
            }
            let addr = cpu.fetch16(bus);
            if cpu.condition(f.y) {
                cpu.call(bus, addr);
                Ok(base + CALL_TAKEN_EXTRA)
            } else {
                Ok(base)
            }
        }
        5 => {
            if f.q == 0 {
                // PUSH rr
                let v = cpu.read_rp2(f.p);
                cpu.push16(bus, v);
                Ok(base)
            } else if f.p == 0 {
                // CALL a16
                let addr = cpu.fetch16(bus);
                cpu.call(bus, addr);
                Ok(base)
            } else {
                // 0xDD, 0xED, 0xFD: ilegales.
                Err(illegal)
            }
        }
        6 => {
            // ALU[y] A,d8
            let v = cpu.fetch8(bus);
            alu::alu_op(&mut cpu.regs, f.y, v);
            Ok(base)
        }
        _ => {
            // RST n: llamada a la dirección y * 8.
            cpu.call(bus, u16::from(f.y) * 8);
            Ok(base)
        }
    }
}

impl Cpu {
    /// Evalúa la condición `cc` (0=NZ, 1=Z, 2=NC, 3=C).
    #[must_use]
    pub fn condition(&self, cc: u8) -> bool {
        match cc & 0x03 {
            0 => !self.regs.flag(FLAG_Z),
            1 => self.regs.flag(FLAG_Z),
            2 => !self.regs.flag(FLAG_C),
            _ => self.regs.flag(FLAG_C),
        }
    }

    /// Suma a PC un desplazamiento con signo de 8 bits (`JR`).
    fn jump_relative(&mut self, offset: u8) {
        self.regs.pc = self.regs.pc.wrapping_add(offset as i8 as i16 as u16);
    }

    /// Apila PC y salta a `addr` (`CALL` y `RST`).
    fn call(&mut self, bus: &mut Bus, addr: u16) {
        let pc = self.regs.pc;
        self.push16(bus, pc);
        self.regs.pc = addr;
    }
}
