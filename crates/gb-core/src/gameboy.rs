//! Máquina principal `GameBoy`: coordina la CPU y el Bus de memoria/periféricos.

use crate::apu::StereoSample;
use crate::bus::Bus;
use crate::cartridge::{Cartridge, Clock};
use crate::cpu::Cpu;
use crate::error::GbResult;
use crate::joypad::JoypadButton;
use crate::ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};

/// Frecuencia maestra del reloj de Game Boy DMG en T-cycles por segundo (4.194304 MHz).
pub const CLOCK_SPEED_HZ: u32 = 4_194_304;

/// Duración exacta de un frame completo en T-cycles (154 líneas * 456 T-cycles).
pub const TCYCLES_PER_FRAME: u32 = 70_224;

/// Estructura raíz del emulador.
///
/// Decisión de propiedad: `GameBoy` es dueño exclusivo de `Cpu` y `Bus`.
/// En cada paso, `Cpu` toma prestado `&mut Bus` temporalmente, evitando
/// punteros compartidos (`Rc<RefCell<>>`) y lifetimes en las estructuras.
pub struct GameBoy {
    pub cpu: Cpu,
    pub bus: Bus,
}

impl GameBoy {
    /// Crea una instancia de Game Boy cargando una ROM y, opcionalmente, una boot ROM de 256 bytes.
    pub fn new(
        rom_bytes: Vec<u8>,
        boot_rom: Option<[u8; 256]>,
        clock: Option<Box<dyn Clock>>,
    ) -> GbResult<Self> {
        let cartridge = Cartridge::from_rom(rom_bytes, clock)?;
        let has_boot_rom = boot_rom.is_some();
        let mut bus = Bus::new(cartridge, boot_rom);
        // Sin PPU (hasta la Fase 4) LY devuelve siempre 0x90, como esperan
        // los logs de referencia de gameboy-doctor.
        bus.fixed_ly = true;
        let cpu = Cpu::new(has_boot_rom);
        Ok(Self { cpu, bus })
    }

    /// Ejecuta una única instrucción de CPU (o atiende una interrupción) y avanza
    /// todos los periféricos del bus con los T-cycles consumidos.
    pub fn step(&mut self) -> GbResult<u32> {
        let cycles = self.cpu.step(&mut self.bus)?;
        self.bus.tick(cycles);
        Ok(cycles)
    }

    /// Ejecuta instrucciones hasta completar al menos un frame (70.224 T-cycles)
    /// y devuelve los T-cycles totales transcurridos en este frame.
    pub fn run_frame(&mut self) -> GbResult<u32> {
        let mut cycles = 0;
        while cycles < TCYCLES_PER_FRAME {
            cycles += self.step()?;
        }
        Ok(cycles)
    }

    /// Devuelve el último framebuffer de 160x144 píxeles (índices de color DMG 0..=3).
    #[must_use]
    pub fn framebuffer(&self) -> &[u8; SCREEN_WIDTH * SCREEN_HEIGHT] {
        self.bus.ppu.framebuffer()
    }

    /// Actualiza el estado de un botón del joypad desde el frontend.
    pub fn set_button(&mut self, button: JoypadButton, pressed: bool) {
        self.bus.joypad.set_button(button, pressed);
    }

    /// Extrae en un buffer provisto las muestras de audio estéreo generadas hasta ahora.
    pub fn drain_audio_samples(&mut self, out: &mut Vec<StereoSample>) {
        self.bus.apu.drain_samples(out);
    }
}
