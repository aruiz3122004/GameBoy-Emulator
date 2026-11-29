//! Unidad de procesamiento de audio (APU): 4 canales y mezclador estéreo.

pub mod noise;
pub mod square;
pub mod wave;

use noise::NoiseChannel;
use square::SquareChannel;
use wave::WaveChannel;

/// Muestra de audio estéreo normalizada en coma flotante (`-1.0..=1.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StereoSample {
    pub left: f32,
    pub right: f32,
}

/// Estado general de la APU (canales CH1-CH4, frame sequencer y cola de muestras).
#[derive(Debug, Clone, Default)]
pub struct Apu {
    /// Canal 1: onda cuadrada con barrido de frecuencia (sweep).
    pub ch1: SquareChannel,
    /// Canal 2: onda cuadrada simple.
    pub ch2: SquareChannel,
    /// Canal 3: tabla de ondas programable de 32 muestras.
    pub ch3: WaveChannel,
    /// Canal 4: generador de ruido pseudoaleatorio (LFSR).
    pub ch4: NoiseChannel,
    /// Encendido maestro de audio (bit 7 de NR52).
    pub enabled: bool,
    sample_buffer: Vec<StereoSample>,
}

impl Apu {
    /// Crea la APU inicializada y lista para generar muestras.
    #[must_use]
    pub fn new() -> Self {
        Self {
            ch1: SquareChannel::new(true),
            ch2: SquareChannel::new(false),
            ch3: WaveChannel::new(),
            ch4: NoiseChannel::new(),
            enabled: true,
            sample_buffer: Vec::new(),
        }
    }

    /// Avanza los 4 canales y el frame sequencer `t_cycles` ciclos.
    pub fn tick(&mut self, t_cycles: u32) {
        let _ = t_cycles;
    }

    /// Lee un registro de audio (0xFF10..=0xFF3F).
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        let _ = addr;
        0xFF
    }

    /// Escribe un registro de audio (0xFF10..=0xFF3F).
    pub fn write(&mut self, addr: u16, val: u8) {
        let _ = (addr, val);
    }

    /// Mueve las muestras acumuladas hacia `out` sin reasignar la capacidad interna.
    pub fn drain_samples(&mut self, out: &mut Vec<StereoSample>) {
        out.append(&mut self.sample_buffer);
    }
}
