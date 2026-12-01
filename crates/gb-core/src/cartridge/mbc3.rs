//! Mapper MBC3 (hasta 2 MiB de ROM, 32 KiB de RAM y reloj en tiempo real RTC con latch).

use crate::cartridge::Clock;

/// Tamaño de cada banco de ROM conmutable en Game Boy (16 KiB).
const ROM_BANK_SIZE: usize = 16 * 1024;

/// Tamaño de cada banco de RAM externa en Game Boy (8 KiB).
const RAM_BANK_SIZE: usize = 8 * 1024;

/// Tamaño del bloque RTC estándar (BGB/SameBoy) al final de un archivo `.sav`.
pub const MBC3_RTC_SAVE_SIZE: usize = 48;

/// Tamaño alternativo del bloque RTC con timestamp de 32 bits.
const MBC3_RTC_SAVE_SIZE_32: usize = 44;

/// Registros de tiempo del RTC de MBC3 (segundos, minutos, horas, días 9 bits, halt y carry).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RtcState {
    pub seconds: u8,
    pub minutes: u8,
    pub hours: u8,
    pub days: u16,
    pub halt: bool,
    pub day_carry: bool,
}

impl RtcState {
    /// Avanza el reloj un número determinado de segundos respetando el flag `halt`.
    fn advance_secs(&mut self, elapsed: u64) {
        if self.halt || elapsed == 0 {
            return;
        }
        let total_secs = u64::from(self.seconds)
            + u64::from(self.minutes) * 60
            + u64::from(self.hours) * 3_600
            + u64::from(self.days) * 86_400
            + elapsed;

        self.seconds = (total_secs % 60) as u8;
        let total_mins = total_secs / 60;
        self.minutes = (total_mins % 60) as u8;
        let total_hours = total_mins / 60;
        self.hours = (total_hours % 24) as u8;
        let total_days = total_hours / 24;
        if total_days >= 512 {
            self.day_carry = true;
        }
        self.days = (total_days % 512) as u16;
    }

    /// Devuelve el byte correspondiente al registro `0x08..=0x0C`.
    #[must_use]
    const fn read_reg(self, reg: u8) -> u8 {
        match reg {
            0x08 => self.seconds,
            0x09 => self.minutes,
            0x0A => self.hours,
            0x0B => (self.days & 0xFF) as u8,
            0x0C => {
                let day_msb = ((self.days >> 8) & 0x01) as u8;
                let halt_bit = if self.halt { 0x40 } else { 0 };
                let carry_bit = if self.day_carry { 0x80 } else { 0 };
                carry_bit | halt_bit | day_msb
            }
            _ => 0xFF,
        }
    }

    /// Escribe un byte en el registro `0x08..=0x0C`.
    fn write_reg(&mut self, reg: u8, val: u8) {
        match reg {
            0x08 => self.seconds = val & 0x3F,
            0x09 => self.minutes = val & 0x3F,
            0x0A => self.hours = val & 0x1F,
            0x0B => self.days = (self.days & 0x0100) | u16::from(val),
            0x0C => {
                self.days = (self.days & 0x00FF) | (u16::from(val & 0x01) << 8);
                self.halt = (val & 0x40) != 0;
                self.day_carry = (val & 0x80) != 0;
            }
            _ => {}
        }
    }

    /// Serializa los 5 registros como 5 enteros `u32` little-endian (20 bytes).
    fn write_to_slice(self, out: &mut Vec<u8>) {
        for reg in 0x08..=0x0C {
            out.extend_from_slice(&u32::from(self.read_reg(reg)).to_le_bytes());
        }
    }

    /// Deserializa 5 enteros `u32` little-endian (20 bytes).
    fn from_slice(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 20 {
            return None;
        }
        let mut state = Self::default();
        for (i, reg) in (0x08..=0x0C).enumerate() {
            let chunk: [u8; 4] = bytes[i * 4..(i + 1) * 4].try_into().ok()?;
            let val = u32::from_le_bytes(chunk) as u8;
            state.write_reg(reg, val);
        }
        Some(state)
    }
}

/// Estado de registros de bancos y reloj RTC de MBC3.
pub struct Mbc3 {
    pub ram_and_rtc_enabled: bool,
    pub rom_bank: u8,
    pub ram_bank_or_rtc_reg: u8,
    pub has_timer: bool,
    pub clock: Option<Box<dyn Clock>>,
    pub rtc_live: RtcState,
    pub rtc_latched: RtcState,
    pub last_unix_secs: u64,
    pub latch_armed: bool,
}

impl Mbc3 {
    /// Crea el controlador MBC3 en su estado inicial (banco ROM 1, RAM/RTC deshabilitados).
    #[must_use]
    pub fn new(has_timer: bool, clock: Option<Box<dyn Clock>>) -> Self {
        let last_unix_secs = clock.as_ref().map_or(0, |c| c.now_unix_secs());
        Self {
            ram_and_rtc_enabled: false,
            rom_bank: 1,
            ram_bank_or_rtc_reg: 0,
            has_timer,
            clock,
            rtc_live: RtcState::default(),
            rtc_latched: RtcState::default(),
            last_unix_secs,
            latch_armed: false,
        }
    }

    /// Sincroniza `rtc_live` con el reloj inyectado hasta el instante actual.
    pub fn sync_rtc(&mut self) {
        if !self.has_timer {
            return;
        }
        let Some(clock) = &self.clock else {
            return;
        };
        let now = clock.now_unix_secs();
        let elapsed = now.saturating_sub(self.last_unix_secs);
        self.last_unix_secs = now;
        self.rtc_live.advance_secs(elapsed);
    }

    /// Lee de ROM (`0x0000..=0x7FFF`), RAM externa (`0xA000..=0xBFFF`) o registro RTC latched.
    #[must_use]
    pub fn read(&self, addr: u16, rom: &[u8], ram: &[u8]) -> u8 {
        let total_rom_banks = (rom.len() / ROM_BANK_SIZE).max(1);
        match addr {
            0x0000..=0x3FFF => rom.get(usize::from(addr)).copied().unwrap_or(0xFF),
            0x4000..=0x7FFF => {
                let bank = usize::from(self.rom_bank.max(1)) % total_rom_banks;
                let offset = bank * ROM_BANK_SIZE + usize::from(addr - 0x4000);
                rom.get(offset).copied().unwrap_or(0xFF)
            }
            0xA000..=0xBFFF => {
                if !self.ram_and_rtc_enabled {
                    return 0xFF;
                }
                match self.ram_bank_or_rtc_reg {
                    0x00..=0x03 => {
                        if ram.is_empty() {
                            return 0xFF;
                        }
                        let offset = (usize::from(self.ram_bank_or_rtc_reg) * RAM_BANK_SIZE
                            + usize::from(addr - 0xA000))
                            % ram.len();
                        ram.get(offset).copied().unwrap_or(0xFF)
                    }
                    0x08..=0x0C if self.has_timer => {
                        self.rtc_latched.read_reg(self.ram_bank_or_rtc_reg)
                    }
                    _ => 0xFF,
                }
            }
            _ => 0xFF,
        }
    }

    /// Escribe en registros de control (`0x0000..=0x7FFF`), RAM externa o registros RTC.
    /// Devuelve `true` si se modificó la RAM externa o un registro RTC.
    pub fn write(&mut self, addr: u16, val: u8, ram: &mut [u8]) -> bool {
        match addr {
            0x0000..=0x1FFF => {
                self.ram_and_rtc_enabled = (val & 0x0F) == 0x0A;
                false
            }
            0x2000..=0x3FFF => {
                let bank = val & 0x7F;
                self.rom_bank = if bank == 0 { 1 } else { bank };
                false
            }
            0x4000..=0x5FFF => {
                self.ram_bank_or_rtc_reg = val;
                false
            }
            // Secuencia de latch: escribir 0x00 seguido de 0x01 congela el RTC actual.
            0x6000..=0x7FFF => {
                if val == 0x00 {
                    self.latch_armed = true;
                } else if val == 0x01 && self.latch_armed {
                    self.sync_rtc();
                    self.rtc_latched = self.rtc_live;
                    self.latch_armed = false;
                } else {
                    self.latch_armed = false;
                }
                false
            }
            0xA000..=0xBFFF => {
                if !self.ram_and_rtc_enabled {
                    return false;
                }
                match self.ram_bank_or_rtc_reg {
                    0x00..=0x03 => {
                        if ram.is_empty() {
                            return false;
                        }
                        let offset = (usize::from(self.ram_bank_or_rtc_reg) * RAM_BANK_SIZE
                            + usize::from(addr - 0xA000))
                            % ram.len();
                        if let Some(slot) = ram.get_mut(offset) {
                            *slot = val;
                            return true;
                        }
                        false
                    }
                    0x08..=0x0C if self.has_timer => {
                        self.sync_rtc();
                        self.rtc_live.write_reg(self.ram_bank_or_rtc_reg, val);
                        self.rtc_latched = self.rtc_live;
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Añade al buffer `.sav` el bloque RTC estándar de 48 bytes (si el cartucho tiene timer).
    pub fn append_rtc_save_data(&self, out: &mut Vec<u8>) {
        if !self.has_timer {
            return;
        }
        let mut live = self.rtc_live;
        let mut ts = self.last_unix_secs;
        if let Some(clock) = &self.clock {
            let now = clock.now_unix_secs();
            live.advance_secs(now.saturating_sub(ts));
            ts = now;
        }
        live.write_to_slice(out);
        self.rtc_latched.write_to_slice(out);
        out.extend_from_slice(&ts.to_le_bytes());
    }

    /// Restaura el estado del RTC desde el bloque final de un `.sav` (48 o 44 bytes).
    pub fn load_rtc_save_data(&mut self, footer: &[u8]) -> bool {
        if !self.has_timer {
            return footer.is_empty();
        }
        if footer.is_empty() {
            return true;
        }
        if footer.len() != MBC3_RTC_SAVE_SIZE && footer.len() != MBC3_RTC_SAVE_SIZE_32 {
            return false;
        }
        let Some(live) = RtcState::from_slice(&footer[0..20]) else {
            return false;
        };
        let Some(latched) = RtcState::from_slice(&footer[20..40]) else {
            return false;
        };
        let saved_ts = if footer.len() == MBC3_RTC_SAVE_SIZE {
            let Ok(arr) = <[u8; 8]>::try_from(&footer[40..48]) else {
                return false;
            };
            u64::from_le_bytes(arr)
        } else {
            let Ok(arr) = <[u8; 4]>::try_from(&footer[40..44]) else {
                return false;
            };
            u64::from(u32::from_le_bytes(arr))
        };

        self.rtc_live = live;
        self.rtc_latched = latched;
        if let Some(clock) = &self.clock {
            let now = clock.now_unix_secs();
            self.rtc_live.advance_secs(now.saturating_sub(saved_ts));
            self.last_unix_secs = now;
        } else {
            self.last_unix_secs = saved_ts;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct FakeClock(Rc<Cell<u64>>);

    impl Clock for FakeClock {
        fn now_unix_secs(&self) -> u64 {
            self.0.get()
        }
    }

    fn banked_rom(num_banks: usize) -> Vec<u8> {
        let mut rom = vec![0u8; num_banks * ROM_BANK_SIZE];
        for bank in 0..num_banks {
            rom[bank * ROM_BANK_SIZE] = bank as u8;
        }
        rom
    }

    #[test]
    fn rom_and_ram_banking() {
        let rom = banked_rom(128);
        let mut ram = vec![0u8; 32 * 1024];
        let mut mbc = Mbc3::new(false, None);

        // Banco 0 en 0x2000 se remapea a 1.
        mbc.write(0x2000, 0x00, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 1);

        mbc.write(0x2000, 0x7F, &mut ram);
        assert_eq!(mbc.read(0x4000, &rom, &ram), 0x7F);

        mbc.write(0x0000, 0x0A, &mut ram);
        for bank in 0u8..4 {
            mbc.write(0x4000, bank, &mut ram);
            assert!(mbc.write(0xA000, 0x30 + bank, &mut ram));
        }
        for bank in 0u8..4 {
            mbc.write(0x4000, bank, &mut ram);
            assert_eq!(mbc.read(0xA000, &rom, &ram), 0x30 + bank);
        }
    }

    #[test]
    fn rtc_advances_latches_halts_and_persists() {
        let now = Rc::new(Cell::new(1_000));
        let rom = banked_rom(4);
        let mut ram = vec![0u8; 8 * 1024];
        let mut mbc = Mbc3::new(true, Some(Box::new(FakeClock(Rc::clone(&now)))));

        mbc.write(0x0000, 0x0A, &mut ram);
        // Avanza 1 día + 2 horas + 3 minutos + 4 segundos = 93_784 s.
        now.set(1_000 + 93_784);

        // Latch: 0x00 seguido de 0x01.
        mbc.write(0x6000, 0x00, &mut ram);
        mbc.write(0x6000, 0x01, &mut ram);

        mbc.write(0x4000, 0x08, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 4);
        mbc.write(0x4000, 0x09, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 3);
        mbc.write(0x4000, 0x0A, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 2);
        mbc.write(0x4000, 0x0B, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 1);

        // Activar halt en registro 0x0C: el tiempo posterior no debe avanzar el reloj.
        mbc.write(0x4000, 0x0C, &mut ram);
        mbc.write(0xA000, 0x40, &mut ram);
        now.set(1_000 + 93_784 + 500);
        mbc.write(0x6000, 0x00, &mut ram);
        mbc.write(0x6000, 0x01, &mut ram);
        mbc.write(0x4000, 0x08, &mut ram);
        assert_eq!(mbc.read(0xA000, &rom, &ram), 4);

        // Exportar y recargar en otro MBC3 con el reloj aún más adelantado (pero halted).
        let mut saved = ram.clone();
        mbc.append_rtc_save_data(&mut saved);
        assert_eq!(saved.len(), ram.len() + MBC3_RTC_SAVE_SIZE);

        let now2 = Rc::new(Cell::new(500_000));
        let mut mbc2 = Mbc3::new(true, Some(Box::new(FakeClock(Rc::clone(&now2)))));
        assert!(mbc2.load_rtc_save_data(&saved[ram.len()..]));
        mbc2.write(0x0000, 0x0A, &mut ram);
        mbc2.write(0x4000, 0x08, &mut ram);
        assert_eq!(mbc2.read(0xA000, &rom, &ram), 4);
    }
}
