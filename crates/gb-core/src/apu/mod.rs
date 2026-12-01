//! Unidad de procesamiento de audio (APU): 4 canales, frame sequencer y mezclador estéreo.

pub mod noise;
pub mod square;
pub mod wave;

use crate::gameboy::CLOCK_SPEED_HZ;
use noise::NoiseChannel;
use square::SquareChannel;
use wave::WaveChannel;

/// Frecuencia de muestreo por defecto (48 kHz).
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;

/// T-cycles entre cada paso del frame sequencer (4.194.304 / 512 Hz = 8.192).
const FRAME_SEQUENCER_PERIOD: u32 = 8_192;

/// Límite máximo de muestras acumuladas si ningún frontend las consume (p. ej. `--headless`).
const MAX_BUFFERED_SAMPLES: usize = 8_192;

/// Coeficiente del filtro paso alto para eliminar el desplazamiento DC de los DAC en DMG.
const HPF_CHARGE_FACTOR: f32 = 0.996;

/// Muestra de audio estéreo normalizada en coma flotante (`-1.0..=1.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StereoSample {
    pub left: f32,
    pub right: f32,
}

/// Estado general de la APU (canales CH1-CH4, frame sequencer y cola de muestras).
#[derive(Debug, Clone)]
pub struct Apu {
    /// Canal 1: onda cuadrada con barrido de frecuencia (sweep).
    pub ch1: SquareChannel,
    /// Canal 2: onda cuadrada simple.
    pub ch2: SquareChannel,
    /// Canal 3: tabla de ondas programable de 32 muestras.
    pub ch3: WaveChannel,
    /// Canal 4: generador de ruido pseudoaleatorio (LFSR).
    pub ch4: NoiseChannel,
    /// Encendido maestro de audio (bit 7 de `NR52`).
    pub enabled: bool,
    /// Registro `NR50` (`0xFF24`): volumen maestro izquierdo/derecho.
    nr50: u8,
    /// Registro `NR51` (`0xFF25`): selección estéreo (panning) por canal.
    nr51: u8,
    /// Temporizador del frame sequencer a 512 Hz.
    frame_seq_timer: u32,
    /// Paso actual del frame sequencer (`0..=7`).
    frame_seq_step: u8,
    /// Frecuencia de muestreo destino en Hz (p. ej. 48.000).
    sample_rate: u32,
    /// Acumulador entero para remuestreo exacto sin deriva.
    sample_accum: u64,
    /// Estado del filtro paso alto para el canal izquierdo.
    hpf_left: f32,
    /// Estado del filtro paso alto para el canal derecho.
    hpf_right: f32,
    /// Buffer interno preasignado de muestras generadas.
    sample_buffer: Vec<StereoSample>,
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    /// Crea la APU inicializada en estado post-boot y lista para generar muestras.
    #[must_use]
    pub fn new() -> Self {
        let mut apu = Self {
            ch1: SquareChannel::new(true),
            ch2: SquareChannel::new(false),
            ch3: WaveChannel::new(),
            ch4: NoiseChannel::new(),
            enabled: true,
            nr50: 0x77,
            nr51: 0xF3,
            frame_seq_timer: 0,
            frame_seq_step: 0,
            sample_rate: DEFAULT_SAMPLE_RATE,
            sample_accum: 0,
            hpf_left: 0.0,
            hpf_right: 0.0,
            sample_buffer: Vec::with_capacity(2048),
        };
        // Estado post-boot mínimo para que los registros lean coherentes sin boot ROM.
        apu.ch1.write_nrx1(0x80, true);
        apu.ch1.write_nrx2(0xF3);
        apu
    }

    /// Configura la frecuencia de muestreo de salida (p. ej. la del dispositivo `cpal`).
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.max(1);
    }

    /// Avanza los 4 canales, el frame sequencer y el generador de muestras `t_cycles` ciclos.
    pub fn tick(&mut self, t_cycles: u32) {
        if self.enabled {
            self.tick_frame_sequencer(t_cycles);
            self.ch1.tick(t_cycles);
            self.ch2.tick(t_cycles);
            self.ch3.tick(t_cycles);
            self.ch4.tick(t_cycles);
        }

        self.sample_accum += u64::from(t_cycles) * u64::from(self.sample_rate);
        let clock_hz = u64::from(CLOCK_SPEED_HZ);
        while self.sample_accum >= clock_hz {
            self.sample_accum -= clock_hz;
            let sample = self.mix_sample();
            if self.sample_buffer.len() < MAX_BUFFERED_SAMPLES {
                self.sample_buffer.push(sample);
            }
        }
    }

    /// Lee un registro de audio (`0xFF10..=0xFF3F`).
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xFF10 => self.ch1.read_nrx0(),
            0xFF11 => self.ch1.read_nrx1(),
            0xFF12 => self.ch1.read_nrx2(),
            0xFF13 => 0xFF,
            0xFF14 => self.ch1.read_nrx4(),
            0xFF15 => 0xFF,
            0xFF16 => self.ch2.read_nrx1(),
            0xFF17 => self.ch2.read_nrx2(),
            0xFF18 => 0xFF,
            0xFF19 => self.ch2.read_nrx4(),
            0xFF1A => self.ch3.read_nr30(),
            0xFF1B => 0xFF,
            0xFF1C => self.ch3.read_nr32(),
            0xFF1D => 0xFF,
            0xFF1E => self.ch3.read_nr34(),
            0xFF1F | 0xFF20 => 0xFF,
            0xFF21 => self.ch4.read_nr42(),
            0xFF22 => self.ch4.read_nr43(),
            0xFF23 => self.ch4.read_nr44(),
            0xFF24 => self.nr50,
            0xFF25 => self.nr51,
            0xFF26 => self.read_nr52(),
            0xFF27..=0xFF2F => 0xFF,
            0xFF30..=0xFF3F => self.ch3.read_wave_ram(usize::from(addr - 0xFF30)),
            _ => 0xFF,
        }
    }

    /// Escribe un registro de audio (`0xFF10..=0xFF3F`).
    pub fn write(&mut self, addr: u16, val: u8) {
        if addr == 0xFF26 {
            self.write_nr52(val);
            return;
        }
        if (0xFF30..=0xFF3F).contains(&addr) {
            self.ch3.write_wave_ram(usize::from(addr - 0xFF30), val);
            return;
        }
        // Con la APU apagada, en DMG solo se pueden cargar los contadores de longitud.
        if !self.enabled {
            match addr {
                0xFF11 => self.ch1.write_nrx1(val, false),
                0xFF16 => self.ch2.write_nrx1(val, false),
                0xFF1B => self.ch3.write_nr31(val),
                0xFF20 => self.ch4.write_nr41(val),
                _ => {}
            }
            return;
        }

        let next_clocks_len = self.next_step_clocks_length();
        match addr {
            0xFF10 => self.ch1.write_nrx0(val),
            0xFF11 => self.ch1.write_nrx1(val, true),
            0xFF12 => self.ch1.write_nrx2(val),
            0xFF13 => self.ch1.write_nrx3(val),
            0xFF14 => self.ch1.write_nrx4(val, next_clocks_len),
            0xFF16 => self.ch2.write_nrx1(val, true),
            0xFF17 => self.ch2.write_nrx2(val),
            0xFF18 => self.ch2.write_nrx3(val),
            0xFF19 => self.ch2.write_nrx4(val, next_clocks_len),
            0xFF1A => self.ch3.write_nr30(val),
            0xFF1B => self.ch3.write_nr31(val),
            0xFF1C => self.ch3.write_nr32(val),
            0xFF1D => self.ch3.write_nr33(val),
            0xFF1E => self.ch3.write_nr34(val, next_clocks_len),
            0xFF20 => self.ch4.write_nr41(val),
            0xFF21 => self.ch4.write_nr42(val),
            0xFF22 => self.ch4.write_nr43(val),
            0xFF23 => self.ch4.write_nr44(val, next_clocks_len),
            0xFF24 => self.nr50 = val,
            0xFF25 => self.nr51 = val,
            _ => {}
        }
    }

    /// Mueve las muestras acumuladas hacia `out` conservando la capacidad del buffer interno.
    pub fn drain_samples(&mut self, out: &mut Vec<StereoSample>) {
        out.extend_from_slice(&self.sample_buffer);
        self.sample_buffer.clear();
    }

    /// Avanza el frame sequencer a 512 Hz (pasos 0..=7 cada 8.192 T-cycles).
    fn tick_frame_sequencer(&mut self, t_cycles: u32) {
        self.frame_seq_timer += t_cycles;
        while self.frame_seq_timer >= FRAME_SEQUENCER_PERIOD {
            self.frame_seq_timer -= FRAME_SEQUENCER_PERIOD;
            match self.frame_seq_step {
                0 | 4 => self.clock_lengths(),
                2 | 6 => {
                    self.clock_lengths();
                    self.ch1.clock_sweep();
                }
                7 => {
                    self.ch1.clock_envelope();
                    self.ch2.clock_envelope();
                    self.ch4.clock_envelope();
                }
                _ => {}
            }
            self.frame_seq_step = (self.frame_seq_step + 1) & 7;
        }
    }

    fn clock_lengths(&mut self) {
        self.ch1.clock_length();
        self.ch2.clock_length();
        self.ch3.clock_length();
        self.ch4.clock_length();
    }

    #[inline]
    const fn next_step_clocks_length(&self) -> bool {
        self.frame_seq_step.is_multiple_of(2)
    }

    fn read_nr52(&self) -> u8 {
        let mut status = if self.enabled { 0x80 } else { 0x00 } | 0x70;
        if self.ch1.enabled {
            status |= 0x01;
        }
        if self.ch2.enabled {
            status |= 0x02;
        }
        if self.ch3.enabled {
            status |= 0x04;
        }
        if self.ch4.enabled {
            status |= 0x08;
        }
        status
    }

    fn write_nr52(&mut self, val: u8) {
        let power_on = (val & 0x80) != 0;
        if self.enabled && !power_on {
            self.enabled = false;
            self.nr50 = 0;
            self.nr51 = 0;
            self.ch1.power_off();
            self.ch2.power_off();
            self.ch3.power_off();
            self.ch4.power_off();
        } else if !self.enabled && power_on {
            self.enabled = true;
            self.frame_seq_step = 0;
            self.frame_seq_timer = 0;
        }
    }

    /// Mezcla los 4 canales en estéreo aplicando `NR51`, `NR50` y filtro paso alto.
    fn mix_sample(&mut self) -> StereoSample {
        if !self.enabled {
            return StereoSample::default();
        }

        let dacs = [
            dac_output(self.ch1.dac_enabled, self.ch1.sample()),
            dac_output(self.ch2.dac_enabled, self.ch2.sample()),
            dac_output(self.ch3.dac_enabled, self.ch3.sample()),
            dac_output(self.ch4.dac_enabled, self.ch4.sample()),
        ];

        let mut left_sum = 0.0f32;
        let mut right_sum = 0.0f32;
        for (idx, &amp) in dacs.iter().enumerate() {
            if (self.nr51 & (1 << (idx + 4))) != 0 {
                left_sum += amp;
            }
            if (self.nr51 & (1 << idx)) != 0 {
                right_sum += amp;
            }
        }

        let left_vol = f32::from((self.nr50 >> 4) & 0x07) + 1.0;
        let right_vol = f32::from(self.nr50 & 0x07) + 1.0;
        let raw_left = (left_sum / 4.0) * (left_vol / 8.0);
        let raw_right = (right_sum / 4.0) * (right_vol / 8.0);

        // Filtro paso alto de primer orden para eliminar componente continua (DC).
        let out_left = raw_left - self.hpf_left;
        self.hpf_left = raw_left - out_left * HPF_CHARGE_FACTOR;
        let out_right = raw_right - self.hpf_right;
        self.hpf_right = raw_right - out_right * HPF_CHARGE_FACTOR;

        StereoSample {
            left: out_left,
            right: out_right,
        }
    }
}

/// Convierte la salida digital (`0..=15`) de un canal en señal analógica `-1.0..=1.0`.
#[inline]
fn dac_output(dac_enabled: bool, sample: u8) -> f32 {
    if dac_enabled {
        (f32::from(sample) / 7.5) - 1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gameboy::TCYCLES_PER_FRAME;

    #[test]
    fn register_masks_and_power_off_behavior() {
        let mut apu = Apu::new();
        apu.write(0xFF10, 0x00);
        assert_eq!(apu.read(0xFF10), 0x80);
        apu.write(0xFF11, 0xC0);
        assert_eq!(apu.read(0xFF11), 0xFF);
        apu.write(0xFF14, 0x40);
        assert_eq!(apu.read(0xFF14), 0xFF);

        // Apagar APU limpia NR10..NR51 pero conserva Wave RAM y bits 4-6 de NR52 a 1.
        apu.write(0xFF30, 0xAB);
        apu.write(0xFF26, 0x00);
        assert_eq!(apu.read(0xFF26), 0x70);
        assert_eq!(apu.read(0xFF11), 0x3F);
        assert_eq!(apu.read(0xFF30), 0xAB);

        // Con APU apagada, las escrituras a NR12 se ignoran.
        apu.write(0xFF12, 0xF0);
        apu.write(0xFF26, 0x80);
        assert_eq!(apu.read(0xFF12), 0x00);
    }

    #[test]
    fn length_counter_disables_channel_and_dac_off_disables_channel() {
        let mut apu = Apu::new();
        // CH2: longitud 1 (64 - 63), volumen 15, trigger con length enable.
        apu.write(0xFF16, 63);
        apu.write(0xFF17, 0xF0);
        apu.write(0xFF19, 0xC0);
        assert!(apu.ch2.enabled);

        // El paso 0 del frame sequencer decrementa longitud a 0 y apaga CH2.
        apu.tick(FRAME_SEQUENCER_PERIOD);
        assert!(!apu.ch2.enabled);

        // Apagar DAC en NR22 desactiva el canal inmediatamente.
        apu.write(0xFF17, 0xF0);
        apu.write(0xFF19, 0x80);
        assert!(apu.ch2.enabled);
        apu.write(0xFF17, 0x00);
        assert!(!apu.ch2.enabled);
    }

    #[test]
    fn generates_expected_samples_per_frame_at_48khz() {
        let mut apu = Apu::new();
        apu.set_sample_rate(48_000);
        apu.tick(TCYCLES_PER_FRAME);

        let mut out = Vec::new();
        apu.drain_samples(&mut out);
        // 70.224 * 48.000 / 4.194.304 = 803.65 muestras por frame.
        assert!((803..=804).contains(&out.len()));
    }

    #[test]
    #[ignore]
    fn run_blargg_dmg_sound_suite() {
        use crate::GameBoy;
        use std::fs;
        use std::path::Path;

        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/roms/blargg/dmg_sound/rom_singles");
        let mut entries: Vec<_> = fs::read_dir(&dir)
            .expect("dmg_sound dir")
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "gb"))
            .collect();
        entries.sort();

        for path in entries {
            let rom = fs::read(&path).expect("read rom");
            let mut gb = GameBoy::new(rom, None, None).expect("valid rom");
            let mut status = 0x80u8;
            for _ in 0..2400 {
                gb.run_frame().expect("frame ok");
                if gb.bus.read8(0xA001) == 0xDE
                    && gb.bus.read8(0xA002) == 0xB0
                    && gb.bus.read8(0xA003) == 0x61
                {
                    status = gb.bus.read8(0xA000);
                    if status != 0x80 {
                        break;
                    }
                }
            }
            let mut text = Vec::new();
            for addr in 0xA004u16..0xA400 {
                let b = gb.bus.read8(addr);
                if b == 0 {
                    break;
                }
                text.push(b);
            }
            let msg = String::from_utf8_lossy(&text).replace('\n', " | ");
            println!(
                "{}: status={} | {}",
                path.file_name().unwrap().to_string_lossy(),
                status,
                msg
            );
        }
    }
}
