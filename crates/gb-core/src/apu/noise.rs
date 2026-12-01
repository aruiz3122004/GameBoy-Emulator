//! Canal de ruido blanco (CH4) basado en registro de desplazamiento LFSR de 15/7 bits.

/// Divisores base en T-cycles según los 3 bits bajos de `NR43`.
const DIVISORS: [u32; 8] = [8, 16, 32, 48, 64, 80, 96, 112];

/// Canal generador de ruido para efectos de percusión y explosiones.
#[derive(Debug, Clone)]
pub struct NoiseChannel {
    /// Registro de desplazamiento LFSR de 15 bits.
    pub lfsr: u16,
    /// Indica si el canal está activo actualmente.
    pub enabled: bool,
    /// Indica si el DAC de CH4 está encendido (`(NR42 & 0xF8) != 0`).
    pub dac_enabled: bool,

    // Registros de configuración
    initial_volume: u8,
    env_add: bool,
    env_period: u8,
    clock_shift: u8,
    width_7bit: bool,
    divisor_code: u8,
    pub length_enabled: bool,

    // Contadores internos
    freq_timer: u32,
    pub length_counter: u16,
    volume: u8,
    env_timer: u8,
}

impl Default for NoiseChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseChannel {
    /// Crea el canal de ruido con el LFSR inicializado.
    #[must_use]
    pub fn new() -> Self {
        Self {
            lfsr: 0x7FFF,
            enabled: false,
            dac_enabled: false,
            initial_volume: 0,
            env_add: false,
            env_period: 0,
            clock_shift: 0,
            width_7bit: false,
            divisor_code: 0,
            length_enabled: false,
            freq_timer: 0,
            length_counter: 0,
            volume: 0,
            env_timer: 0,
        }
    }

    /// Reinicia los registros del canal al apagar la APU (`NR52` bit 7 = 0).
    /// En DMG se conserva `length_counter`.
    pub fn power_off(&mut self) {
        self.enabled = false;
        self.dac_enabled = false;
        self.initial_volume = 0;
        self.env_add = false;
        self.env_period = 0;
        self.clock_shift = 0;
        self.width_7bit = false;
        self.divisor_code = 0;
        self.length_enabled = false;
        self.freq_timer = 0;
        self.volume = 0;
        self.env_timer = 0;
        self.lfsr = 0x7FFF;
    }

    /// Avanza el temporizador y el LFSR `t_cycles` ciclos.
    pub fn tick(&mut self, t_cycles: u32) {
        if !self.enabled {
            return;
        }
        let mut remaining = t_cycles;
        while remaining > 0 {
            if self.freq_timer > remaining {
                self.freq_timer -= remaining;
                break;
            }
            remaining -= self.freq_timer;
            self.freq_timer = self.period_t_cycles();
            self.step_lfsr();
        }
    }

    /// Devuelve la salida digital actual del canal (`0..=15`), o `0` si está apagado.
    /// El bit 0 invertido del LFSR determina si la salida es `volume` o `0`.
    #[must_use]
    pub const fn sample(&self) -> u8 {
        if !self.enabled || !self.dac_enabled || (self.lfsr & 1) != 0 {
            0
        } else {
            self.volume
        }
    }

    /// Avanza el contador de longitud (256 Hz). Desactiva el canal al llegar a 0.
    pub fn clock_length(&mut self) {
        if self.length_enabled && self.length_counter > 0 {
            self.length_counter -= 1;
            if self.length_counter == 0 {
                self.enabled = false;
            }
        }
    }

    /// Avanza la envolvente de volumen (64 Hz).
    pub fn clock_envelope(&mut self) {
        if self.env_period == 0 {
            return;
        }
        if self.env_timer > 0 {
            self.env_timer -= 1;
        }
        if self.env_timer == 0 {
            self.env_timer = self.env_period;
            if self.env_add && self.volume < 15 {
                self.volume += 1;
            } else if !self.env_add && self.volume > 0 {
                self.volume -= 1;
            }
        }
    }

    /// Lee `NR42` (`0xFF21`).
    #[must_use]
    pub const fn read_nr42(&self) -> u8 {
        (self.initial_volume << 4) | if self.env_add { 0x08 } else { 0 } | (self.env_period & 0x07)
    }

    /// Lee `NR43` (`0xFF22`).
    #[must_use]
    pub const fn read_nr43(&self) -> u8 {
        (self.clock_shift << 4)
            | if self.width_7bit { 0x08 } else { 0 }
            | (self.divisor_code & 0x07)
    }

    /// Lee `NR44` (`0xFF23`).
    #[must_use]
    pub const fn read_nr44(&self) -> u8 {
        if self.length_enabled {
            0xFF
        } else {
            0xBF
        }
    }

    /// Escribe `NR41` (`0xFF20`): duración inicial (64 - (val & 0x3F)).
    pub fn write_nr41(&mut self, val: u8) {
        self.length_counter = 64 - u16::from(val & 0x3F);
    }

    /// Escribe `NR42` (`0xFF21`): envolvente y DAC.
    pub fn write_nr42(&mut self, val: u8) {
        self.initial_volume = (val >> 4) & 0x0F;
        self.env_add = (val & 0x08) != 0;
        self.env_period = val & 0x07;
        self.dac_enabled = (val & 0xF8) != 0;
        if !self.dac_enabled {
            self.enabled = false;
        }
    }

    /// Escribe `NR43` (`0xFF22`): frecuencia y modo del LFSR.
    pub fn write_nr43(&mut self, val: u8) {
        self.clock_shift = (val >> 4) & 0x0F;
        self.width_7bit = (val & 0x08) != 0;
        self.divisor_code = val & 0x07;
    }

    /// Escribe `NR44` (`0xFF23`): trigger y habilitación de longitud.
    pub fn write_nr44(&mut self, val: u8, next_step_clocks_length: bool) {
        let was_length_enabled = self.length_enabled;
        self.length_enabled = (val & 0x40) != 0;

        if !was_length_enabled && self.length_enabled && !next_step_clocks_length {
            self.clock_length();
        }

        if (val & 0x80) != 0 {
            self.trigger(next_step_clocks_length);
        }
    }

    /// Dispara el canal de ruido (bit 7 de `NR44`).
    fn trigger(&mut self, next_step_clocks_length: bool) {
        self.enabled = self.dac_enabled;
        if self.length_counter == 0 {
            self.length_counter = 64;
            if self.length_enabled && !next_step_clocks_length {
                self.length_counter -= 1;
            }
        }
        self.lfsr = 0x7FFF;
        self.freq_timer = self.period_t_cycles();
        self.volume = self.initial_volume;
        self.env_timer = if self.env_period == 0 {
            8
        } else {
            self.env_period
        };
    }

    /// Avanza un paso el registro de desplazamiento LFSR de 15 bits (o 7 bits si `width_7bit`).
    fn step_lfsr(&mut self) {
        let xor_bit = (self.lfsr & 1) ^ ((self.lfsr >> 1) & 1);
        self.lfsr = (self.lfsr >> 1) | (xor_bit << 14);
        if self.width_7bit {
            self.lfsr = (self.lfsr & !(1 << 6)) | (xor_bit << 6);
        }
    }

    #[inline]
    fn period_t_cycles(&self) -> u32 {
        DIVISORS[usize::from(self.divisor_code & 0x07)] << self.clock_shift
    }
}
