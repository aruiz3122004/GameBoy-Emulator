//! Unidad aritmético-lógica (ALU) del LR35902.
//!
//! Funciones puras sobre `Registers`: calculan el resultado y actualizan los
//! flags Z/N/H/C exactamente como el hardware (Pan Docs, "CPU Instruction Set").
//! Están separadas de la decodificación para poder probarlas de forma aislada.

use super::registers::{Registers, FLAG_C, FLAG_H, FLAG_N, FLAG_Z};

/// `ADD A,v`: suma sin acarreo de entrada.
pub fn add8(regs: &mut Registers, v: u8) {
    adc_inner(regs, v, 0);
}

/// `ADC A,v`: suma con el carry actual como acarreo de entrada.
pub fn adc8(regs: &mut Registers, v: u8) {
    let carry = u8::from(regs.flag(FLAG_C));
    adc_inner(regs, v, carry);
}

/// Núcleo común de ADD/ADC: H sale del bit 3 y C del bit 7.
fn adc_inner(regs: &mut Registers, v: u8, carry: u8) {
    let a = regs.a;
    let sum = u16::from(a) + u16::from(v) + u16::from(carry);
    let result = sum as u8;
    let half = (a & 0x0F) + (v & 0x0F) + carry > 0x0F;
    regs.a = result;
    regs.set_flags(result == 0, false, half, sum > 0xFF);
}

/// `SUB v`: resta sin préstamo de entrada.
pub fn sub8(regs: &mut Registers, v: u8) {
    regs.a = sbc_inner(regs, v, 0);
}

/// `SBC A,v`: resta con el carry actual como préstamo de entrada.
pub fn sbc8(regs: &mut Registers, v: u8) {
    let carry = u8::from(regs.flag(FLAG_C));
    regs.a = sbc_inner(regs, v, carry);
}

/// `CP v`: igual que `SUB` pero descarta el resultado (solo flags).
pub fn cp8(regs: &mut Registers, v: u8) {
    let _ = sbc_inner(regs, v, 0);
}

/// Núcleo común de SUB/SBC/CP: H y C indican préstamo (borrow) del bit 4 y del bit 8.
fn sbc_inner(regs: &mut Registers, v: u8, carry: u8) -> u8 {
    let a = regs.a;
    let result = a.wrapping_sub(v).wrapping_sub(carry);
    let half = u16::from(a & 0x0F) < u16::from(v & 0x0F) + u16::from(carry);
    let borrow = u16::from(a) < u16::from(v) + u16::from(carry);
    regs.set_flags(result == 0, true, half, borrow);
    result
}

/// `AND v`: H siempre a 1.
pub fn and8(regs: &mut Registers, v: u8) {
    regs.a &= v;
    let z = regs.a == 0;
    regs.set_flags(z, false, true, false);
}

/// `XOR v`.
pub fn xor8(regs: &mut Registers, v: u8) {
    regs.a ^= v;
    let z = regs.a == 0;
    regs.set_flags(z, false, false, false);
}

/// `OR v`.
pub fn or8(regs: &mut Registers, v: u8) {
    regs.a |= v;
    let z = regs.a == 0;
    regs.set_flags(z, false, false, false);
}

/// Ejecuta la operación ALU número `op` (campo `y` del opcode) sobre A.
/// Orden: ADD, ADC, SUB, SBC, AND, XOR, OR, CP.
pub fn alu_op(regs: &mut Registers, op: u8, v: u8) {
    match op & 0x07 {
        0 => add8(regs, v),
        1 => adc8(regs, v),
        2 => sub8(regs, v),
        3 => sbc8(regs, v),
        4 => and8(regs, v),
        5 => xor8(regs, v),
        6 => or8(regs, v),
        _ => cp8(regs, v),
    }
}

/// `INC r` de 8 bits: el flag C no cambia.
pub fn inc8(regs: &mut Registers, v: u8) -> u8 {
    let result = v.wrapping_add(1);
    regs.set_flag(FLAG_Z, result == 0);
    regs.set_flag(FLAG_N, false);
    regs.set_flag(FLAG_H, (v & 0x0F) == 0x0F);
    result
}

/// `DEC r` de 8 bits: el flag C no cambia.
pub fn dec8(regs: &mut Registers, v: u8) -> u8 {
    let result = v.wrapping_sub(1);
    regs.set_flag(FLAG_Z, result == 0);
    regs.set_flag(FLAG_N, true);
    regs.set_flag(FLAG_H, (v & 0x0F) == 0x00);
    result
}

/// `ADD HL,rr`: H sale del bit 11, C del bit 15 y Z no se modifica.
pub fn add16_hl(regs: &mut Registers, v: u16) {
    let hl = regs.hl();
    let (result, carry) = hl.overflowing_add(v);
    let half = (hl & 0x0FFF) + (v & 0x0FFF) > 0x0FFF;
    regs.set_flag(FLAG_N, false);
    regs.set_flag(FLAG_H, half);
    regs.set_flag(FLAG_C, carry);
    regs.set_hl(result);
}

/// Calcula `SP + e8` (con e8 con signo) para `ADD SP,e8` y `LD HL,SP+e8`.
///
/// Z=0 y N=0; H y C se calculan sobre el byte bajo como suma sin signo.
pub fn sp_plus_e8(regs: &mut Registers, offset: u8) -> u16 {
    let sp = regs.sp;
    // Extensión de signo: i8 -> i16 -> u16 y suma con desbordamiento.
    let result = sp.wrapping_add(offset as i8 as i16 as u16);
    let half = (sp & 0x000F) + u16::from(offset & 0x0F) > 0x000F;
    let carry = (sp & 0x00FF) + u16::from(offset) > 0x00FF;
    regs.set_flags(false, false, half, carry);
    result
}

/// `DAA`: ajuste decimal de A tras una suma o resta BCD. N se conserva, H pasa a 0.
pub fn daa(regs: &mut Registers) {
    let mut a = regs.a;
    let n = regs.flag(FLAG_N);
    let h = regs.flag(FLAG_H);
    let mut c = regs.flag(FLAG_C);
    if n {
        // Tras una resta solo se corrige según los flags.
        if c {
            a = a.wrapping_sub(0x60);
        }
        if h {
            a = a.wrapping_sub(0x06);
        }
    } else {
        // Tras una suma se corrige por flags o por dígitos fuera de rango BCD.
        if c || a > 0x99 {
            a = a.wrapping_add(0x60);
            c = true;
        }
        if h || (a & 0x0F) > 0x09 {
            a = a.wrapping_add(0x06);
        }
    }
    regs.a = a;
    regs.set_flags(a == 0, n, false, c);
}

/// `RLCA`: rota A a la izquierda; el bit 7 va a C y al bit 0. Z siempre 0.
pub fn rlca(regs: &mut Registers) {
    let a = regs.a;
    let carry = a & 0x80 != 0;
    regs.a = a.rotate_left(1);
    regs.set_flags(false, false, false, carry);
}

/// `RLA`: rota A a la izquierda a través de C. Z siempre 0.
pub fn rla(regs: &mut Registers) {
    let a = regs.a;
    let old_c = u8::from(regs.flag(FLAG_C));
    regs.a = (a << 1) | old_c;
    regs.set_flags(false, false, false, a & 0x80 != 0);
}

/// `RRCA`: rota A a la derecha; el bit 0 va a C y al bit 7. Z siempre 0.
pub fn rrca(regs: &mut Registers) {
    let a = regs.a;
    regs.a = a.rotate_right(1);
    regs.set_flags(false, false, false, a & 0x01 != 0);
}

/// `RRA`: rota A a la derecha a través de C. Z siempre 0.
pub fn rra(regs: &mut Registers) {
    let a = regs.a;
    let old_c = u8::from(regs.flag(FLAG_C));
    regs.a = (a >> 1) | (old_c << 7);
    regs.set_flags(false, false, false, a & 0x01 != 0);
}

/// `CPL`: invierte A; N=1 y H=1, Z y C intactos.
pub fn cpl(regs: &mut Registers) {
    regs.a = !regs.a;
    regs.set_flag(FLAG_N, true);
    regs.set_flag(FLAG_H, true);
}

/// `SCF`: C=1, N=0, H=0, Z intacto.
pub fn scf(regs: &mut Registers) {
    regs.set_flag(FLAG_N, false);
    regs.set_flag(FLAG_H, false);
    regs.set_flag(FLAG_C, true);
}

/// `CCF`: invierte C, N=0, H=0, Z intacto.
pub fn ccf(regs: &mut Registers) {
    let c = regs.flag(FLAG_C);
    regs.set_flag(FLAG_N, false);
    regs.set_flag(FLAG_H, false);
    regs.set_flag(FLAG_C, !c);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Registros con A y F conocidos (resto en cero).
    fn regs_with(a: u8, f: u8) -> Registers {
        let mut r = Registers::new_boot_rom();
        r.a = a;
        r.set_f(f);
        r
    }

    #[test]
    fn add_sets_half_carry_carry_and_zero() {
        let mut r = regs_with(0x3A, 0);
        add8(&mut r, 0xC6);
        assert_eq!(r.a, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_H | FLAG_C);

        let mut r = regs_with(0x0F, 0);
        add8(&mut r, 0x01);
        assert_eq!(r.a, 0x10);
        assert_eq!(r.f(), FLAG_H);
    }

    #[test]
    fn adc_uses_incoming_carry_for_half_and_full_carry() {
        // 0xE1 + 0x0F + 1 = 0xF1 (H por 1+F+1).
        let mut r = regs_with(0xE1, FLAG_C);
        adc8(&mut r, 0x0F);
        assert_eq!(r.a, 0xF1);
        assert_eq!(r.f(), FLAG_H);

        // 0xFF + 0x00 + 1 = 0x00 con Z, H y C.
        let mut r = regs_with(0xFF, FLAG_C);
        adc8(&mut r, 0x00);
        assert_eq!(r.a, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_H | FLAG_C);
    }

    #[test]
    fn sub_and_cp_report_borrow_in_h_and_c() {
        let mut r = regs_with(0x3E, 0);
        sub8(&mut r, 0x3E);
        assert_eq!(r.a, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_N);

        let mut r = regs_with(0x3E, 0);
        sub8(&mut r, 0x0F);
        assert_eq!(r.a, 0x2F);
        assert_eq!(r.f(), FLAG_N | FLAG_H);

        // CP no modifica A.
        let mut r = regs_with(0x3E, 0);
        cp8(&mut r, 0x40);
        assert_eq!(r.a, 0x3E);
        assert_eq!(r.f(), FLAG_N | FLAG_C);
    }

    #[test]
    fn sbc_uses_incoming_carry_as_borrow() {
        // 0x3B - 0x2A - 1 = 0x10.
        let mut r = regs_with(0x3B, FLAG_C);
        sbc8(&mut r, 0x2A);
        assert_eq!(r.a, 0x10);
        assert_eq!(r.f(), FLAG_N);

        // 0x3B - 0x4F - 1 = 0xEB con H y C.
        let mut r = regs_with(0x3B, FLAG_C);
        sbc8(&mut r, 0x4F);
        assert_eq!(r.a, 0xEB);
        assert_eq!(r.f(), FLAG_N | FLAG_H | FLAG_C);

        // 0x00 - 0x00 - 1: el préstamo solo viene del carry de entrada.
        let mut r = regs_with(0x00, FLAG_C);
        sbc8(&mut r, 0x00);
        assert_eq!(r.a, 0xFF);
        assert_eq!(r.f(), FLAG_N | FLAG_H | FLAG_C);
    }

    #[test]
    fn logic_ops_set_expected_flags() {
        let mut r = regs_with(0x5A, FLAG_C);
        and8(&mut r, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_H);

        let mut r = regs_with(0xFF, FLAG_C);
        xor8(&mut r, 0xFF);
        assert_eq!(r.a, 0);
        assert_eq!(r.f(), FLAG_Z);

        let mut r = regs_with(0x00, FLAG_N | FLAG_H | FLAG_C);
        or8(&mut r, 0x03);
        assert_eq!(r.a, 0x03);
        assert_eq!(r.f(), 0);
    }

    #[test]
    fn inc_dec_preserve_carry() {
        let mut r = regs_with(0, FLAG_C);
        let v = inc8(&mut r, 0xFF);
        assert_eq!(v, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_H | FLAG_C);

        let mut r = regs_with(0, FLAG_C);
        let v = dec8(&mut r, 0x10);
        assert_eq!(v, 0x0F);
        assert_eq!(r.f(), FLAG_N | FLAG_H | FLAG_C);

        let mut r = regs_with(0, 0);
        let v = dec8(&mut r, 0x01);
        assert_eq!(v, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_N);
    }

    #[test]
    fn add_hl_uses_bits_11_and_15_and_keeps_zero() {
        let mut r = regs_with(0, FLAG_Z | FLAG_N);
        r.set_hl(0x8A23);
        add16_hl(&mut r, 0x0605);
        assert_eq!(r.hl(), 0x9028);
        assert_eq!(r.f(), FLAG_Z | FLAG_H);

        let mut r = regs_with(0, 0);
        r.set_hl(0x8A23);
        add16_hl(&mut r, 0x8A23);
        assert_eq!(r.hl(), 0x1446);
        assert_eq!(r.f(), FLAG_H | FLAG_C);
    }

    #[test]
    fn sp_plus_e8_flags_come_from_low_byte() {
        // SP=0xFFF8, e8=+2 -> 0xFFFA sin acarreos.
        let mut r = regs_with(0, FLAG_Z | FLAG_N);
        r.sp = 0xFFF8;
        assert_eq!(sp_plus_e8(&mut r, 0x02), 0xFFFA);
        assert_eq!(r.f(), 0);

        // e8=-1 (0xFF) sobre SP=0x0001: H y C salen del byte bajo aunque sea resta.
        let mut r = regs_with(0, 0);
        r.sp = 0x0001;
        assert_eq!(sp_plus_e8(&mut r, 0xFF), 0x0000);
        assert_eq!(r.f(), FLAG_H | FLAG_C);

        // e8=-128 sobre SP=0x0000: sin acarreos y resultado 0xFF80.
        let mut r = regs_with(0, 0);
        r.sp = 0x0000;
        assert_eq!(sp_plus_e8(&mut r, 0x80), 0xFF80);
        assert_eq!(r.f(), 0);
    }

    #[test]
    fn daa_after_addition_and_subtraction() {
        // 0x45 + 0x38 = 0x7D -> DAA -> 0x83 (BCD 45 + 38 = 83).
        let mut r = regs_with(0x45, 0);
        add8(&mut r, 0x38);
        daa(&mut r);
        assert_eq!(r.a, 0x83);
        assert_eq!(r.f(), 0);

        // 0x99 + 0x01 = 0x9A -> DAA -> 0x00 con Z y C.
        let mut r = regs_with(0x99, 0);
        add8(&mut r, 0x01);
        daa(&mut r);
        assert_eq!(r.a, 0x00);
        assert_eq!(r.f(), FLAG_Z | FLAG_C);

        // 0x83 - 0x38 = 0x4B -> DAA -> 0x45 (BCD 83 - 38 = 45), N se conserva.
        let mut r = regs_with(0x83, 0);
        sub8(&mut r, 0x38);
        daa(&mut r);
        assert_eq!(r.a, 0x45);
        assert_eq!(r.f(), FLAG_N);

        // 0x10 - 0x20 -> DAA -> 0x90 con préstamo (C=1).
        let mut r = regs_with(0x10, 0);
        sub8(&mut r, 0x20);
        daa(&mut r);
        assert_eq!(r.a, 0x90);
        assert_eq!(r.f(), FLAG_N | FLAG_C);
    }

    #[test]
    fn accumulator_rotations_always_clear_zero() {
        let mut r = regs_with(0x80, FLAG_Z);
        rlca(&mut r);
        assert_eq!(r.a, 0x01);
        assert_eq!(r.f(), FLAG_C);

        let mut r = regs_with(0x80, 0);
        rla(&mut r);
        assert_eq!(r.a, 0x00);
        assert_eq!(r.f(), FLAG_C);

        let mut r = regs_with(0x01, 0);
        rrca(&mut r);
        assert_eq!(r.a, 0x80);
        assert_eq!(r.f(), FLAG_C);

        let mut r = regs_with(0x01, FLAG_C);
        rra(&mut r);
        assert_eq!(r.a, 0x80);
        assert_eq!(r.f(), FLAG_C);
    }

    #[test]
    fn cpl_scf_ccf_flags() {
        let mut r = regs_with(0x35, FLAG_Z | FLAG_C);
        cpl(&mut r);
        assert_eq!(r.a, 0xCA);
        assert_eq!(r.f(), FLAG_Z | FLAG_N | FLAG_H | FLAG_C);

        scf(&mut r);
        assert_eq!(r.f(), FLAG_Z | FLAG_C);

        ccf(&mut r);
        assert_eq!(r.f(), FLAG_Z);
    }

    #[test]
    fn low_nibble_of_f_is_always_zero() {
        let mut r = regs_with(0, 0);
        r.set_af(0x12FF);
        assert_eq!(r.f(), 0xF0);
        r.set_f(0x0F);
        assert_eq!(r.f(), 0x00);
    }
}
