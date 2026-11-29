//! Canal de ruido blanco (CH4) basado en registro de desplazamiento LFSR de 15/7 bits.

/// Canal generador de ruido para efectos de percusión y explosiones.
#[derive(Debug, Clone)]
pub struct NoiseChannel {
    pub lfsr: u16,
    pub enabled: bool,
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
        }
    }
}
