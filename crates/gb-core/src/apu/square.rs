//! Canales de onda cuadrada (CH1 con sweep y CH2 sin sweep).

/// Tabla de ciclos de trabajo (duty cycle) de 8 pasos para los canales cuadrados.
const DUTY_TABLE: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1], // 12.5%
    [1, 0, 0, 0, 0, 0, 0, 1], // 25%
    [1, 0, 0, 0, 0, 1, 1, 1], // 50%
    [0, 1, 1, 1, 1, 1, 1, 0], // 75%
];

/// Canal generador de pulso cuadrado con ciclo de trabajo, envolvente, longitud y sweep opcional.
#[derive(Debug, Clone, Default)]
pub struct SquareChannel {
    /// Indica si esta instancia dispone de unidad de barrido de frecuencia (CH1).
    pub has_sweep: bool,
    /// Indica si el canal está activo actualmente.
    pub enabled: bool,
    /// Indica si el DAC del canal está encendido (`(NRx2 & 0xF8) != 0`).
    pub dac_enabled: bool,

    // Registros de configuración
    sweep_period: u8,
    sweep_negate: bool,
    sweep_shift: u8,
    duty: u8,
    initial_volume: u8,
    env_add: bool,
    env_period: u8,
    frequency: u16,
    pub length_enabled: bool,

    // Contadores internos
    freq_timer: u32,
    duty_pos: usize,
    pub length_counter: u16,
    volume: u8,
    env_timer: u8,

    // Unidad de sweep (solo CH1)
    sweep_enabled: bool,
    sweep_timer: u8,
    sweep_shadow_freq: u16,
    sweep_negate_used: bool,
}

impl SquareChannel {
    /// Crea un canal cuadrado indicando si soporta sweep.
    #[must_use]
    pub fn new(has_sweep: bool) -> Self {
        Self {
            has_sweep,
            ..Self::default()
        }
    }

    /// Reinicia los registros del canal al apagar la APU (`NR52` bit 7 = 0).
    /// En DMG se conserva `length_counter`.
    pub fn power_off(&mut self) {
        self.enabled = false;
        self.dac_enabled = false;
        self.sweep_period = 0;
        self.sweep_negate = false;
        self.sweep_shift = 0;
        self.duty = 0;
        self.initial_volume = 0;
        self.env_add = false;
        self.env_period = 0;
        self.frequency = 0;
        self.length_enabled = false;
        self.freq_timer = 0;
        self.duty_pos = 0;
        self.volume = 0;
        self.env_timer = 0;
        self.sweep_enabled = false;
        self.sweep_timer = 0;
        self.sweep_shadow_freq = 0;
        self.sweep_negate_used = false;
    }

    /// Avanza el temporizador de frecuencia del canal `t_cycles` ciclos.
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
            self.duty_pos = (self.duty_pos + 1) & 7;
        }
    }

    /// Devuelve la salida digital actual del canal (`0..=15`), o `0` si está apagado.
    #[must_use]
    pub fn sample(&self) -> u8 {
        if !self.enabled || !self.dac_enabled {
            return 0;
        }
        if DUTY_TABLE[usize::from(self.duty & 0x03)][self.duty_pos] == 1 {
            self.volume
        } else {
            0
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

    /// Avanza la unidad de barrido de frecuencia (128 Hz, solo CH1).
    pub fn clock_sweep(&mut self) {
        if !self.has_sweep {
            return;
        }
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            self.sweep_timer = if self.sweep_period == 0 {
                8
            } else {
                self.sweep_period
            };
            if self.sweep_enabled && self.sweep_period != 0 {
                let new_freq = self.calculate_sweep_freq();
                if new_freq <= 2047 && self.sweep_shift != 0 {
                    self.frequency = new_freq;
                    self.sweep_shadow_freq = new_freq;
                    // Segunda comprobación de desbordamiento sin guardar el resultado.
                    let _ = self.calculate_sweep_freq();
                }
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

    /// Lee NR10 (CH1) o `0xFF` (CH2).
    #[must_use]
    pub fn read_nrx0(&self) -> u8 {
        if !self.has_sweep {
            return 0xFF;
        }
        0x80 | ((self.sweep_period & 0x07) << 4)
            | if self.sweep_negate { 0x08 } else { 0 }
            | (self.sweep_shift & 0x07)
    }

    /// Lee NR11 / NR21 (solo los 2 bits altos de duty son legibles).
    #[must_use]
    pub fn read_nrx1(&self) -> u8 {
        (self.duty << 6) | 0x3F
    }

    /// Lee NR12 / NR22.
    #[must_use]
    pub fn read_nrx2(&self) -> u8 {
        (self.initial_volume << 4) | if self.env_add { 0x08 } else { 0 } | (self.env_period & 0x07)
    }

    /// Lee NR14 / NR24 (solo el bit 6 de longitud habilitada es legible).
    #[must_use]
    pub fn read_nrx4(&self) -> u8 {
        if self.length_enabled {
            0xFF
        } else {
            0xBF
        }
    }

    /// Escribe NR10 (CH1).
    pub fn write_nrx0(&mut self, val: u8) {
        if !self.has_sweep {
            return;
        }
        let new_negate = (val & 0x08) != 0;
        // En DMG, pasar de modo resta a suma tras haber calculado en negativo apaga CH1.
        if self.sweep_negate && !new_negate && self.sweep_negate_used {
            self.enabled = false;
        }
        self.sweep_period = (val >> 4) & 0x07;
        self.sweep_negate = new_negate;
        self.sweep_shift = val & 0x07;
    }

    /// Escribe NR11 / NR21 (duty y carga de longitud).
    pub fn write_nrx1(&mut self, val: u8, apu_enabled: bool) {
        if apu_enabled {
            self.duty = (val >> 6) & 0x03;
        }
        self.length_counter = 64 - u16::from(val & 0x3F);
    }

    /// Escribe NR12 / NR22 (envolvente y DAC).
    pub fn write_nrx2(&mut self, val: u8) {
        self.initial_volume = (val >> 4) & 0x0F;
        self.env_add = (val & 0x08) != 0;
        self.env_period = val & 0x07;
        self.dac_enabled = (val & 0xF8) != 0;
        if !self.dac_enabled {
            self.enabled = false;
        }
    }

    /// Escribe NR13 / NR23 (8 bits bajos de frecuencia).
    pub fn write_nrx3(&mut self, val: u8) {
        self.frequency = (self.frequency & 0x0700) | u16::from(val);
    }

    /// Escribe NR14 / NR24 (trigger, habilitación de longitud y 3 bits altos de frecuencia).
    pub fn write_nrx4(&mut self, val: u8, next_step_clocks_length: bool) {
        let was_length_enabled = self.length_enabled;
        self.length_enabled = (val & 0x40) != 0;
        self.frequency = (self.frequency & 0x00FF) | (u16::from(val & 0x07) << 8);

        // Reloj extra de longitud si se habilita fuera de un paso que ya la decrementa.
        if !was_length_enabled && self.length_enabled && !next_step_clocks_length {
            self.clock_length();
        }

        if (val & 0x80) != 0 {
            self.trigger(next_step_clocks_length);
        }
    }

    /// Dispara el canal (bit 7 de NRx4).
    fn trigger(&mut self, next_step_clocks_length: bool) {
        self.enabled = self.dac_enabled;
        if self.length_counter == 0 {
            self.length_counter = 64;
            if self.length_enabled && !next_step_clocks_length {
                self.length_counter -= 1;
            }
        }
        self.freq_timer = self.period_t_cycles();
        self.volume = self.initial_volume;
        self.env_timer = if self.env_period == 0 {
            8
        } else {
            self.env_period
        };

        if self.has_sweep {
            self.sweep_shadow_freq = self.frequency;
            self.sweep_timer = if self.sweep_period == 0 {
                8
            } else {
                self.sweep_period
            };
            self.sweep_enabled = self.sweep_period != 0 || self.sweep_shift != 0;
            self.sweep_negate_used = false;
            if self.sweep_shift != 0 {
                let _ = self.calculate_sweep_freq();
            }
        }
    }

    /// Calcula la nueva frecuencia del sweep y apaga el canal si supera 2047.
    fn calculate_sweep_freq(&mut self) -> u16 {
        let delta = self.sweep_shadow_freq >> self.sweep_shift;
        let new_freq = if self.sweep_negate {
            self.sweep_negate_used = true;
            self.sweep_shadow_freq.wrapping_sub(delta)
        } else {
            self.sweep_shadow_freq + delta
        };
        if new_freq > 2047 {
            self.enabled = false;
        }
        new_freq
    }

    #[inline]
    fn period_t_cycles(&self) -> u32 {
        (2048 - u32::from(self.frequency)) * 4
    }
}
