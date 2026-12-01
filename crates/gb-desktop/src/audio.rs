//! Salida de audio con `cpal` mediante un buffer circular no bloqueante.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use gb_core::apu::StereoSample;

/// Capacidad del buffer circular en muestras estéreo (~170 ms a 48 kHz).
const RING_CAPACITY: usize = 8192;

/// Umbral de llenado para sincronizar el bucle principal cuando el audio está activo (~50 ms a 48 kHz).
const SYNC_TARGET_SAMPLES: usize = 2400;

/// Tiempo máximo de espera por frame si el dispositivo de audio deja de consumir muestras.
const SYNC_TIMEOUT: Duration = Duration::from_millis(40);

/// Buffer circular de tamaño fijo para muestras estéreo.
struct RingBuffer {
    data: Vec<StereoSample>,
    read_idx: usize,
    write_idx: usize,
    len: usize,
}

impl RingBuffer {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![StereoSample::default(); capacity],
            read_idx: 0,
            write_idx: 0,
            len: 0,
        }
    }

    /// Inserta muestras; si está lleno descarta las más antiguas para evitar bloqueos.
    fn push_slice(&mut self, samples: &[StereoSample]) {
        let cap = self.data.len();
        for &sample in samples {
            if self.len == cap {
                self.read_idx = (self.read_idx + 1) % cap;
                self.len -= 1;
            }
            self.data[self.write_idx] = sample;
            self.write_idx = (self.write_idx + 1) % cap;
            self.len += 1;
        }
    }

    /// Extrae una muestra estéreo, o silencio si el buffer está vacío.
    fn pop(&mut self) -> StereoSample {
        if self.len == 0 {
            return StereoSample::default();
        }
        let sample = self.data[self.read_idx];
        self.read_idx = (self.read_idx + 1) % self.data.len();
        self.len -= 1;
        sample
    }

    fn clear(&mut self) {
        self.read_idx = 0;
        self.write_idx = 0;
        self.len = 0;
    }
}

/// Controlador de salida de audio con `cpal`.
pub struct AudioOutput {
    _stream: Stream,
    ring: Arc<Mutex<RingBuffer>>,
    sample_rate: u32,
}

impl AudioOutput {
    /// Inicializa el dispositivo de audio por defecto y arranca el stream en segundo plano.
    pub fn new() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no se encontró ningún dispositivo de salida de audio".to_string())?;

        let supported = device
            .default_output_config()
            .map_err(|err| format!("no se pudo obtener la configuración de audio: {err}"))?;

        let sample_rate = supported.sample_rate();
        let channels = usize::from(supported.channels().max(1));
        let config: StreamConfig = supported.config();
        let sample_format = supported.sample_format();

        let ring = Arc::new(Mutex::new(RingBuffer::new(RING_CAPACITY)));
        let ring_cb = Arc::clone(&ring);

        let err_fn = |err| {
            eprintln!("Aviso en stream de audio: {err}");
        };

        let stream = match sample_format {
            SampleFormat::F32 => device
                .build_output_stream(
                    config,
                    move |out: &mut [f32], _| write_f32_callback(out, channels, &ring_cb),
                    err_fn,
                    None,
                )
                .map_err(|err| format!("no se pudo crear el stream f32: {err}"))?,
            SampleFormat::I16 => device
                .build_output_stream(
                    config,
                    move |out: &mut [i16], _| write_i16_callback(out, channels, &ring_cb),
                    err_fn,
                    None,
                )
                .map_err(|err| format!("no se pudo crear el stream i16: {err}"))?,
            SampleFormat::U16 => device
                .build_output_stream(
                    config,
                    move |out: &mut [u16], _| write_u16_callback(out, channels, &ring_cb),
                    err_fn,
                    None,
                )
                .map_err(|err| format!("no se pudo crear el stream u16: {err}"))?,
            other => {
                return Err(format!("formato de audio no soportado: {other:?}"));
            }
        };

        stream
            .play()
            .map_err(|err| format!("no se pudo iniciar la reproducción de audio: {err}"))?;

        Ok(Self {
            _stream: stream,
            ring,
            sample_rate,
        })
    }

    /// Frecuencia de muestreo real del dispositivo de salida en Hz.
    #[must_use]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Añade muestras al buffer circular sin bloquear si el hilo de audio está leyendo.
    pub fn push_samples(&self, samples: &[StereoSample]) {
        if samples.is_empty() {
            return;
        }
        if let Ok(mut rb) = self.ring.lock() {
            rb.push_slice(samples);
        }
    }

    /// Vacía el buffer circular (útil al pausar o reiniciar la ROM).
    pub fn clear(&self) {
        if let Ok(mut rb) = self.ring.lock() {
            rb.clear();
        }
    }

    /// Sincroniza el emulador esperando brevemente si el buffer de audio supera el umbral objetivo.
    pub fn wait_for_buffer_space(&self) {
        let start = Instant::now();
        loop {
            let buffered = self.ring.lock().map_or(0, |rb| rb.len);
            if buffered <= SYNC_TARGET_SAMPLES || start.elapsed() >= SYNC_TIMEOUT {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Callback no bloqueante para formato `f32`: usa `try_lock` para no bloquear jamás el hilo de audio.
fn write_f32_callback(out: &mut [f32], channels: usize, ring: &Mutex<RingBuffer>) {
    let Ok(mut rb) = ring.try_lock() else {
        out.fill(0.0);
        return;
    };
    for frame in out.chunks_mut(channels) {
        let sample = rb.pop();
        write_frame_channels(frame, sample, |v| v.clamp(-1.0, 1.0));
    }
}

/// Callback no bloqueante para formato `i16`.
fn write_i16_callback(out: &mut [i16], channels: usize, ring: &Mutex<RingBuffer>) {
    let Ok(mut rb) = ring.try_lock() else {
        out.fill(0);
        return;
    };
    for frame in out.chunks_mut(channels) {
        let sample = rb.pop();
        write_frame_channels(frame, sample, |v| {
            (v.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        });
    }
}

/// Callback no bloqueante para formato `u16`.
fn write_u16_callback(out: &mut [u16], channels: usize, ring: &Mutex<RingBuffer>) {
    let Ok(mut rb) = ring.try_lock() else {
        out.fill(u16::MAX / 2);
        return;
    };
    for frame in out.chunks_mut(channels) {
        let sample = rb.pop();
        write_frame_channels(frame, sample, |v| {
            let norm = (v.clamp(-1.0, 1.0) + 1.0) * 0.5;
            (norm * f32::from(u16::MAX)) as u16
        });
    }
}

/// Rellena un frame multicanal (mono, estéreo o superior) a partir de una muestra estéreo.
#[inline]
fn write_frame_channels<T: Copy + Default>(
    frame: &mut [T],
    sample: StereoSample,
    convert: impl Fn(f32) -> T,
) {
    if frame.len() == 1 {
        frame[0] = convert((sample.left + sample.right) * 0.5);
    } else if frame.len() >= 2 {
        frame[0] = convert(sample.left);
        frame[1] = convert(sample.right);
        for extra in &mut frame[2..] {
            *extra = T::default();
        }
    }
}
