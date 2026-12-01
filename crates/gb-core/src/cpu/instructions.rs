//! Decodificación y ejecución de los 256 opcodes base (sin prefijo `0xCB`).
//!
//! Se usa la decodificación por campos de bits clásica del Z80:
//!
//! ```text
//!   bits:  7 6 | 5 4 3 | 2 1 0
//!          x   |   y   |   z        con  p = y >> 1  y  q = y & 1
//! ```
//!
//! Cada acceso a memoria (`bus_read` / `bus_write`) y cada ciclo interno
//! (`tick_m_cycle`) avanza el bus 1 M-cycle (4 T-cycles).

use super::alu;
use super::cb::execute_cb;
use super::registers::{FLAG_C, FLAG_Z};
use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::error::{GbError, GbResult};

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

/// Ejecuta un opcode base usando decodificación por campos de bits `x/y/z`.
///
/// `opcode_pc` es la dirección donde estaba el opcode (se usa en el error de opcode ilegal).
pub fn execute_base(cpu: &mut Cpu, bus: &mut Bus, opcode: u8, opcode_pc: u16) -> GbResult<()> {
    let f = Fields::decode(opcode);

    match f.x {
        0 => {
            execute_x0(cpu, bus, f);
            Ok(())
        }
        1 => {
            if opcode == 0x76 {
                cpu.enter_halt(bus);
            } else {
                // LD r[y], r[z]
                let v = cpu.read_r(bus, f.z);
                cpu.write_r(bus, f.y, v);
            }
            Ok(())
        }
        2 => {
            // ALU[y] A, r[z]
            let v = cpu.read_r(bus, f.z);
            alu::alu_op(&mut cpu.regs, f.y, v);
            Ok(())
        }
        _ => execute_x3(cpu, bus, f, opcode, opcode_pc),
    }
}

/// Bloque `x = 0`: cargas de 16 bits, INC/DEC, saltos relativos y operaciones sobre A.
fn execute_x0(cpu: &mut Cpu, bus: &mut Bus, f: Fields) {
    match f.z {
        0 => match f.y {
            // NOP
            0 => {}
            // LD (a16),SP: guarda SP en little-endian (5 M-cycles).
            1 => {
                let addr = cpu.fetch16(bus);
                let [lo, hi] = cpu.regs.sp.to_le_bytes();
                cpu.bus_write(bus, addr, lo);
                cpu.bus_write(bus, addr.wrapping_add(1), hi);
            }
            // STOP: ver `Cpu::stop`.
            2 => cpu.stop(bus),
            // JR e8 incondicional (3 M-cycles: fetch, e8, interno).
            3 => {
                let offset = cpu.fetch8(bus);
                cpu.jump_relative(offset);
                cpu.tick_m_cycle(bus);
            }
            // JR cc,e8 (2 M-cycles no tomado, 3 M-cycles tomado).
            _ => {
                let offset = cpu.fetch8(bus);
                if cpu.condition(f.y - 4) {
                    cpu.jump_relative(offset);
                    cpu.tick_m_cycle(bus);
                }
            }
        },
        1 => {
            if f.q == 0 {
                // LD rr,d16 (3 M-cycles).
                let v = cpu.fetch16(bus);
                cpu.write_rp(f.p, v);
            } else {
                // ADD HL,rr (2 M-cycles: fetch + ciclo interno ALU 16 bits).
                let v = cpu.read_rp(f.p);
                alu::add16_hl(&mut cpu.regs, v);
                cpu.tick_m_cycle(bus);
            }
        }
        2 => {
            // Cargas indirectas con A: (BC), (DE), (HL+), (HL-) (2 M-cycles).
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
                cpu.bus_write(bus, addr, cpu.regs.a);
            } else {
                cpu.regs.a = cpu.bus_read(bus, addr);
            }
        }
        3 => {
            // INC rr / DEC rr: no tocan flags (2 M-cycles: fetch + interno).
            let v = cpu.read_rp(f.p);
            let result = if f.q == 0 {
                v.wrapping_add(1)
            } else {
                v.wrapping_sub(1)
            };
            cpu.write_rp(f.p, result);
            cpu.tick_m_cycle(bus);
        }
        4 => {
            // INC r (1 M-cycle reg, 3 M-cycles `(HL)`).
            let v = cpu.read_r(bus, f.y);
            let result = alu::inc8(&mut cpu.regs, v);
            cpu.write_r(bus, f.y, result);
        }
        5 => {
            // DEC r (1 M-cycle reg, 3 M-cycles `(HL)`).
            let v = cpu.read_r(bus, f.y);
            let result = alu::dec8(&mut cpu.regs, v);
            cpu.write_r(bus, f.y, result);
        }
        6 => {
            // LD r,d8 (2 M-cycles reg, 3 M-cycles `(HL)`).
            let v = cpu.fetch8(bus);
            cpu.write_r(bus, f.y, v);
        }
        _ => {
            // Operaciones sobre A y flags (1 M-cycle).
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
        }
    }
}

/// Bloque `x = 3`: retornos, pila, saltos absolutos, llamadas, LDH y ALU inmediata.
fn execute_x3(cpu: &mut Cpu, bus: &mut Bus, f: Fields, opcode: u8, opcode_pc: u16) -> GbResult<()> {
    let illegal = GbError::IllegalOpcode {
        opcode,
        pc: opcode_pc,
    };
    match f.z {
        0 => match f.y {
            // RET cc: M2 interno para evaluar condición; si se toma, pop16 + M5 interno.
            0..=3 => {
                cpu.tick_m_cycle(bus);
                if cpu.condition(f.y) {
                    cpu.regs.pc = cpu.pop16(bus);
                    cpu.tick_m_cycle(bus);
                }
                Ok(())
            }
            // LDH (a8),A  ->  (0xFF00 + a8) (3 M-cycles).
            4 => {
                let offset = cpu.fetch8(bus);
                cpu.bus_write(bus, 0xFF00 | u16::from(offset), cpu.regs.a);
                Ok(())
            }
            // ADD SP,e8 (4 M-cycles: fetch, e8, 2 internos).
            5 => {
                let offset = cpu.fetch8(bus);
                cpu.regs.sp = alu::sp_plus_e8(&mut cpu.regs, offset);
                cpu.tick_m_cycle(bus);
                cpu.tick_m_cycle(bus);
                Ok(())
            }
            // LDH A,(a8) (3 M-cycles).
            6 => {
                let offset = cpu.fetch8(bus);
                cpu.regs.a = cpu.bus_read(bus, 0xFF00 | u16::from(offset));
                Ok(())
            }
            // LD HL,SP+e8 (3 M-cycles: fetch, e8, interno).
            _ => {
                let offset = cpu.fetch8(bus);
                let v = alu::sp_plus_e8(&mut cpu.regs, offset);
                cpu.regs.set_hl(v);
                cpu.tick_m_cycle(bus);
                Ok(())
            }
        },
        1 => {
            if f.q == 0 {
                // POP rr (3 M-cycles).
                let v = cpu.pop16(bus);
                cpu.write_rp2(f.p, v);
            } else {
                match f.p {
                    // RET (4 M-cycles: fetch, pop16, interno).
                    0 => {
                        cpu.regs.pc = cpu.pop16(bus);
                        cpu.tick_m_cycle(bus);
                    }
                    // RETI: activa IME de inmediato (4 M-cycles).
                    1 => {
                        cpu.regs.pc = cpu.pop16(bus);
                        cpu.tick_m_cycle(bus);
                        cpu.ime = true;
                        cpu.ei_pending = false;
                    }
                    // JP HL (1 M-cycle).
                    2 => cpu.regs.pc = cpu.regs.hl(),
                    // LD SP,HL (2 M-cycles: fetch + interno).
                    _ => {
                        cpu.regs.sp = cpu.regs.hl();
                        cpu.tick_m_cycle(bus);
                    }
                }
            }
            Ok(())
        }
        2 => match f.y {
            // JP cc,a16 (3 M-cycles no tomado, 4 M-cycles tomado).
            0..=3 => {
                let addr = cpu.fetch16(bus);
                if cpu.condition(f.y) {
                    cpu.regs.pc = addr;
                    cpu.tick_m_cycle(bus);
                }
                Ok(())
            }
            // LD (C),A  ->  (0xFF00 + C) (2 M-cycles).
            4 => {
                cpu.bus_write(bus, 0xFF00 | u16::from(cpu.regs.c), cpu.regs.a);
                Ok(())
            }
            // LD (a16),A (4 M-cycles).
            5 => {
                let addr = cpu.fetch16(bus);
                cpu.bus_write(bus, addr, cpu.regs.a);
                Ok(())
            }
            // LD A,(C) (2 M-cycles).
            6 => {
                cpu.regs.a = cpu.bus_read(bus, 0xFF00 | u16::from(cpu.regs.c));
                Ok(())
            }
            // LD A,(a16) (4 M-cycles).
            _ => {
                let addr = cpu.fetch16(bus);
                cpu.regs.a = cpu.bus_read(bus, addr);
                Ok(())
            }
        },
        3 => match f.y {
            // JP a16 (4 M-cycles: fetch, a16, interno).
            0 => {
                cpu.regs.pc = cpu.fetch16(bus);
                cpu.tick_m_cycle(bus);
                Ok(())
            }
            // Prefijo CB.
            1 => {
                let cb_opcode = cpu.fetch8(bus);
                execute_cb(cpu, bus, cb_opcode);
                Ok(())
            }
            // DI: efecto inmediato y cancela un EI pendiente (1 M-cycle).
            6 => {
                cpu.ime = false;
                cpu.ei_pending = false;
                Ok(())
            }
            // EI: IME se activa tras la SIGUIENTE instrucción (1 M-cycle).
            7 => {
                cpu.ei_pending = true;
                Ok(())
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
            }
            Ok(())
        }
        5 => {
            if f.q == 0 {
                // PUSH rr (4 M-cycles: fetch, ciclo interno ANTES de apilar, 2 escrituras).
                let v = cpu.read_rp2(f.p);
                cpu.tick_m_cycle(bus);
                cpu.push16(bus, v);
                Ok(())
            } else if f.p == 0 {
                // CALL a16 (6 M-cycles).
                let addr = cpu.fetch16(bus);
                cpu.call(bus, addr);
                Ok(())
            } else {
                // 0xDD, 0xED, 0xFD: ilegales.
                Err(illegal)
            }
        }
        6 => {
            // ALU[y] A,d8 (2 M-cycles).
            let v = cpu.fetch8(bus);
            alu::alu_op(&mut cpu.regs, f.y, v);
            Ok(())
        }
        _ => {
            // RST n: llamada a la dirección y * 8 (4 M-cycles).
            cpu.call(bus, u16::from(f.y) * 8);
            Ok(())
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

    /// Ciclo interno previo, apila PC y salta a `addr` (`CALL` y `RST`).
    fn call(&mut self, bus: &mut Bus, addr: u16) {
        // En hardware el ciclo interno ocurre antes de escribir en la pila.
        self.tick_m_cycle(bus);
        let pc = self.regs.pc;
        self.push16(bus, pc);
        self.regs.pc = addr;
    }
}
