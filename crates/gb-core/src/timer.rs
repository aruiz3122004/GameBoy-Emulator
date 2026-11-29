//! Temporizador hardware DMG: contador interno de 16 bits, DIV, TIMA, TMA y TAC.

use crate::interrupts::{Interrupt, Interrupts};

/// Máscara de los dos bits de selección de frecuencia en TAC (bits 0-1).
const TAC_FREQ_MASK: u8 = 0x03;
/// Bit de habilitación del temporizador en TAC (bit 2).
const TAC_ENABLE: u8 = 0x04;
/// T-cycles que TIMA permanece a 0 tras desbordar antes de recargarse con TMA.
const RELOAD_DELAY_CYCLES: u32 = 4;
/// Valor de DIV tras el arranque DMG (el contador interno vale 0xAB00).
const POST_BOOT_DIV: u16 = 0xAB;

/// Estado del temporizador (registros 0xFF04..=0xFF07).
///
/// El contador interno sube 1 por T-cycle y DIV es su byte alto. TIMA sube en
/// cada flanco de bajada de la señal `(TAC.bit2 AND bit seleccionado)`, que es
/// exactamente el comportamiento del DMG (Pan Docs: "Timer obscure behaviour").
#[derive(Debug, Clone)]
pub struct Timer {
    /// Contador interno de 16 bits que avanza 1 por cada T-cycle (DIV es el byte alto).
    pub internal_counter: u16,
    /// Contador programable TIMA (0xFF05).
    pub tima: u8,
    /// Valor de recarga TMA (0xFF06).
    pub tma: u8,
    /// Control del temporizador TAC (0xFF07); solo los bits 0-2 son escribibles.
    pub tac: u8,
    /// T-cycles que faltan para recargar TIMA con TMA (0 = no hay recarga pendiente).
    reload_delay: u32,
    /// Último estado de la señal AND, para detectar el flanco de bajada.
    signal: bool,
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

impl Timer {
    /// Crea el temporizador inicializado para arranque post-boot DMG (DIV = 0xAB).
    #[must_use]
    pub fn new() -> Self {
        Self {
            internal_counter: POST_BOOT_DIV << 8,
            tima: 0,
            tma: 0,
            tac: 0,
            reload_delay: 0,
            signal: false,
        }
    }

    /// Avanza el temporizador `t_cycles` ciclos y solicita `Interrupt::Timer` si TIMA desborda.
    ///
    /// Se avanza T-cycle a T-cycle porque TIMA depende del flanco exacto de un
    /// bit concreto del contador; agrupar ciclos perdería esos flancos.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        for _ in 0..t_cycles {
            self.tick_cycle(interrupts);
        }
    }

    /// Lee un registro del rango 0xFF04..=0xFF07.
    #[must_use]
    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            // DIV es el byte alto del contador interno.
            0xFF04 => (self.internal_counter >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            // TAC: los bits 3-7 no existen y leen 1.
            0xFF07 => self.tac | 0xF8,
            _ => 0xFF,
        }
    }

    /// Escribe en un registro del rango 0xFF04..=0xFF07.
    pub fn write(&mut self, addr: u16, val: u8) {
        match addr {
            // Escribir DIV lo reinicia a 0; si el bit seleccionado estaba a 1,
            // ese flanco de bajada puede incrementar TIMA (glitch documentado).
            0xFF04 => self.reset_div(),
            0xFF05 => {
                // Escribir TIMA durante el retardo de recarga cancela la recarga
                // y, por tanto, también la interrupción pendiente.
                self.tima = val;
                self.reload_delay = 0;
            }
            0xFF06 => self.tma = val,
            0xFF07 => {
                // Cambiar la frecuencia o el enable también puede provocar un
                // flanco de bajada artificial en la señal AND.
                self.tac = val & 0x07;
                self.update_signal();
            }
            _ => {}
        }
    }

    /// Reinicia DIV (contador interno a 0) respetando el posible flanco de bajada.
    pub fn reset_div(&mut self) {
        self.internal_counter = 0;
        self.update_signal();
    }

    /// Un T-cycle: resuelve la recarga pendiente y después avanza el contador.
    fn tick_cycle(&mut self, interrupts: &mut Interrupts) {
        // La recarga programada en un ciclo anterior se aplica aquí, de modo que
        // TIMA permanece a 0 exactamente 4 T-cycles (1 M-cycle) tras desbordar.
        if self.reload_delay > 0 {
            self.reload_delay -= 1;
            if self.reload_delay == 0 {
                self.tima = self.tma;
                interrupts.request(Interrupt::Timer);
            }
        }

        self.internal_counter = self.internal_counter.wrapping_add(1);
        self.update_signal();
    }

    /// Recalcula la señal AND e incrementa TIMA si acaba de bajar de 1 a 0.
    fn update_signal(&mut self) {
        let new_signal = self.current_signal();
        if self.signal && !new_signal {
            self.increment_tima();
        }
        self.signal = new_signal;
    }

    /// Estado actual de la señal `TAC.bit2 AND bit seleccionado del contador`.
    const fn current_signal(&self) -> bool {
        (self.tac & TAC_ENABLE) != 0 && (self.internal_counter & self.selected_bit()) != 0
    }

    /// Bit del contador que marca el periodo según TAC: 00=bit9, 01=bit3, 10=bit5, 11=bit7.
    const fn selected_bit(&self) -> u16 {
        match self.tac & TAC_FREQ_MASK {
            0 => 1 << 9,
            1 => 1 << 3,
            2 => 1 << 5,
            _ => 1 << 7,
        }
    }

    /// Suma 1 a TIMA; al desbordar programa la recarga de TMA para dentro de 1 M-cycle.
    fn increment_tima(&mut self) {
        let (new_value, overflowed) = self.tima.overflowing_add(1);
        self.tima = new_value;
        if overflowed {
            // TIMA se queda a 0 durante 4 T-cycles; la interrupción se pide al recargar.
            self.reload_delay = RELOAD_DELAY_CYCLES;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div_counts_one_every_256_t_cycles() {
        let mut timer = Timer::new();
        let mut interrupts = Interrupts::new();
        assert_eq!(timer.read(0xFF04), 0xAB);

        timer.tick(256, &mut interrupts);
        assert_eq!(timer.read(0xFF04), 0xAC);

        timer.tick(255, &mut interrupts);
        assert_eq!(timer.read(0xFF04), 0xAC);
        timer.tick(1, &mut interrupts);
        assert_eq!(timer.read(0xFF04), 0xAD);
    }

    #[test]
    fn tima_increments_on_falling_edge_of_selected_bit() {
        let mut timer = Timer::new();
        let mut interrupts = Interrupts::new();
        timer.internal_counter = 0;
        timer.tac = 0x05; // enable + bit 3 (periodo 16 T-cycles)

        // La señal sube en el ciclo 8 y baja en el 16: TIMA solo sube al bajar.
        timer.tick(7, &mut interrupts);
        assert_eq!(timer.tima, 0);
        timer.tick(1, &mut interrupts); // ciclo 8: señal a 1
        assert_eq!(timer.tima, 0);
        timer.tick(7, &mut interrupts); // ciclos 9..=15
        assert_eq!(timer.tima, 0);
        timer.tick(1, &mut interrupts); // ciclo 16: flanco de bajada
        assert_eq!(timer.tima, 1);
    }

    #[test]
    fn overflow_reloads_tma_after_one_m_cycle_and_requests_interrupt() {
        let mut timer = Timer::new();
        let mut interrupts = Interrupts::new();
        timer.internal_counter = 0;
        timer.tac = 0x05;
        timer.tima = 0xFF;
        timer.tma = 0x42;

        // Primer flanco en el ciclo 16: TIMA desborda y se queda a 0.
        timer.tick(16, &mut interrupts);
        assert_eq!(timer.tima, 0x00);
        assert_eq!(interrupts.if_reg & 0x04, 0);

        // 3 T-cycles después aún no se ha recargado.
        timer.tick(3, &mut interrupts);
        assert_eq!(timer.tima, 0x00);
        assert_eq!(interrupts.if_reg & 0x04, 0);

        // El cuarto T-cycle recarga TMA y pide la interrupción de Timer.
        timer.tick(1, &mut interrupts);
        assert_eq!(timer.tima, 0x42);
        assert_eq!(interrupts.if_reg & 0x04, 0x04);
    }

    #[test]
    fn writing_div_resets_counter_and_can_trigger_extra_tima_increment() {
        let mut timer = Timer::new();
        timer.internal_counter = 0x0008; // bit 3 a 1
        timer.tac = 0x05; // enable + bit 3
        timer.update_signal();
        assert!(timer.signal);

        // Reiniciar DIV pone el bit 3 a 0: flanco de bajada -> TIMA + 1.
        timer.write(0xFF04, 0x00);
        assert_eq!(timer.internal_counter, 0);
        assert_eq!(timer.tima, 1);
    }

    #[test]
    fn writing_tac_can_trigger_extra_tima_increment() {
        let mut timer = Timer::new();
        timer.internal_counter = 0x0008;
        timer.tac = 0x05;
        timer.update_signal();
        assert_eq!(timer.tima, 0);

        // Deshabilitar el timer con el bit seleccionado a 1 baja la señal.
        timer.write(0xFF07, 0x01);
        assert_eq!(timer.tima, 1);
        assert_eq!(timer.read(0xFF07), 0xF9);
    }

    #[test]
    fn writing_tima_during_reload_delay_cancels_it() {
        let mut timer = Timer::new();
        let mut interrupts = Interrupts::new();
        timer.internal_counter = 0;
        timer.tac = 0x05;
        timer.tima = 0xFF;
        timer.tma = 0x42;

        timer.tick(16, &mut interrupts); // desborda: TIMA = 0, recarga pendiente
        timer.write(0xFF05, 0x10);
        timer.tick(4, &mut interrupts);

        assert_eq!(timer.tima, 0x10);
        assert_eq!(interrupts.if_reg & 0x04, 0);
    }
}
