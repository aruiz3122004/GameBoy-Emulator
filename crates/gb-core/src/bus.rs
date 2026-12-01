//! Bus central de memoria e interconexión de periféricos (0x0000..=0xFFFF).

use crate::apu::Apu;
use crate::cartridge::Cartridge;
use crate::interrupts::{Interrupt, Interrupts};
use crate::joypad::Joypad;
use crate::ppu::{Ppu, PpuMode, OAM_SIZE};
use crate::serial::Serial;
use crate::timer::Timer;

/// Tamaño de la Work RAM interna de DMG (8 KiB en 0xC000..=0xDFFF).
pub const WRAM_SIZE: usize = 8 * 1024;

/// Tamaño de la High RAM rápida (127 bytes en 0xFF80..=0xFFFE).
pub const HRAM_SIZE: usize = 127;

/// Bus de direcciones de 16 bits.
///
/// Decisión de propiedad: `Bus` posee todos los periféricos mapeados en memoria.
/// Así cualquier lectura o escritura de la CPU se resuelve en un único `match` sin referencias circulares.
pub struct Bus {
    pub cartridge: Cartridge,
    pub ppu: Ppu,
    pub apu: Apu,
    pub timer: Timer,
    pub joypad: Joypad,
    pub serial: Serial,
    pub interrupts: Interrupts,
    pub wram: [u8; WRAM_SIZE],
    pub hram: [u8; HRAM_SIZE],
    pub boot_rom: Option<[u8; 256]>,
    pub boot_rom_enabled: bool,
    /// Activa el bloqueo de VRAM (modo 3) y OAM (modos 2 y 3); activo por defecto desde Fase 7.
    pub ppu_memory_lock: bool,
    /// Si está activo, LY (`0xFF44`) lee siempre `0x90` (sin PPU o con `--doctor`).
    pub fixed_ly: bool,
    /// Último valor escrito en el registro OAM DMA (`0xFF46`).
    pub dma_reg: u8,
    /// Indica si hay una transferencia OAM DMA en curso (160 M-cycles = 640 T-cycles).
    pub dma_active: bool,
    dma_source_high: u8,
    dma_byte_index: u8,
    dma_cycles_accum: u32,
    /// Activa el registro de escrituras en memoria para los watchpoints del depurador.
    pub track_writes: bool,
    /// Escrituras capturadas durante el último paso (una instrucción realiza como máximo 2).
    last_writes: [(u16, u8); 4],
    last_write_count: u8,
}

impl Bus {
    /// Construye el bus con el cartucho cargado y la boot ROM opcional.
    #[must_use]
    pub fn new(cartridge: Cartridge, boot_rom: Option<[u8; 256]>) -> Self {
        let boot_rom_enabled = boot_rom.is_some();
        let mut ppu = Ppu::new();
        if boot_rom_enabled {
            ppu.write_reg(0xFF40, 0x00);
        }
        Self {
            cartridge,
            ppu,
            apu: Apu::new(),
            timer: Timer::new(),
            joypad: Joypad::new(),
            serial: Serial::new(),
            interrupts: Interrupts::new(),
            wram: [0; WRAM_SIZE],
            hram: [0; HRAM_SIZE],
            boot_rom,
            boot_rom_enabled,
            ppu_memory_lock: true,
            fixed_ly: false,
            dma_reg: 0xFF,
            dma_active: false,
            dma_source_high: 0,
            dma_byte_index: 0,
            dma_cycles_accum: 0,
            track_writes: false,
            last_writes: [(0, 0); 4],
            last_write_count: 0,
        }
    }

    /// Lee un byte del mapa de memoria sin efectos secundarios ni bloqueos de VRAM/OAM.
    ///
    /// Pensado para el depurador y el desensamblador: permite inspeccionar VRAM u OAM
    /// aunque la PPU esté en modo 2/3 o haya una transferencia OAM DMA en curso.
    #[must_use]
    pub fn peek8(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x00FF => {
                if self.boot_rom_enabled {
                    if let Some(boot) = &self.boot_rom {
                        return boot[usize::from(addr)];
                    }
                }
                self.cartridge.read(addr)
            }
            0x0100..=0x7FFF => self.cartridge.read(addr),
            0x8000..=0x9FFF => self.ppu.vram[usize::from(addr - 0x8000)],
            0xA000..=0xBFFF => self.cartridge.read(addr),
            0xC000..=0xDFFF => self.wram[usize::from(addr - 0xC000)],
            0xE000..=0xFDFF => self.wram[usize::from(addr - 0xE000)],
            0xFE00..=0xFE9F => self.ppu.oam[usize::from(addr - 0xFE00)],
            0xFEA0..=0xFEFF => 0xFF,
            0xFF00..=0xFF7F => self.read_io(addr),
            0xFF80..=0xFFFE => self.hram[usize::from(addr - 0xFF80)],
            0xFFFF => self.interrupts.ie,
        }
    }

    /// Borra el registro de escrituras capturadas antes de ejecutar el siguiente paso.
    pub fn clear_write_log(&mut self) {
        self.last_write_count = 0;
    }

    /// Devuelve los pares `(dirección, valor)` escritos durante el último paso cuando `track_writes` está activo.
    #[must_use]
    pub fn last_writes(&self) -> &[(u16, u8)] {
        &self.last_writes[..usize::from(self.last_write_count)]
    }

    /// Lee un byte del mapa de memoria de 16 bits.
    #[must_use]
    pub fn read8(&self, addr: u16) -> u8 {
        match addr {
            // Boot ROM (primeros 256 bytes mientras esté activa) o banco 0 de la ROM.
            0x0000..=0x00FF => {
                if self.boot_rom_enabled {
                    if let Some(boot) = &self.boot_rom {
                        return boot[usize::from(addr)];
                    }
                }
                self.cartridge.read(addr)
            }
            // Resto del banco 0 y banco conmutable N de la ROM del cartucho.
            0x0100..=0x7FFF => self.cartridge.read(addr),
            // Video RAM (8 KiB): bloqueada durante el modo 3 si `ppu_memory_lock` está activo.
            0x8000..=0x9FFF => {
                if self.is_vram_locked() {
                    0xFF
                } else {
                    self.ppu.vram[usize::from(addr - 0x8000)]
                }
            }
            // RAM externa del cartucho (8 KiB de ventana).
            0xA000..=0xBFFF => self.cartridge.read(addr),
            // Work RAM interna (8 KiB).
            0xC000..=0xDFFF => self.wram[usize::from(addr - 0xC000)],
            // Echo RAM: espejo directo de 0xC000..=0xDDFF.
            0xE000..=0xFDFF => self.wram[usize::from(addr - 0xE000)],
            // OAM (160 bytes): bloqueada durante OAM DMA o en modos 2/3 con flag activo.
            0xFE00..=0xFE9F => {
                if self.is_oam_locked() {
                    0xFF
                } else {
                    self.ppu.oam[usize::from(addr - 0xFE00)]
                }
            }
            // Región prohibida/no usable en DMG: devuelve 0xFF.
            0xFEA0..=0xFEFF => 0xFF,
            // Registros de E/S mapeados en 0xFF00..=0xFF7F.
            0xFF00..=0xFF7F => self.read_io(addr),
            // High RAM interna rápida (127 bytes).
            0xFF80..=0xFFFE => self.hram[usize::from(addr - 0xFF80)],
            // Registro maestro de habilitación de interrupciones IE.
            0xFFFF => self.interrupts.ie,
        }
    }

    /// Escribe un byte en el mapa de memoria de 16 bits.
    pub fn write8(&mut self, addr: u16, val: u8) {
        if self.track_writes {
            let idx = usize::from(self.last_write_count);
            if idx < self.last_writes.len() {
                self.last_writes[idx] = (addr, val);
                self.last_write_count += 1;
            }
        }
        match addr {
            // Registros de control del MBC en el área de ROM.
            0x0000..=0x7FFF => self.cartridge.write(addr, val),
            // Video RAM.
            0x8000..=0x9FFF => {
                if !self.is_vram_locked() {
                    self.ppu.vram[usize::from(addr - 0x8000)] = val;
                }
            }
            // RAM externa del cartucho.
            0xA000..=0xBFFF => self.cartridge.write(addr, val),
            // Work RAM interna.
            0xC000..=0xDFFF => self.wram[usize::from(addr - 0xC000)] = val,
            // Echo RAM: escribe en la misma WRAM subyacente (0xC000..=0xDDFF).
            0xE000..=0xFDFF => self.wram[usize::from(addr - 0xE000)] = val,
            // OAM (160 bytes).
            0xFE00..=0xFE9F => {
                if !self.is_oam_locked() {
                    self.ppu.oam[usize::from(addr - 0xFE00)] = val;
                }
            }
            // Región no usable: escrituras ignoradas.
            0xFEA0..=0xFEFF => {}
            // Registros de E/S.
            0xFF00..=0xFF7F => self.write_io(addr, val),
            // High RAM.
            0xFF80..=0xFFFE => self.hram[usize::from(addr - 0xFF80)] = val,
            // Registro IE.
            0xFFFF => self.interrupts.ie = val,
        }
    }

    /// Avanza todos los periféricos del bus y la copia OAM DMA `t_cycles` ciclos de reloj.
    pub fn tick(&mut self, t_cycles: u32) {
        // El joypad no tiene reloj propio: si una línea seleccionada bajó de 1 a 0
        // (pulsación o cambio de selección), se pide la interrupción aquí.
        if self.joypad.take_interrupt() {
            self.interrupts.request(Interrupt::Joypad);
        }
        self.tick_oam_dma(t_cycles);
        self.timer.tick(t_cycles, &mut self.interrupts);
        self.ppu.tick(t_cycles, &mut self.interrupts);
        self.apu.tick(t_cycles);
        self.serial.tick(t_cycles, &mut self.interrupts);
    }

    /// Lee un registro de E/S (`0xFF00..=0xFF7F`) respetando bits fijos a 1 y no mapeados (`0xFF`).
    fn read_io(&self, addr: u16) -> u8 {
        match addr {
            0xFF00 => self.joypad.read(),
            0xFF01..=0xFF02 => self.serial.read(addr),
            0xFF04..=0xFF07 => self.timer.read(addr),
            // IF: los bits superiores 5-7 siempre leen 1 en hardware DMG.
            0xFF0F => self.interrupts.if_reg | 0xE0,
            0xFF10..=0xFF26 | 0xFF30..=0xFF3F => self.apu.read(addr),
            0xFF40 | 0xFF42 | 0xFF43 | 0xFF45 | 0xFF47..=0xFF4B => self.ppu.read_reg(addr),
            // STAT: el bit 7 no existe físicamente y siempre lee 1.
            0xFF41 => self.ppu.read_reg(addr) | 0x80,
            // LY: línea actual de escaneo (solo lectura); 0x90 fijo para gameboy-doctor.
            0xFF44 => {
                if self.fixed_ly {
                    0x90
                } else {
                    self.ppu.ly
                }
            }
            // OAM DMA: devuelve el último byte alto escrito.
            0xFF46 => self.dma_reg,
            _ => 0xFF,
        }
    }

    /// Escribe en un registro de E/S (`0xFF00..=0xFF7F`) respetando registros de solo lectura.
    fn write_io(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF00 => self.joypad.write(val),
            0xFF01..=0xFF02 => self.serial.write(addr, val),
            // El propio Timer gestiona el reinicio de DIV y los glitches de TAC/TIMA.
            0xFF04..=0xFF07 => self.timer.write(addr, val),
            0xFF0F => self.interrupts.if_reg = (val & 0x1F) | 0xE0,
            0xFF10..=0xFF26 | 0xFF30..=0xFF3F => self.apu.write(addr, val),
            0xFF40..=0xFF43 | 0xFF45 | 0xFF47..=0xFF4B => {
                self.ppu.write_reg(addr, val);
                if self.ppu.take_stat_interrupt() {
                    self.interrupts.request(Interrupt::LcdStat);
                }
            }
            // LY (0xFF44) es estrictamente de solo lectura.
            0xFF44 => {}
            // Inicia transferencia OAM DMA de 160 bytes desde XX00 a FE00 en 160 M-cycles.
            0xFF46 => {
                self.dma_reg = val;
                self.dma_active = true;
                self.dma_source_high = val;
                self.dma_byte_index = 0;
                self.dma_cycles_accum = 0;
            }
            // Escribir un valor distinto de cero en 0xFF50 desmapea la boot ROM hasta el reinicio.
            0xFF50 if val != 0 => {
                self.boot_rom_enabled = false;
            }
            _ => {}
        }
    }

    /// Comprueba si el acceso de la CPU a VRAM está bloqueado por la PPU.
    const fn is_vram_locked(&self) -> bool {
        self.ppu_memory_lock
            && self.ppu.is_lcd_enabled()
            && matches!(self.ppu.mode, PpuMode::Drawing)
    }

    /// Comprueba si el acceso de la CPU a OAM está bloqueado por OAM DMA o por la PPU.
    const fn is_oam_locked(&self) -> bool {
        self.dma_active
            || (self.ppu_memory_lock
                && self.ppu.is_lcd_enabled()
                && matches!(self.ppu.mode, PpuMode::OamScan | PpuMode::Drawing))
    }

    /// Copia 1 byte cada M-cycle (4 T-cycles) hasta completar los 160 bytes de OAM.
    fn tick_oam_dma(&mut self, t_cycles: u32) {
        if !self.dma_active {
            return;
        }
        self.dma_cycles_accum += t_cycles;
        while self.dma_cycles_accum >= 4 && self.dma_active {
            self.dma_cycles_accum -= 4;
            let src = (u16::from(self.dma_source_high) << 8) | u16::from(self.dma_byte_index);
            let byte = self.dma_read_source(src);
            let dst_idx = usize::from(self.dma_byte_index);
            if dst_idx < OAM_SIZE {
                self.ppu.oam[dst_idx] = byte;
            }
            self.dma_byte_index += 1;
            if usize::from(self.dma_byte_index) >= OAM_SIZE {
                self.dma_active = false;
                self.dma_cycles_accum = 0;
            }
        }
    }

    /// Lee un byte para el controlador OAM DMA (en DMG, `0xE000..=0xFFFF` lee espejo de WRAM).
    fn dma_read_source(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x00FF => {
                if self.boot_rom_enabled {
                    if let Some(boot) = &self.boot_rom {
                        return boot[usize::from(addr)];
                    }
                }
                self.cartridge.read(addr)
            }
            0x0100..=0x7FFF => self.cartridge.read(addr),
            0x8000..=0x9FFF => self.ppu.vram[usize::from(addr - 0x8000)],
            0xA000..=0xBFFF => self.cartridge.read(addr),
            0xC000..=0xDFFF => self.wram[usize::from(addr - 0xC000)],
            0xE000..=0xFFFF => self.wram[usize::from(addr - 0xE000)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};

    fn dummy_bus(boot_rom: Option<[u8; 256]>) -> Bus {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        rom[0x0000] = 0x11;
        rom[0x0100] = 0x22;
        rom[0x0147] = 0x03; // MBC1+RAM+BATTERY
        rom[0x0148] = 0x00; // 32 KiB
        rom[0x0149] = 0x02; // 8 KiB RAM
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        let cart = Cartridge::from_rom(rom, None).unwrap();
        Bus::new(cart, boot_rom)
    }

    #[test]
    fn memory_map_wram_echo_hram_unusable_and_io_masks() {
        let mut bus = dummy_bus(None);

        // WRAM y su reflejo bidireccional en Echo RAM.
        bus.write8(0xC123, 0xAB);
        assert_eq!(bus.read8(0xE123), 0xAB);
        bus.write8(0xFDFF, 0xCD);
        assert_eq!(bus.read8(0xDDFF), 0xCD);

        // HRAM e IE.
        bus.write8(0xFF80, 0x42);
        bus.write8(0xFFFE, 0x99);
        bus.write8(0xFFFF, 0x1F);
        assert_eq!(bus.read8(0xFF80), 0x42);
        assert_eq!(bus.read8(0xFFFE), 0x99);
        assert_eq!(bus.read8(0xFFFF), 0x1F);

        // Región no usable y registros sin mapear leen 0xFF.
        bus.write8(0xFEA0, 0x12);
        assert_eq!(bus.read8(0xFEA0), 0xFF);
        assert_eq!(bus.read8(0xFF03), 0xFF);
        assert_eq!(bus.read8(0xFF7F), 0xFF);

        // IF conserva bits 5-7 a 1; STAT conserva bit 7 a 1; LY es de solo lectura; DIV se pone a 0.
        bus.write8(0xFF0F, 0x05);
        assert_eq!(bus.read8(0xFF0F), 0xE5);
        assert_eq!(bus.read8(0xFF41) & 0x80, 0x80);

        bus.ppu.ly = 144;
        bus.write8(0xFF44, 0x00);
        assert_eq!(bus.read8(0xFF44), 144);

        bus.timer.internal_counter = 0xABCD;
        bus.write8(0xFF04, 0x99);
        assert_eq!(bus.timer.internal_counter, 0);
    }

    #[test]
    fn boot_rom_overlays_first_256_bytes_until_disabled_via_ff50() {
        let mut boot = [0u8; 256];
        boot[0x00] = 0xEE;
        let mut bus = dummy_bus(Some(boot));

        assert_eq!(bus.read8(0x0000), 0xEE);
        assert_eq!(bus.read8(0x0100), 0x22);

        // Escribir 0 no desactiva la boot ROM; escribir 1 la desmapea permanentemente.
        bus.write8(0xFF50, 0x00);
        assert_eq!(bus.read8(0x0000), 0xEE);

        bus.write8(0xFF50, 0x01);
        assert_eq!(bus.read8(0x0000), 0x11);

        bus.write8(0xFF50, 0x00);
        assert_eq!(bus.read8(0x0000), 0x11);
    }

    #[test]
    fn ppu_lock_flag_controls_vram_and_oam_access() {
        let mut bus = dummy_bus(None);
        assert!(bus.ppu_memory_lock);

        // En HBlank, tanto VRAM como OAM son accesibles con el bloqueo activo.
        bus.ppu.mode = PpuMode::HBlank;
        bus.write8(0x8000, 0x33);
        bus.write8(0xFE00, 0x44);
        assert_eq!(bus.read8(0x8000), 0x33);
        assert_eq!(bus.read8(0xFE00), 0x44);

        // En Modo 2 (OAM Scan), OAM está bloqueada pero VRAM sigue accesible.
        bus.ppu.mode = PpuMode::OamScan;
        assert_eq!(bus.read8(0x8000), 0x33);
        assert_eq!(bus.read8(0xFE00), 0xFF);
        bus.write8(0xFE00, 0x88);

        // En Modo 3 (Drawing), tanto VRAM como OAM están bloqueadas.
        bus.ppu.mode = PpuMode::Drawing;
        assert_eq!(bus.read8(0x8000), 0xFF);
        assert_eq!(bus.read8(0xFE00), 0xFF);
        bus.write8(0x8000, 0x77);
        bus.write8(0xFE00, 0x99);

        // Con el LCD apagado (LCDC.7 = 0), VRAM y OAM nunca se bloquean por modo PPU.
        bus.write8(0xFF40, 0x00);
        assert_eq!(bus.read8(0x8000), 0x33);
        assert_eq!(bus.read8(0xFE00), 0x44);

        // Si se desactiva el flag manualmente, permite acceso incluso en Modo 3 con LCD encendido.
        bus.write8(0xFF40, 0x91);
        bus.ppu.mode = PpuMode::Drawing;
        bus.ppu_memory_lock = false;
        assert_eq!(bus.read8(0x8000), 0x33);
        assert_eq!(bus.read8(0xFE00), 0x44);
    }

    #[test]
    fn oam_dma_copies_160_bytes_in_160_m_cycles() {
        let mut bus = dummy_bus(None);
        for i in 0..160u16 {
            bus.write8(0xC200 + i, (i as u8).wrapping_mul(3));
        }

        bus.write8(0xFF46, 0xC2);
        assert_eq!(bus.read8(0xFF46), 0xC2);
        assert!(bus.dma_active);
        // Mientras el DMA está activo, la CPU lee 0xFF en OAM.
        assert_eq!(bus.read8(0xFE00), 0xFF);

        // 159 M-cycles (636 T-cycles): aún falta 1 byte.
        bus.tick(159 * 4);
        assert!(bus.dma_active);

        // Último M-cycle (4 T-cycles): transferencia completa de los 160 bytes.
        bus.tick(4);
        assert!(!bus.dma_active);
        // Colocamos la PPU en HBlank para leer OAM a través del bus con bloqueo activo.
        bus.ppu.mode = PpuMode::HBlank;
        for i in 0..160u16 {
            assert_eq!(bus.read8(0xFE00 + i), (i as u8).wrapping_mul(3));
        }
    }

    #[test]
    fn timer_interrupt_reaches_if_through_the_bus() {
        let mut bus = dummy_bus(None);
        bus.write8(0xFF04, 0x00); // DIV = 0
        bus.write8(0xFF06, 0x00); // TMA = 0
        bus.write8(0xFF05, 0xFF); // TIMA = 0xFF
        bus.write8(0xFF07, 0x05); // enable + bit 3 (periodo 16 T-cycles)

        // Primer flanco de bajada en el ciclo 16: TIMA desborda y queda a 0.
        bus.tick(16);
        assert_eq!(bus.read8(0xFF05), 0x00);
        assert_eq!(bus.read8(0xFF0F) & 0x04, 0);

        // 1 M-cycle después se recarga TMA y se pide la interrupción de Timer.
        bus.tick(4);
        assert_eq!(bus.read8(0xFF0F) & 0x04, 0x04);
    }

    #[test]
    fn joypad_interrupt_is_requested_when_a_selected_button_is_pressed() {
        let mut bus = dummy_bus(None);
        bus.write8(0xFF00, 0x20); // P14=0: selecciona la línea de direcciones
        bus.tick(4);
        assert_eq!(bus.read8(0xFF0F) & 0x10, 0);

        bus.joypad
            .set_button(crate::joypad::JoypadButton::Left, true);
        bus.tick(4);
        assert_eq!(bus.read8(0xFF0F) & 0x10, 0x10);

        // El flag del joypad se consume: un segundo tick no vuelve a pedirla.
        bus.interrupts.if_reg = 0xE0;
        bus.tick(4);
        assert_eq!(bus.read8(0xFF0F) & 0x10, 0);
    }
}
