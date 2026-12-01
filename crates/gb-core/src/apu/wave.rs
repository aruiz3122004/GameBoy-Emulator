//! Canal de onda personalizada (CH3) con Wave RAM de 16 bytes (32 muestras de 4 bits).

/// Canal reproductor de formas de onda almacenadas en `0xFF30..=0xFF3F`.
#[derive(Debug, Clone, Default)]
pub struct WaveChannel {
    /// Memoria de tabla de ondas (32 muestras de 4 bits empaquetadas en 16 bytes).
    pub wave_ram: [u8; 16],
    /// Indica si el canal está activo actualmente.
    pub enabled: bool,
    /// Indica si el DAC de CH3 está encendido (`NR30` bit 7).
    pub dac_enabled: bool,

    // Registros de configuración
    output_level: u8,
    frequency: u16,
    pub length_enabled: bool,

    // Contadores internos
    freq_timer: u32,
    wave_pos: usize,
    pub length_counter: u16,
}

impl WaveChannel {
    /// Crea el canal wave con su RAM puesta a cero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reinicia los registros del canal al apagar la APU (`NR52` bit 7 = 0).
    /// En DMG se conservan tanto `wave_ram` como `length_counter`.
    pub fn power_off(&mut self) {
        self.enabled = false;
        self.dac_enabled = false;
        self.output_level = 0;
        self.frequency = 0;
        self.length_enabled = false;
        self.freq_timer = 0;
        self.wave_pos = 0;
    }

    /// Avanza el temporizador de lectura de la tabla de ondas `t_cycles` ciclos.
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
            self.wave_pos = (self.wave_pos + 1) & 31;
        }
    }

    /// Devuelve la muestra actual (`0..=15`) escalada según `NR32`, o `0` si está apagado.
    #[must_use]
    pub fn sample(&self) -> u8 {
        if !self.enabled || !self.dac_enabled {
            return 0;
        }
        let byte = self.wave_ram[self.wave_pos / 2];
        let nibble = if self.wave_pos.is_multiple_of(2) {
            byte >> 4
        } else {
            byte & 0x0F
        };
        match self.output_level & 0x03 {
            0 => 0,
            1 => nibble,
            2 => nibble >> 1,
            _ => nibble >> 2,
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

    /// Lee `NR30` (`0xFF1A`).
    #[must_use]
    pub const fn read_nr30(&self) -> u8 {
        if self.dac_enabled {
            0xFF
        } else {
            0x7F
        }
    }

    /// Lee `NR32` (`0xFF1C`).
    #[must_use]
    pub const fn read_nr32(&self) -> u8 {
        0x9F | ((self.output_level & 0x03) << 5)
    }

    /// Lee `NR34` (`0xFF1E`).
    #[must_use]
    pub const fn read_nr34(&self) -> u8 {
        if self.length_enabled {
            0xFF
        } else {
            0xBF
        }
    }

    /// Escribe `NR30` (`0xFF1A`): encendido del DAC.
    pub fn write_nr30(&mut self, val: u8) {
        self.dac_enabled = (val & 0x80) != 0;
        if !self.dac_enabled {
            self.enabled = false;
        }
    }

    /// Escribe `NR31` (`0xFF1B`): carga de duración (256 - val).
    pub fn write_nr31(&mut self, val: u8) {
        self.length_counter = 256 - u16::from(val);
    }

    /// Escribe `NR32` (`0xFF1C`): nivel de salida.
    pub fn write_nr32(&mut self, val: u8) {
        self.output_level = (val >> 5) & 0x03;
    }

    /// Escribe `NR33` (`0xFF1D`): 8 bits bajos de frecuencia.
    pub fn write_nr33(&mut self, val: u8) {
        self.frequency = (self.frequency & 0x0700) | u16::from(val);
    }

    /// Escribe `NR34` (`0xFF1E`): trigger, habilitación de longitud y 3 bits altos de frecuencia.
    pub fn write_nr34(&mut self, val: u8, next_step_clocks_length: bool) {
        let was_length_enabled = self.length_enabled;
        self.length_enabled = (val & 0x40) != 0;
        self.frequency = (self.frequency & 0x00FF) | (u16::from(val & 0x07) << 8);

        if !was_length_enabled && self.length_enabled && !next_step_clocks_length {
            self.clock_length();
        }

        if (val & 0x80) != 0 {
            self.trigger(next_step_clocks_length);
        }
    }

    /// Lee un byte de Wave RAM (`0xFF30..=0xFF3F`).
    /// En DMG, si CH3 está activo devuelve `0xFF` fuera del ciclo exacto de lectura.
    #[must_use]
    pub fn read_wave_ram(&self, offset: usize) -> u8 {
        if self.enabled {
            0xFF
        } else {
            self.wave_ram[offset & 0x0F]
        }
    }

    /// Escribe un byte en Wave RAM (`0xFF30..=0xFF3F`).
    /// En DMG, si CH3 está activo la escritura se ignora fuera del ciclo exacto de lectura.
    pub fn write_wave_ram(&mut self, offset: usize, val: u8) {
        if !self.enabled {
            self.wave_ram[offset & 0x0F] = val;
        }
    }

    /// Dispara el canal wave (bit 7 de `NR34`).
    fn trigger(&mut self, next_step_clocks_length: bool) {
        self.enabled = self.dac_enabled;
        if self.length_counter == 0 {
            self.length_counter = 256;
            if self.length_enabled && !next_step_clocks_length {
                self.length_counter -= 1;
            }
        }
        self.wave_pos = 0;
        self.freq_timer = self.period_t_cycles();
    }

    #[inline]
    fn period_t_cycles(&self) -> u32 {
        (2048 - u32::from(self.frequency)) * 2
    }
}
