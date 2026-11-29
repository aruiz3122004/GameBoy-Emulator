//! Decodificación y ejecución de los 256 opcodes extendidos con prefijo `0xCB`.
//!
//! El segundo byte se decodifica con los mismos campos que los opcodes base:
//!
//! ```text
//!   bits:  7 6 | 5 4 3 | 2 1 0
//!          x   |   y   |   z
//!   x = 0: rotación/desplazamiento número y sobre r[z]
//!   x = 1: BIT y, r[z]
//!   x = 2: RES y, r[z]
//!   x = 3: SET y, r[z]
//! ```
//!
//! Ciclos (prefijo incluido): 8 con registro, 16 con `(HL)` y 12 para `BIT n,(HL)`
//! (solo lee memoria, no escribe).

use super::registers::{Registers, FLAG_C, FLAG_H, FLAG_N, FLAG_Z};
use crate::bus::Bus;
use crate::cpu::Cpu;
use crate::error::GbResult;

/// Índice de `(HL)` dentro de la tabla `r[z]`.
const HL_INDIRECT: u8 = 6;

/// Ejecuta una instrucción `0xCB` (rotaciones, desplazamientos y bits) y devuelve los T-cycles.
///
/// Los ciclos devueltos incluyen los 4 del byte de prefijo `0xCB`.
pub fn execute_cb(cpu: &mut Cpu, bus: &mut Bus, cb_opcode: u8) -> GbResult<u32> {
    let x = cb_opcode >> 6;
    let y = (cb_opcode >> 3) & 0x07;
    let z = cb_opcode & 0x07;
    let value = cpu.read_r(bus, z);

    match x {
        0 => {
            let result = rotate_shift(&mut cpu.regs, y, value);
            cpu.write_r(bus, z, result);
        }
        1 => {
            // BIT y,r: Z=1 si el bit es 0; N=0, H=1 y C intacto.
            cpu.regs.set_flag(FLAG_Z, value & (1 << y) == 0);
            cpu.regs.set_flag(FLAG_N, false);
            cpu.regs.set_flag(FLAG_H, true);
        }
        2 => {
            // RES y,r: pone el bit a 0 (no toca flags).
            cpu.write_r(bus, z, value & !(1 << y));
        }
        _ => {
            // SET y,r: pone el bit a 1 (no toca flags).
            cpu.write_r(bus, z, value | (1 << y));
        }
    }

    Ok(cb_cycles(x, z))
}

/// T-cycles de un opcode CB según el bloque `x` y el operando `z`.
const fn cb_cycles(x: u8, z: u8) -> u32 {
    if z != HL_INDIRECT {
        8
    } else if x == 1 {
        12
    } else {
        16
    }
}

/// Aplica la rotación/desplazamiento número `op` (campo `y`) y actualiza los flags.
///
/// Orden: RLC, RRC, RL, RR, SLA, SRA, SWAP, SRL. A diferencia de RLCA/RLA/RRCA/RRA,
/// todas estas calculan Z a partir del resultado. N=0 y H=0 siempre.
fn rotate_shift(regs: &mut Registers, op: u8, v: u8) -> u8 {
    let old_c = u8::from(regs.flag(FLAG_C));
    let (result, carry) = match op & 0x07 {
        // RLC: el bit 7 pasa a C y al bit 0.
        0 => (v.rotate_left(1), v & 0x80 != 0),
        // RRC: el bit 0 pasa a C y al bit 7.
        1 => (v.rotate_right(1), v & 0x01 != 0),
        // RL: rota a la izquierda a través de C.
        2 => ((v << 1) | old_c, v & 0x80 != 0),
        // RR: rota a la derecha a través de C.
        3 => ((v >> 1) | (old_c << 7), v & 0x01 != 0),
        // SLA: desplazamiento aritmético a la izquierda (entra 0 por el bit 0).
        4 => (v << 1, v & 0x80 != 0),
        // SRA: desplazamiento aritmético a la derecha (el bit 7 se conserva).
        5 => ((v >> 1) | (v & 0x80), v & 0x01 != 0),
        // SWAP: intercambia los nibbles; C=0.
        6 => (v.rotate_left(4), false),
        // SRL: desplazamiento lógico a la derecha (entra 0 por el bit 7).
        _ => (v >> 1, v & 0x01 != 0),
    };
    regs.set_flags(result == 0, false, false, carry);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};
    use crate::cartridge::Cartridge;

    /// Dirección de WRAM donde se colocan los programas de prueba.
    const PROG: u16 = 0xC000;

    /// Crea CPU y bus con `program` cargado en WRAM y PC apuntando a él.
    fn setup(program: &[u8]) -> (Cpu, Bus) {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        let cart = Cartridge::from_rom(rom, None).unwrap();
        let mut bus = Bus::new(cart, None);
        for (i, b) in program.iter().enumerate() {
            bus.write8(PROG + i as u16, *b);
        }
        let mut cpu = Cpu::new(false);
        cpu.regs.pc = PROG;
        (cpu, bus)
    }

    #[test]
    fn rlc_sets_zero_flag_unlike_rlca() {
        // RLC B con B=0 -> Z=1.
        let (mut cpu, mut bus) = setup(&[0xCB, 0x00]);
        cpu.regs.b = 0;
        assert_eq!(cpu.step(&mut bus).unwrap(), 8);
        assert!(cpu.regs.flag(FLAG_Z));
        assert!(!cpu.regs.flag(FLAG_C));

        // RLC B con B=0x85 -> 0x0B, C=1, Z=0.
        let (mut cpu, mut bus) = setup(&[0xCB, 0x00]);
        cpu.regs.b = 0x85;
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.b, 0x0B);
        assert!(cpu.regs.flag(FLAG_C));
        assert!(!cpu.regs.flag(FLAG_Z));
    }

    #[test]
    fn rr_through_carry_and_sra_keeps_sign() {
        // RR A con A=0x01 y C=1 -> A=0x80, C=1.
        let (mut cpu, mut bus) = setup(&[0xCB, 0x1F, 0xCB, 0x2F]);
        cpu.regs.a = 0x01;
        cpu.regs.set_flag(FLAG_C, true);
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.a, 0x80);
        assert!(cpu.regs.flag(FLAG_C));
        // SRA A con A=0x80 -> 0xC0, C=0.
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.a, 0xC0);
        assert!(!cpu.regs.flag(FLAG_C));
    }

    #[test]
    fn swap_and_srl() {
        // SWAP C ; SRL C
        let (mut cpu, mut bus) = setup(&[0xCB, 0x31, 0xCB, 0x39]);
        cpu.regs.c = 0xF1;
        cpu.regs.set_flag(FLAG_C, true);
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.c, 0x1F);
        assert!(!cpu.regs.flag(FLAG_C));
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.c, 0x0F);
        assert!(cpu.regs.flag(FLAG_C));
    }

    #[test]
    fn bit_res_set_and_hl_cycles() {
        // LD HL,0xC100 ; BIT 7,(HL) ; SET 7,(HL) ; BIT 7,(HL) ; RES 7,(HL)
        let (mut cpu, mut bus) = setup(&[
            0x21, 0x00, 0xC1, 0xCB, 0x7E, 0xCB, 0xFE, 0xCB, 0x7E, 0xCB, 0xBE,
        ]);
        cpu.step(&mut bus).unwrap();
        cpu.regs.set_flag(FLAG_C, true);

        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert!(cpu.regs.flag(FLAG_Z));
        assert!(cpu.regs.flag(FLAG_H));
        assert!(cpu.regs.flag(FLAG_C)); // BIT no toca C.

        assert_eq!(cpu.step(&mut bus).unwrap(), 16);
        assert_eq!(bus.read8(0xC100), 0x80);

        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert!(!cpu.regs.flag(FLAG_Z));

        assert_eq!(cpu.step(&mut bus).unwrap(), 16);
        assert_eq!(bus.read8(0xC100), 0x00);
    }
}
