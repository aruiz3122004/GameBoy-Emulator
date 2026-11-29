//! Procesador Sharp LR35902 (híbrido entre Intel 8080 y Zilog Z80).

pub mod alu;
pub mod cb;
pub mod disasm;
pub mod instructions;
pub mod registers;

use crate::bus::Bus;
use crate::error::{GbError, GbResult};
use registers::Registers;

/// T-cycles que consume la CPU por cada paso mientras está en `HALT`.
const HALT_IDLE_CYCLES: u32 = 4;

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

    /// Ejecuta un paso de CPU (siguiente opcode) y devuelve los T-cycles consumidos.
    ///
    /// El despacho de interrupciones se añade en la Fase 2b; aquí solo se
    /// despierta de `HALT` cuando `(IE & IF) != 0`.
    pub fn step(&mut self, bus: &mut Bus) -> GbResult<u32> {
        if self.halted {
            if pending_interrupts(bus) == 0 {
                return Ok(HALT_IDLE_CYCLES);
            }
            self.halted = false;
        }

        // EI solo surte efecto DESPUÉS de la instrucción que le sigue.
        let ei_was_pending = self.ei_pending;

        let opcode_pc = self.regs.pc;
        let opcode = self.fetch8(bus);
        match instructions::execute_base(self, bus, opcode, opcode_pc) {
            Ok(cycles) => {
                // Si la instrucción fue DI, `ei_pending` ya se habrá cancelado.
                if ei_was_pending && self.ei_pending {
                    self.ime = true;
                    self.ei_pending = false;
                }
                Ok(cycles)
            }
            Err(err) => {
                // Opcode ilegal: la CPU queda bloqueada en ese PC y cada
                // llamada posterior devuelve el mismo error.
                if matches!(err, GbError::IllegalOpcode { .. }) {
                    self.regs.pc = opcode_pc;
                }
                Err(err)
            }
        }
    }

    /// Lee el byte en PC y avanza PC (salvo si hay HALT bug pendiente).
    pub fn fetch8(&mut self, bus: &Bus) -> u8 {
        let v = bus.read8(self.regs.pc);
        if self.halt_bug {
            // HALT bug: PC no se incrementa, así que este byte se leerá dos veces.
            self.halt_bug = false;
        } else {
            self.regs.pc = self.regs.pc.wrapping_add(1);
        }
        v
    }

    /// Lee un inmediato de 16 bits en little-endian (byte bajo primero).
    pub fn fetch16(&mut self, bus: &Bus) -> u16 {
        let lo = self.fetch8(bus);
        let hi = self.fetch8(bus);
        u16::from_le_bytes([lo, hi])
    }

    /// Apila un valor de 16 bits (primero el byte alto, SP decrece).
    pub fn push16(&mut self, bus: &mut Bus, val: u16) {
        let [lo, hi] = val.to_le_bytes();
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        bus.write8(self.regs.sp, hi);
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        bus.write8(self.regs.sp, lo);
    }

    /// Desapila un valor de 16 bits (primero el byte bajo, SP crece).
    pub fn pop16(&mut self, bus: &Bus) -> u16 {
        let lo = bus.read8(self.regs.sp);
        self.regs.sp = self.regs.sp.wrapping_add(1);
        let hi = bus.read8(self.regs.sp);
        self.regs.sp = self.regs.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    /// Lee el registro de 8 bits `r[idx]`: 0=B 1=C 2=D 3=E 4=H 5=L 6=(HL) 7=A.
    #[must_use]
    pub fn read_r(&self, bus: &Bus, idx: u8) -> u8 {
        match idx & 0x07 {
            0 => self.regs.b,
            1 => self.regs.c,
            2 => self.regs.d,
            3 => self.regs.e,
            4 => self.regs.h,
            5 => self.regs.l,
            6 => bus.read8(self.regs.hl()),
            _ => self.regs.a,
        }
    }

    /// Escribe el registro de 8 bits `r[idx]` (mismo orden que `read_r`).
    pub fn write_r(&mut self, bus: &mut Bus, idx: u8, val: u8) {
        match idx & 0x07 {
            0 => self.regs.b = val,
            1 => self.regs.c = val,
            2 => self.regs.d = val,
            3 => self.regs.e = val,
            4 => self.regs.h = val,
            5 => self.regs.l = val,
            6 => bus.write8(self.regs.hl(), val),
            _ => self.regs.a = val,
        }
    }

    /// Lee el par `rp[idx]`: 0=BC 1=DE 2=HL 3=SP.
    #[must_use]
    pub fn read_rp(&self, idx: u8) -> u16 {
        match idx & 0x03 {
            0 => self.regs.bc(),
            1 => self.regs.de(),
            2 => self.regs.hl(),
            _ => self.regs.sp,
        }
    }

    /// Escribe el par `rp[idx]`: 0=BC 1=DE 2=HL 3=SP.
    pub fn write_rp(&mut self, idx: u8, val: u16) {
        match idx & 0x03 {
            0 => self.regs.set_bc(val),
            1 => self.regs.set_de(val),
            2 => self.regs.set_hl(val),
            _ => self.regs.sp = val,
        }
    }

    /// Lee el par `rp2[idx]` (PUSH/POP): 0=BC 1=DE 2=HL 3=AF.
    #[must_use]
    pub fn read_rp2(&self, idx: u8) -> u16 {
        match idx & 0x03 {
            0 => self.regs.bc(),
            1 => self.regs.de(),
            2 => self.regs.hl(),
            _ => self.regs.af(),
        }
    }

    /// Escribe el par `rp2[idx]` (PUSH/POP): con AF se enmascaran los 4 bits bajos de F.
    pub fn write_rp2(&mut self, idx: u8, val: u16) {
        match idx & 0x03 {
            0 => self.regs.set_bc(val),
            1 => self.regs.set_de(val),
            2 => self.regs.set_hl(val),
            _ => self.regs.set_af(val),
        }
    }

    /// `HALT`: detiene la CPU hasta que `(IE & IF) != 0`.
    ///
    /// Si IME=0 y ya hay una interrupción pendiente, la CPU no se detiene y
    /// ocurre el "HALT bug": el byte siguiente se lee dos veces. Si IME=1 y hay
    /// interrupción pendiente, no se detiene (se atenderá en el siguiente paso).
    pub fn enter_halt(&mut self, bus: &Bus) {
        if pending_interrupts(bus) == 0 {
            self.halted = true;
        } else if !self.ime {
            self.halt_bug = true;
        }
    }

    /// `STOP` (2 bytes): implementación mínima. Consume el byte que le sigue y
    /// continúa como un NOP; no apaga el LCD ni espera al joypad.
    pub fn stop(&mut self, bus: &Bus) {
        let _ = self.fetch8(bus);
    }
}

/// Interrupciones solicitadas y habilitadas (`IE & IF`, solo los 5 bits bajos).
fn pending_interrupts(bus: &Bus) -> u8 {
    bus.interrupts.ie & bus.interrupts.if_reg & 0x1F
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};
    use crate::cartridge::Cartridge;
    use registers::{FLAG_C, FLAG_Z};

    /// Dirección de WRAM donde se colocan los programas de prueba.
    const PROG: u16 = 0xC000;

    /// Crea CPU y bus con `program` cargado en WRAM y PC apuntando a él.
    fn setup(program: &[u8]) -> (Cpu, Bus) {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        rom[0x0147] = 0x00;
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
    fn initial_state_without_boot_rom() {
        let cpu = Cpu::new(false);
        assert_eq!(cpu.regs.af(), 0x01B0);
        assert_eq!(cpu.regs.bc(), 0x0013);
        assert_eq!(cpu.regs.de(), 0x00D8);
        assert_eq!(cpu.regs.hl(), 0x014D);
        assert_eq!(cpu.regs.sp, 0xFFFE);
        assert_eq!(cpu.regs.pc, 0x0100);
    }

    #[test]
    fn conditional_jumps_cost_more_when_taken() {
        // JR NZ,+2 con Z=1 (no tomado) y con Z=0 (tomado).
        let (mut cpu, mut bus) = setup(&[0x20, 0x02]);
        cpu.regs.set_flag(FLAG_Z, true);
        assert_eq!(cpu.step(&mut bus).unwrap(), 8);
        assert_eq!(cpu.regs.pc, PROG + 2);

        let (mut cpu, mut bus) = setup(&[0x20, 0x02]);
        cpu.regs.set_flag(FLAG_Z, false);
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert_eq!(cpu.regs.pc, PROG + 4);

        // CALL C,a16: 12 no tomado, 24 tomado; RET C: 8 / 20.
        let (mut cpu, mut bus) = setup(&[0xDC, 0x00, 0xD0]);
        cpu.regs.set_flag(FLAG_C, false);
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);

        let (mut cpu, mut bus) = setup(&[0xDC, 0x00, 0xD0]);
        bus.write8(0xD000, 0xD8); // RET C
        cpu.regs.set_flag(FLAG_C, true);
        assert_eq!(cpu.step(&mut bus).unwrap(), 24);
        assert_eq!(cpu.regs.pc, 0xD000);
        assert_eq!(cpu.step(&mut bus).unwrap(), 20);
        assert_eq!(cpu.regs.pc, PROG + 3);

        // JP NZ,a16 con Z=1: 12 ciclos, no salta.
        let (mut cpu, mut bus) = setup(&[0xC2, 0x00, 0xD0]);
        cpu.regs.set_flag(FLAG_Z, true);
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert_eq!(cpu.regs.pc, PROG + 3);
    }

    #[test]
    fn illegal_opcodes_return_error_and_lock_cpu() {
        for op in [
            0xD3u8, 0xDB, 0xDD, 0xE3, 0xE4, 0xEB, 0xEC, 0xED, 0xF4, 0xFC, 0xFD,
        ] {
            let (mut cpu, mut bus) = setup(&[op]);
            let expected = GbError::IllegalOpcode {
                opcode: op,
                pc: PROG,
            };
            assert_eq!(cpu.step(&mut bus), Err(expected.clone()));
            // Sigue bloqueada en el mismo PC.
            assert_eq!(cpu.step(&mut bus), Err(expected));
        }
    }

    #[test]
    fn pop_af_masks_low_nibble_of_f() {
        // LD BC,0x12FF ; PUSH BC ; POP AF
        let (mut cpu, mut bus) = setup(&[0x01, 0xFF, 0x12, 0xC5, 0xF1]);
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert_eq!(cpu.step(&mut bus).unwrap(), 16);
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert_eq!(cpu.regs.af(), 0x12F0);
    }

    #[test]
    fn ld_hl_increment_and_ldh() {
        // LD HL,0xC100 ; LD A,0x5A ; LD (HL+),A ; LDH (0x80),A ; LD A,(HL-)
        let (mut cpu, mut bus) = setup(&[0x21, 0x00, 0xC1, 0x3E, 0x5A, 0x22, 0xE0, 0x80, 0x3A]);
        for _ in 0..4 {
            cpu.step(&mut bus).unwrap();
        }
        assert_eq!(bus.read8(0xC100), 0x5A);
        assert_eq!(bus.read8(0xFF80), 0x5A);
        assert_eq!(cpu.regs.hl(), 0xC101);
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.hl(), 0xC100);
    }

    #[test]
    fn ei_takes_effect_after_next_instruction_and_di_is_immediate() {
        // EI ; NOP ; DI
        let (mut cpu, mut bus) = setup(&[0xFB, 0x00, 0xF3]);
        cpu.step(&mut bus).unwrap();
        assert!(!cpu.ime);
        cpu.step(&mut bus).unwrap();
        assert!(cpu.ime);
        cpu.step(&mut bus).unwrap();
        assert!(!cpu.ime);
    }

    #[test]
    fn halt_bug_reads_next_byte_twice() {
        // HALT con IME=0 e interrupción pendiente ; INC A
        let (mut cpu, mut bus) = setup(&[0x76, 0x3C]);
        bus.interrupts.ie = 0x01;
        bus.interrupts.if_reg = 0xE1;
        cpu.regs.a = 0;
        cpu.step(&mut bus).unwrap();
        assert!(!cpu.halted);
        cpu.step(&mut bus).unwrap();
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.a, 2);
        assert_eq!(cpu.regs.pc, PROG + 2);
    }
}
