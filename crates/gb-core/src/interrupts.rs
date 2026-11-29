//! Controlador de interrupciones: registros IE (0xFFFF) e IF (0xFF0F).

/// Las 5 fuentes de interrupción del hardware DMG ordenadas por prioridad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupt {
    /// Entrada en el periodo VBlank (línea 144), vector 0x0040.
    VBlank = 0,
    /// Señal combinada LCD STAT, vector 0x0048.
    LcdStat = 1,
    /// Desbordamiento del registro TIMA, vector 0x0050.
    Timer = 2,
    /// Transferencia serie de 8 bits completada, vector 0x0058.
    Serial = 3,
    /// Pulsación en línea seleccionada del Joypad, vector 0x0060.
    Joypad = 4,
}

impl Interrupt {
    /// Vector de salto en memoria al que salta el PC al atender la interrupción.
    #[must_use]
    pub const fn vector(self) -> u16 {
        match self {
            Self::VBlank => 0x0040,
            Self::LcdStat => 0x0048,
            Self::Timer => 0x0050,
            Self::Serial => 0x0058,
            Self::Joypad => 0x0060,
        }
    }

    /// Máscara de bit correspondiente dentro de los registros IE e IF.
    #[must_use]
    pub const fn mask(self) -> u8 {
        1 << (self as u8)
    }
}

/// Estado de los registros de interrupción IE (Interrupt Enable) e IF (Interrupt Flag).
#[derive(Debug, Clone, Default)]
pub struct Interrupts {
    /// Registro IE (0xFFFF): habilita individualmente cada fuente.
    pub ie: u8,
    /// Registro IF (0xFF0F): indica qué fuentes han solicitado interrupción (bits 5-7 leen 1).
    pub if_reg: u8,
}

impl Interrupts {
    /// Crea el controlador con los valores iniciales tras el arranque DMG sin boot ROM.
    #[must_use]
    pub fn new() -> Self {
        Self {
            ie: 0x00,
            if_reg: 0xE1,
        }
    }

    /// Activa el bit de petición en IF para la interrupción dada.
    pub fn request(&mut self, interrupt: Interrupt) {
        self.if_reg |= interrupt.mask();
    }

    /// Devuelve la interrupción pendiente y habilitada de mayor prioridad, si existe.
    #[must_use]
    pub fn highest_pending(&self) -> Option<Interrupt> {
        let pending = self.ie & self.if_reg & 0x1F;
        if pending == 0 {
            return None;
        }
        [
            Interrupt::VBlank,
            Interrupt::LcdStat,
            Interrupt::Timer,
            Interrupt::Serial,
            Interrupt::Joypad,
        ]
        .into_iter()
        .find(|&intr| (pending & intr.mask()) != 0)
    }
}
