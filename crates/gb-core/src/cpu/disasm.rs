//! Desensamblador legible de instrucciones LR35902 para `--trace` y el depurador.
//!
//! Decodifica los 256 opcodes base y los 256 opcodes con prefijo `0xCB`
//! siguiendo la misma estructura por campos `x/y/z` que `cpu/instructions.rs`,
//! leyendo del `Bus` mediante `peek8` para no producir efectos secundarios.

use crate::bus::Bus;
use crate::error::GbResult;

/// Nombres de los 8 operandos de registro (`r[idx]`).
const REG8_NAMES: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
/// Nombres de pares de 16 bits (`rp[idx]`).
const RP_NAMES: [&str; 4] = ["BC", "DE", "HL", "SP"];
/// Nombres de pares de 16 bits para PUSH/POP (`rp2[idx]`).
const RP2_NAMES: [&str; 4] = ["BC", "DE", "HL", "AF"];
/// Nombres de las 4 condiciones de salto/retorno/llamada (`cc[idx]`).
const CC_NAMES: [&str; 4] = ["NZ", "Z", "NC", "C"];
/// Nombres de las 8 operaciones ALU (`alu[idx]`).
const ALU_NAMES: [&str; 8] = [
    "ADD A,", "ADC A,", "SUB ", "SBC A,", "AND ", "XOR ", "OR ", "CP ",
];
/// Nombres de las 8 operaciones de rotación/desplazamiento `0xCB` (`rot[idx]`).
const CB_ROT_NAMES: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SWAP", "SRL"];

/// Resultado de desensamblar una instrucción en una dirección dada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisassembledInstr {
    /// Dirección de inicio de la instrucción.
    pub addr: u16,
    /// Texto ensamblador formateado (ej. `LD A,(HL+)`).
    pub mnemonic: String,
    /// Longitud total en bytes de la instrucción (1, 2 o 3).
    pub byte_len: u8,
}

/// Desensambla la instrucción situada en `pc` leyendo del `Bus` sin efectos secundarios.
pub fn disassemble(bus: &Bus, pc: u16) -> GbResult<DisassembledInstr> {
    let bytes = [
        bus.peek8(pc),
        bus.peek8(pc.wrapping_add(1)),
        bus.peek8(pc.wrapping_add(2)),
    ];
    Ok(disassemble_bytes(pc, bytes))
}

/// Desensambla `count` instrucciones consecutivas empezando en `start`.
#[must_use]
pub fn disassemble_range(bus: &Bus, start: u16, count: usize) -> Vec<DisassembledInstr> {
    let mut out = Vec::with_capacity(count);
    let mut addr = start;
    for _ in 0..count {
        let bytes = [
            bus.peek8(addr),
            bus.peek8(addr.wrapping_add(1)),
            bus.peek8(addr.wrapping_add(2)),
        ];
        let instr = disassemble_bytes(addr, bytes);
        addr = addr.wrapping_add(u16::from(instr.byte_len));
        out.push(instr);
    }
    out
}

/// Desensambla una instrucción a partir de su dirección y los 3 bytes a partir de `pc`.
///
/// Es una función pura sin acceso al `Bus`, ideal para el buffer circular de `--trace`.
#[must_use]
pub fn disassemble_bytes(pc: u16, bytes: [u8; 3]) -> DisassembledInstr {
    let opcode = bytes[0];
    let d8 = bytes[1];
    let d16 = u16::from_le_bytes([bytes[1], bytes[2]]);

    let x = opcode >> 6;
    let y = (opcode >> 3) & 0x07;
    let z = opcode & 0x07;
    let p = y >> 1;
    let q = y & 0x01;

    let (mnemonic, byte_len) = match x {
        0 => decode_x0(pc, y, z, p, q, d8, d16),
        1 => {
            if opcode == 0x76 {
                ("HALT".to_string(), 1)
            } else {
                (
                    format!(
                        "LD {},{}",
                        REG8_NAMES[usize::from(y)],
                        REG8_NAMES[usize::from(z)]
                    ),
                    1,
                )
            }
        }
        2 => (
            format!(
                "{}{}",
                ALU_NAMES[usize::from(y)],
                REG8_NAMES[usize::from(z)]
            ),
            1,
        ),
        _ => decode_x3(opcode, y, z, p, q, d8, d16),
    };

    DisassembledInstr {
        addr: pc,
        mnemonic,
        byte_len,
    }
}

/// Decodifica el bloque `x = 0` (cargas de 16 bits, INC/DEC, saltos relativos y ops sobre A).
fn decode_x0(pc: u16, y: u8, z: u8, p: u8, q: u8, d8: u8, d16: u16) -> (String, u8) {
    match z {
        0 => match y {
            0 => ("NOP".to_string(), 1),
            1 => (format!("LD (0x{d16:04X}),SP"), 3),
            2 => ("STOP".to_string(), 2),
            3 => {
                let target = relative_target(pc, d8);
                (format!("JR 0x{target:04X}"), 2)
            }
            _ => {
                let cc = CC_NAMES[usize::from(y - 4)];
                let target = relative_target(pc, d8);
                (format!("JR {cc},0x{target:04X}"), 2)
            }
        },
        1 => {
            let rp = RP_NAMES[usize::from(p)];
            if q == 0 {
                (format!("LD {rp},0x{d16:04X}"), 3)
            } else {
                (format!("ADD HL,{rp}"), 1)
            }
        }
        2 => {
            let target = match p {
                0 => "(BC)",
                1 => "(DE)",
                2 => "(HL+)",
                _ => "(HL-)",
            };
            if q == 0 {
                (format!("LD {target},A"), 1)
            } else {
                (format!("LD A,{target}"), 1)
            }
        }
        3 => {
            let rp = RP_NAMES[usize::from(p)];
            if q == 0 {
                (format!("INC {rp}"), 1)
            } else {
                (format!("DEC {rp}"), 1)
            }
        }
        4 => (format!("INC {}", REG8_NAMES[usize::from(y)]), 1),
        5 => (format!("DEC {}", REG8_NAMES[usize::from(y)]), 1),
        6 => (format!("LD {},0x{d8:02X}", REG8_NAMES[usize::from(y)]), 2),
        _ => {
            let op = match y {
                0 => "RLCA",
                1 => "RRCA",
                2 => "RLA",
                3 => "RRA",
                4 => "DAA",
                5 => "CPL",
                6 => "SCF",
                _ => "CCF",
            };
            (op.to_string(), 1)
        }
    }
}

/// Decodifica el bloque `x = 3` (retornos, pila, saltos, llamadas, prefijo CB, LDH y ALU d8).
fn decode_x3(opcode: u8, y: u8, z: u8, p: u8, q: u8, d8: u8, d16: u16) -> (String, u8) {
    match z {
        0 => match y {
            0..=3 => (format!("RET {}", CC_NAMES[usize::from(y)]), 1),
            4 => (format!("LDH (0xFF{d8:02X}),A"), 2),
            5 => (format!("ADD SP,{}", format_signed_i8(d8)), 2),
            6 => (format!("LDH A,(0xFF{d8:02X})"), 2),
            _ => (format!("LD HL,SP{}", format_signed_i8(d8)), 2),
        },
        1 => {
            if q == 0 {
                (format!("POP {}", RP2_NAMES[usize::from(p)]), 1)
            } else {
                let op = match p {
                    0 => "RET",
                    1 => "RETI",
                    2 => "JP HL",
                    _ => "LD SP,HL",
                };
                (op.to_string(), 1)
            }
        }
        2 => match y {
            0..=3 => (format!("JP {},0x{d16:04X}", CC_NAMES[usize::from(y)]), 3),
            4 => ("LD (0xFF00+C),A".to_string(), 1),
            5 => (format!("LD (0x{d16:04X}),A"), 3),
            6 => ("LD A,(0xFF00+C)".to_string(), 1),
            _ => (format!("LD A,(0x{d16:04X})"), 3),
        },
        3 => match y {
            0 => (format!("JP 0x{d16:04X}"), 3),
            1 => (decode_cb(d8), 2),
            6 => ("DI".to_string(), 1),
            7 => ("EI".to_string(), 1),
            _ => (format!("DB 0x{opcode:02X}"), 1),
        },
        4 => {
            if y <= 3 {
                (format!("CALL {},0x{d16:04X}", CC_NAMES[usize::from(y)]), 3)
            } else {
                (format!("DB 0x{opcode:02X}"), 1)
            }
        }
        5 => {
            if q == 0 {
                (format!("PUSH {}", RP2_NAMES[usize::from(p)]), 1)
            } else if p == 0 {
                (format!("CALL 0x{d16:04X}"), 3)
            } else {
                (format!("DB 0x{opcode:02X}"), 1)
            }
        }
        6 => (format!("{}0x{d8:02X}", ALU_NAMES[usize::from(y)]), 2),
        _ => (format!("RST 0x{:02X}", y * 8), 1),
    }
}

/// Decodifica una instrucción con prefijo `0xCB`.
fn decode_cb(cb_opcode: u8) -> String {
    let x = cb_opcode >> 6;
    let y = (cb_opcode >> 3) & 0x07;
    let z = cb_opcode & 0x07;
    let reg = REG8_NAMES[usize::from(z)];
    match x {
        0 => format!("{} {reg}", CB_ROT_NAMES[usize::from(y)]),
        1 => format!("BIT {y},{reg}"),
        2 => format!("RES {y},{reg}"),
        _ => format!("SET {y},{reg}"),
    }
}

/// Calcula la dirección de destino de un salto relativo `JR` (PC + 2 + offset con signo).
fn relative_target(pc: u16, offset: u8) -> u16 {
    let signed = i16::from(offset as i8);
    pc.wrapping_add(2).wrapping_add(signed as u16)
}

/// Formatea un desplazamiento de 8 bits con signo como `+N` o `-N`.
fn format_signed_i8(val: u8) -> String {
    let signed = val as i8;
    if signed >= 0 {
        format!("+{signed}")
    } else {
        format!("{signed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disassembles_common_base_and_immediate_instructions() {
        let nop = disassemble_bytes(0x0100, [0x00, 0x00, 0x00]);
        assert_eq!(nop.mnemonic, "NOP");
        assert_eq!(nop.byte_len, 1);

        let jp = disassemble_bytes(0x0101, [0xC3, 0x50, 0x01]);
        assert_eq!(jp.mnemonic, "JP 0x0150");
        assert_eq!(jp.byte_len, 3);

        let ldi = disassemble_bytes(0x0150, [0x2A, 0x00, 0x00]);
        assert_eq!(ldi.mnemonic, "LD A,(HL+)");
        assert_eq!(ldi.byte_len, 1);

        let ldh = disassemble_bytes(0x0151, [0xF0, 0x44, 0x00]);
        assert_eq!(ldh.mnemonic, "LDH A,(0xFF44)");
        assert_eq!(ldh.byte_len, 2);

        let jr_back = disassemble_bytes(0x0153, [0x20, 0xFC, 0x00]);
        assert_eq!(jr_back.mnemonic, "JR NZ,0x0151");
        assert_eq!(jr_back.byte_len, 2);
    }

    #[test]
    fn disassembles_cb_and_illegal_opcodes() {
        let bit = disassemble_bytes(0x0200, [0xCB, 0x7C, 0x00]);
        assert_eq!(bit.mnemonic, "BIT 7,H");
        assert_eq!(bit.byte_len, 2);

        let swap = disassemble_bytes(0x0202, [0xCB, 0x36, 0x00]);
        assert_eq!(swap.mnemonic, "SWAP (HL)");
        assert_eq!(swap.byte_len, 2);

        let illegal = disassemble_bytes(0x0204, [0xD3, 0x00, 0x00]);
        assert_eq!(illegal.mnemonic, "DB 0xD3");
        assert_eq!(illegal.byte_len, 1);
    }
}
