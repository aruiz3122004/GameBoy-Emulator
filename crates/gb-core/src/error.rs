//! Tipos de error unificados para todo el núcleo del emulador.

use core::fmt;

/// Alias estándar de resultado para el núcleo `gb-core`.
pub type GbResult<T> = Result<T, GbError>;

/// Errores posibles durante la carga del cartucho o la ejecución de la consola.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GbError {
    /// Funcionalidad pendiente de implementar en una fase posterior.
    NotImplemented(&'static str),
    /// El tamaño de la ROM es inválido (menor a 32 KiB o incoherente con la cabecera).
    InvalidRomSize { actual_bytes: usize },
    /// La boot ROM proporcionada no mide exactamente 256 bytes.
    InvalidBootRomSize { actual_bytes: usize },
    /// Código de tipo de cartucho (0x0147) desconocido o fuera del alcance DMG.
    UnsupportedCartridgeType { code: u8 },
    /// La ROM exige hardware exclusivo de Game Boy Color (0x0143 == 0xC0).
    CgbOnlyUnsupported,
    /// La CPU encontró uno de los 11 opcodes ilegales del LR35902 y quedó bloqueada.
    IllegalOpcode { opcode: u8, pc: u16 },
    /// Los datos de guardado (.sav) tienen un tamaño incompatible con el cartucho.
    InvalidSaveDataSize { expected: usize, actual: usize },
}

impl fmt::Display for GbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented(feature) => {
                write!(f, "funcionalidad aún no implementada: {feature}")
            }
            Self::InvalidRomSize { actual_bytes } => {
                write!(f, "tamaño de ROM inválido: {actual_bytes} bytes")
            }
            Self::InvalidBootRomSize { actual_bytes } => {
                write!(
                    f,
                    "la boot ROM debe medir 256 bytes (recibido: {actual_bytes})"
                )
            }
            Self::UnsupportedCartridgeType { code } => {
                write!(f, "tipo de cartucho no soportado: 0x{code:02X}")
            }
            Self::CgbOnlyUnsupported => {
                write!(
                    f,
                    "esta ROM requiere Game Boy Color (solo-CGB no soportado)"
                )
            }
            Self::IllegalOpcode { opcode, pc } => {
                write!(
                    f,
                    "CPU bloqueada por opcode ilegal 0x{opcode:02X} en PC=0x{pc:04X}"
                )
            }
            Self::InvalidSaveDataSize { expected, actual } => {
                write!(
                    f,
                    "tamaño de guardado inválido: se esperaban {expected} bytes, recibidos {actual}"
                )
            }
        }
    }
}

impl std::error::Error for GbError {}
