//! Canales de onda cuadrada (CH1 con sweep y CH2 sin sweep).

/// Canal generador de pulso cuadrado con ciclo de trabajo seleccionable.
#[derive(Debug, Clone, Default)]
pub struct SquareChannel {
    /// Indica si esta instancia dispone de unidad de barrido de frecuencia (CH1).
    pub has_sweep: bool,
    /// Indica si el canal está activo actualmente.
    pub enabled: bool,
}

impl SquareChannel {
    /// Crea un canal cuadrado indicando si soporta sweep.
    #[must_use]
    pub fn new(has_sweep: bool) -> Self {
        Self {
            has_sweep,
            enabled: false,
        }
    }
}
