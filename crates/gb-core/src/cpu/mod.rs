//! Procesador Sharp LR35902 (híbrido entre Intel 8080 y Zilog Z80).

pub mod alu;
pub mod cb;
pub mod disasm;
pub mod instructions;
pub mod registers;

use crate::bus::Bus;
use crate::error::{GbError, GbResult};
use registers::Registers;

/// T-cycles de un M-cycle en DMG (un acceso a memoria o ciclo interno de CPU).
const M_CYCLE: u32 = 4;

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
    /// T-cycles acumulados durante el `step` en curso (4 por cada M-cycle).
    step_cycles: u32,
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
            step_cycles: 0,
        }
    }

    /// Ejecuta un paso de CPU avanzando el bus 1 M-cycle por acceso y devuelve los T-cycles consumidos.
    ///
    /// Un paso es UNA de estas cosas: esperar en `HALT` (4 T-cycles), atender
    /// una interrupción (20 T-cycles) o ejecutar una instrucción completa.
    pub fn step(&mut self, bus: &mut Bus) -> GbResult<u32> {
        self.step_cycles = 0;

        if self.halted {
            if pending_interrupts(bus) == 0 {
                self.tick_m_cycle(bus);
                return Ok(self.step_cycles);
            }
            // Cualquier interrupción pendiente despierta, aunque IME=0.
            self.halted = false;
        }

        if self.ime && pending_interrupts(bus) != 0 {
            self.service_interrupt(bus);
            return Ok(self.step_cycles);
        }

        // EI solo surte efecto DESPUÉS de la instrucción que le sigue.
        let ei_was_pending = self.ei_pending;

        let opcode_pc = self.regs.pc;
        let opcode = self.fetch8(bus);
        match instructions::execute_base(self, bus, opcode, opcode_pc) {
            Ok(()) => {
                // Si la instrucción fue DI, `ei_pending` ya se habrá cancelado.
                if ei_was_pending && self.ei_pending {
                    self.ime = true;
                    self.ei_pending = false;
                }
                Ok(self.step_cycles)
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

    /// Avanza los periféricos del bus 1 M-cycle (4 T-cycles) y lo suma al paso actual.
    pub(crate) fn tick_m_cycle(&mut self, bus: &mut Bus) {
        bus.tick(M_CYCLE);
        self.step_cycles += M_CYCLE;
    }

    /// Lee un byte del bus y avanza los periféricos 1 M-cycle (4 T-cycles).
    pub(crate) fn bus_read(&mut self, bus: &mut Bus, addr: u16) -> u8 {
        let val = bus.read8(addr);
        self.tick_m_cycle(bus);
        val
    }

    /// Escribe un byte en el bus y avanza los periféricos 1 M-cycle (4 T-cycles).
    pub(crate) fn bus_write(&mut self, bus: &mut Bus, addr: u16, val: u8) {
        bus.write8(addr, val);
        self.tick_m_cycle(bus);
    }

    /// Indica si el próximo `step` ejecutará un opcode (y no un HALT en
    /// espera ni el despacho de una interrupción). Lo usa `--doctor` para
    /// escribir una línea solo antes de cada instrucción real.
    #[must_use]
    pub fn will_execute_instruction(&self, bus: &Bus) -> bool {
        let pending = pending_interrupts(bus) != 0;
        if self.halted && !pending {
            return false;
        }
        !(self.ime && pending)
    }

    /// Atiende la interrupción pendiente de mayor prioridad: IME=0, borra su
    /// bit en IF, apila PC y salta al vector. Cuesta 20 T-cycles (5 M-cycles).
    fn service_interrupt(&mut self, bus: &mut Bus) {
        // 2 M-cycles internos de reconocimiento antes de apilar PC.
        self.tick_m_cycle(bus);
        self.tick_m_cycle(bus);
        if let Some(interrupt) = bus.interrupts.highest_pending() {
            self.ime = false;
            self.ei_pending = false;
            self.halt_bug = false;
            bus.interrupts.if_reg &= !interrupt.mask();
            let pc = self.regs.pc;
            self.push16(bus, pc);
            self.regs.pc = interrupt.vector();
        }
        // 1 M-cycle interno final al saltar al vector.
        self.tick_m_cycle(bus);
    }

    /// Lee el byte en PC (1 M-cycle) y avanza PC (salvo si hay HALT bug pendiente).
    pub fn fetch8(&mut self, bus: &mut Bus) -> u8 {
        let v = self.bus_read(bus, self.regs.pc);
        if self.halt_bug {
            // HALT bug: PC no se incrementa, así que este byte se leerá dos veces.
            self.halt_bug = false;
        } else {
            self.regs.pc = self.regs.pc.wrapping_add(1);
        }
        v
    }

    /// Lee un inmediato de 16 bits en little-endian (2 M-cycles, byte bajo primero).
    pub fn fetch16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.fetch8(bus);
        let hi = self.fetch8(bus);
        u16::from_le_bytes([lo, hi])
    }

    /// Apila un valor de 16 bits (2 M-cycles; primero el byte alto, SP decrece).
    pub fn push16(&mut self, bus: &mut Bus, val: u16) {
        let [lo, hi] = val.to_le_bytes();
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        self.bus_write(bus, self.regs.sp, hi);
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        self.bus_write(bus, self.regs.sp, lo);
    }

    /// Desapila un valor de 16 bits (2 M-cycles; primero el byte bajo, SP crece).
    pub fn pop16(&mut self, bus: &mut Bus) -> u16 {
        let lo = self.bus_read(bus, self.regs.sp);
        self.regs.sp = self.regs.sp.wrapping_add(1);
        let hi = self.bus_read(bus, self.regs.sp);
        self.regs.sp = self.regs.sp.wrapping_add(1);
        u16::from_le_bytes([lo, hi])
    }

    /// Lee el registro de 8 bits `r[idx]`: 0=B 1=C 2=D 3=E 4=H 5=L 6=(HL) 7=A.
    pub fn read_r(&mut self, bus: &mut Bus, idx: u8) -> u8 {
        match idx & 0x07 {
            0 => self.regs.b,
            1 => self.regs.c,
            2 => self.regs.d,
            3 => self.regs.e,
            4 => self.regs.h,
            5 => self.regs.l,
            6 => self.bus_read(bus, self.regs.hl()),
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
            6 => self.bus_write(bus, self.regs.hl(), val),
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
    pub fn stop(&mut self, bus: &mut Bus) {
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

    #[test]
    fn interrupt_dispatch_respects_priority_and_costs_20_cycles() {
        // Timer y STAT pendientes: se atiende primero STAT (0x48).
        let (mut cpu, mut bus) = setup(&[0x00]);
        cpu.ime = true;
        cpu.regs.sp = 0xD000;
        bus.interrupts.ie = 0x1F;
        bus.interrupts.if_reg = 0xE0 | 0x06;
        assert!(!cpu.will_execute_instruction(&bus));
        assert_eq!(cpu.step(&mut bus).unwrap(), 20);
        assert_eq!(cpu.regs.pc, 0x0048);
        assert!(!cpu.ime);
        assert_eq!(bus.interrupts.if_reg & 0x1F, 0x04);
        assert_eq!(cpu.pop16(&mut bus), PROG);
    }

    #[test]
    fn halt_wakes_without_dispatch_when_ime_is_off() {
        // HALT ; INC A  con IME=0: despierta y continúa sin saltar al vector.
        let (mut cpu, mut bus) = setup(&[0x76, 0x3C]);
        bus.interrupts.ie = 0x04;
        bus.interrupts.if_reg = 0xE0;
        cpu.step(&mut bus).unwrap();
        assert!(cpu.halted);
        assert!(!cpu.will_execute_instruction(&bus));
        assert_eq!(cpu.step(&mut bus).unwrap(), M_CYCLE);
        bus.interrupts.if_reg |= 0x04;
        cpu.step(&mut bus).unwrap();
        assert_eq!(cpu.regs.a, 0x02);
        assert_eq!(cpu.regs.pc, PROG + 2);
    }

    #[test]
    fn ei_then_halt_with_pending_interrupt_clears_halt_bug_on_dispatch() {
        // EI ; HALT con interrupción de Timer ya pendiente: al saltar a 0x0050 no debe
        // repetir la primera instrucción del vector (no hereda el halt_bug).
        let (mut cpu, mut bus) = setup(&[0xFB, 0x76, 0x00]);
        bus.cartridge.rom[0x0050] = 0x3C; // INC A
        bus.cartridge.rom[0x0051] = 0xD9; // RETI
        bus.interrupts.ie = 0x04;
        bus.interrupts.if_reg = 0xE4;
        cpu.regs.a = 0;

        cpu.step(&mut bus).unwrap(); // EI
        cpu.step(&mut bus).unwrap(); // HALT (activa IME al final y deja halt_bug)
        assert_eq!(cpu.step(&mut bus).unwrap(), 20); // Despacho a 0x0050
        assert_eq!(cpu.regs.pc, 0x0050);

        cpu.step(&mut bus).unwrap(); // INC A en 0x0050: solo una vez
        assert_eq!(cpu.regs.a, 1);
        assert_eq!(cpu.regs.pc, 0x0051);
    }

    #[test]
    fn memory_accesses_advance_bus_one_m_cycle_at_a_time() {
        // LDH (0x04),A reinicia DIV en M3 (tras M1+M2); luego M3 avanza 4 T-cycles.
        // Después LDH A,(0x04) lee DIV en su M3 (8 T-cycles después -> counter = 12).
        let (mut cpu, mut bus) = setup(&[0xE0, 0x04, 0xF0, 0x04]);
        bus.timer.internal_counter = 0x1234;

        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        // Tras M3 de LDH (0x04),A solo ha transcurrido 1 M-cycle desde el reset.
        assert_eq!(bus.timer.internal_counter, 4);

        // Si colocamos el contador justo 8 T-cycles antes de que DIV pase de 0x00 a 0x01,
        // M1 (fetch 0xF0) y M2 (fetch 0x04) lo llevan a 0x0100 ANTES de leer 0xFF04 en M3.
        bus.timer.internal_counter = 0x00F8;
        assert_eq!(cpu.step(&mut bus).unwrap(), 12);
        assert_eq!(cpu.regs.a, 0x01);
        assert_eq!(bus.timer.internal_counter, 0x0104);
    }
}
