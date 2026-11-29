//! Canal de onda personalizada (CH3) con Wave RAM de 16 bytes (32 muestras de 4 bits).

/// Canal reproductor de formas de onda almacenadas en 0xFF30..=0xFF3F.
#[derive(Debug, Clone, Default)]
pub struct WaveChannel {
    pub wave_ram: [u8; 16],
    pub enabled: bool,
}

impl WaveChannel {
    /// Crea el canal wave con su RAM puesta a cero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}
