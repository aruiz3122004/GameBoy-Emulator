//! API de inspección y depuración de `gb-core`.
//!
//! Permite consultar sin efectos secundarios registros de CPU, desensamblado,
//! memoria, tiles de VRAM, mapas de fondo y window, entradas OAM, registros I/O
//! y mantener un buffer circular de traza (`--trace`) sin asignaciones durante
//! el bucle de emulación.

use crate::cpu::disasm::{disassemble, disassemble_bytes, disassemble_range, DisassembledInstr};
use crate::cpu::registers::Registers;
use crate::error::GbResult;
use crate::gameboy::GameBoy;
use crate::ppu::{PpuMode, VRAM_SIZE};

/// Número total de tiles almacenados en la VRAM de DMG (`0x8000..=0x97FF`).
pub const VRAM_TILE_COUNT: usize = 384;
/// Ancho de un tile DMG en píxeles.
pub const TILE_WIDTH: usize = 8;
/// Alto de un tile DMG en píxeles.
pub const TILE_HEIGHT: usize = 8;
/// Tamaño en bytes de un tile DMG (8 filas × 2 bytes por fila).
pub const TILE_BYTES: usize = 16;
/// Ancho en tiles de los mapas de fondo y window (32×32).
pub const TILE_MAP_WIDTH: usize = 32;
/// Alto en tiles de los mapas de fondo y window (32×32).
pub const TILE_MAP_HEIGHT: usize = 32;
/// Número de sprites en OAM (`0xFE00..=0xFE9F`).
pub const OAM_ENTRY_COUNT: usize = 40;
/// Capacidad por defecto del buffer circular de `--trace`.
pub const DEFAULT_TRACE_CAPACITY: usize = 64;

/// Instantánea del estado interno de la CPU y de las interrupciones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSnapshot {
    pub regs: Registers,
    pub ime: bool,
    pub ei_pending: bool,
    pub halted: bool,
    pub halt_bug: bool,
    pub ie: u8,
    pub if_reg: u8,
}

/// Área de memoria de un mapa de tiles en VRAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileMapArea {
    /// Mapa situado en `0x9800..=0x9BFF`.
    Map9800,
    /// Mapa situado en `0x9C00..=0x9FFF`.
    Map9C00,
}

/// Instantánea de un mapa de tiles de 32×32 (fondo o window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileMapSnapshot {
    /// Dirección base en VRAM (`0x9800` o `0x9C00`).
    pub base_addr: u16,
    /// `true` si el LCDC usa direccionamiento sin signo (`0x8000`), `false` si usa con signo (`0x8800`).
    pub unsigned_tile_data: bool,
    /// Los 1024 índices de tile (32 filas × 32 columnas).
    pub entries: [u8; TILE_MAP_WIDTH * TILE_MAP_HEIGHT],
}

/// Entrada decodificada de la tabla OAM (4 bytes por sprite).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OamEntry {
    /// Índice del sprite en OAM (`0..=39`).
    pub index: u8,
    /// Posición Y en pantalla + 16 (byte 0).
    pub y: u8,
    /// Posición X en pantalla + 8 (byte 1).
    pub x: u8,
    /// Índice de tile (byte 2).
    pub tile: u8,
    /// Byte de atributos crudo (byte 3).
    pub attrs: u8,
    /// Bit 7: prioridad detrás de colores 1..=3 del fondo/window.
    pub bg_priority: bool,
    /// Bit 6: volteo vertical.
    pub flip_y: bool,
    /// Bit 5: volteo horizontal.
    pub flip_x: bool,
    /// Bit 4: `false` = OBP0, `true` = OBP1.
    pub palette_obp1: bool,
}

/// Instantánea de los registros de E/S principales de la Game Boy DMG.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoSnapshot {
    pub p1: u8,
    pub sb: u8,
    pub sc: u8,
    pub div: u8,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    pub if_reg: u8,
    pub ie: u8,
    pub lcdc: u8,
    pub stat: u8,
    pub scy: u8,
    pub scx: u8,
    pub ly: u8,
    pub lyc: u8,
    pub dma: u8,
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub wy: u8,
    pub wx: u8,
    pub ppu_mode: PpuMode,
    pub nr50: u8,
    pub nr51: u8,
    pub nr52: u8,
}

/// Entrada compacta del buffer circular de `--trace` (sin asignaciones en el heap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceEntry {
    pub pc: u16,
    pub bytes: [u8; 3],
    pub regs: Registers,
}

impl TraceEntry {
    /// Formatea la entrada con dirección, desensamblado y registros principales.
    #[must_use]
    pub fn format_line(&self) -> String {
        let instr = disassemble_bytes(self.pc, self.bytes);
        format!(
            "{:04X}: {:<18} | A:{:02X} F:{:02X} BC:{:04X} DE:{:04X} HL:{:04X} SP:{:04X}",
            self.pc,
            instr.mnemonic,
            self.regs.a,
            self.regs.f(),
            self.regs.bc(),
            self.regs.de(),
            self.regs.hl(),
            self.regs.sp
        )
    }
}

/// Buffer circular de tamaño fijo con las últimas N instrucciones ejecutadas.
///
/// Toda la memoria se reserva al construir el buffer; `record` nunca asigna en el heap.
#[derive(Debug, Clone)]
pub struct TraceBuffer {
    entries: Vec<TraceEntry>,
    capacity: usize,
    next_write: usize,
    len: usize,
}

impl TraceBuffer {
    /// Crea un buffer circular con capacidad para `capacity` instrucciones (mínimo 1).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        let dummy = TraceEntry {
            pc: 0,
            bytes: [0; 3],
            regs: Registers::new_boot_rom(),
        };
        Self {
            entries: vec![dummy; cap],
            capacity: cap,
            next_write: 0,
            len: 0,
        }
    }

    /// Registra la instrucción que está a punto de ejecutarse en `gb` sin reservar memoria.
    pub fn record(&mut self, gb: &GameBoy) {
        let pc = gb.cpu.regs.pc;
        let entry = TraceEntry {
            pc,
            bytes: [
                gb.bus.peek8(pc),
                gb.bus.peek8(pc.wrapping_add(1)),
                gb.bus.peek8(pc.wrapping_add(2)),
            ],
            regs: gb.cpu.regs,
        };
        self.entries[self.next_write] = entry;
        self.next_write = (self.next_write + 1) % self.capacity;
        if self.len < self.capacity {
            self.len += 1;
        }
    }

    /// Vacía el buffer conservando su memoria ya reservada.
    pub fn clear(&mut self) {
        self.next_write = 0;
        self.len = 0;
    }

    /// Devuelve el número de instrucciones almacenadas actualmente.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Indica si el buffer aún no contiene instrucciones.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Devuelve las instrucciones almacenadas en orden cronológico (de más antigua a más reciente).
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<TraceEntry> {
        let count = self.len.min(limit);
        let mut out = Vec::with_capacity(count);
        // Índice de la entrada más antigua que queremos devolver.
        let start = (self.next_write + self.capacity - count) % self.capacity;
        for i in 0..count {
            let idx = (start + i) % self.capacity;
            out.push(self.entries[idx]);
        }
        out
    }

    /// Formatea todas las entradas almacenadas en orden cronológico (una por línea).
    #[must_use]
    pub fn format_all(&self) -> Vec<String> {
        self.recent(self.len)
            .into_iter()
            .map(|entry| entry.format_line())
            .collect()
    }
}

/// Decodifica un tile de 8×8 píxeles (valores de color `0..=3`) desde el buffer de VRAM.
///
/// Devuelve `None` si `tile_index >= 384`.
#[must_use]
pub fn decode_tile(
    vram: &[u8; VRAM_SIZE],
    tile_index: usize,
) -> Option<[[u8; TILE_WIDTH]; TILE_HEIGHT]> {
    if tile_index >= VRAM_TILE_COUNT {
        return None;
    }
    let base = tile_index * TILE_BYTES;
    let mut pixels = [[0u8; TILE_WIDTH]; TILE_HEIGHT];
    for (row, pixel_row) in pixels.iter_mut().enumerate() {
        let lo = vram[base + row * 2];
        let hi = vram[base + row * 2 + 1];
        for (col, pixel) in pixel_row.iter_mut().enumerate() {
            let bit = 7 - col;
            let color_lo = (lo >> bit) & 1;
            let color_hi = (hi >> bit) & 1;
            *pixel = (color_hi << 1) | color_lo;
        }
    }
    Some(pixels)
}

impl GameBoy {
    /// Devuelve una instantánea completa de los registros y estado de la CPU.
    #[must_use]
    pub fn cpu_snapshot(&self) -> CpuSnapshot {
        CpuSnapshot {
            regs: self.cpu.regs,
            ime: self.cpu.ime,
            ei_pending: self.cpu.ei_pending,
            halted: self.cpu.halted,
            halt_bug: self.cpu.halt_bug,
            ie: self.bus.interrupts.ie,
            if_reg: self.bus.interrupts.if_reg,
        }
    }

    /// Lee un byte de cualquier dirección sin efectos secundarios ni bloqueos de PPU/DMA.
    #[must_use]
    pub fn peek8(&self, addr: u16) -> u8 {
        self.bus.peek8(addr)
    }

    /// Lee `len` bytes consecutivos empezando en `start` (sin efectos secundarios).
    #[must_use]
    pub fn read_memory_slice(&self, start: u16, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        for offset in 0..len {
            let addr = start.wrapping_add(offset as u16);
            out.push(self.bus.peek8(addr));
        }
        out
    }

    /// Desensambla la instrucción ubicada en `addr`.
    pub fn disassemble_at(&self, addr: u16) -> GbResult<DisassembledInstr> {
        disassemble(&self.bus, addr)
    }

    /// Desensambla `count` instrucciones consecutivas empezando en `start`.
    #[must_use]
    pub fn disassemble_range(&self, start: u16, count: usize) -> Vec<DisassembledInstr> {
        disassemble_range(&self.bus, start, count)
    }

    /// Decodifica el tile `tile_index` (`0..=383`) de la VRAM en una matriz 8×8 de tonos `0..=3`.
    #[must_use]
    pub fn decode_tile(&self, tile_index: usize) -> Option<[[u8; TILE_WIDTH]; TILE_HEIGHT]> {
        decode_tile(&self.bus.ppu.vram, tile_index)
    }

    /// Decodifica los 384 tiles de VRAM (útil para visores gráficos y paneles web).
    #[must_use]
    pub fn decode_all_tiles(&self) -> Vec<[[u8; TILE_WIDTH]; TILE_HEIGHT]> {
        let mut tiles = Vec::with_capacity(VRAM_TILE_COUNT);
        for idx in 0..VRAM_TILE_COUNT {
            if let Some(tile) = decode_tile(&self.bus.ppu.vram, idx) {
                tiles.push(tile);
            }
        }
        tiles
    }

    /// Devuelve el mapa de tiles de 32×32 actualmente seleccionado para el fondo (LCDC bit 3).
    #[must_use]
    pub fn bg_tile_map(&self) -> TileMapSnapshot {
        let area = if (self.bus.ppu.lcdc & (1 << 3)) != 0 {
            TileMapArea::Map9C00
        } else {
            TileMapArea::Map9800
        };
        self.tile_map(area)
    }

    /// Devuelve el mapa de tiles de 32×32 actualmente seleccionado para el window (LCDC bit 6).
    #[must_use]
    pub fn window_tile_map(&self) -> TileMapSnapshot {
        let area = if (self.bus.ppu.lcdc & (1 << 6)) != 0 {
            TileMapArea::Map9C00
        } else {
            TileMapArea::Map9800
        };
        self.tile_map(area)
    }

    /// Devuelve el mapa de tiles de 32×32 de la región indicada (`0x9800` o `0x9C00`).
    #[must_use]
    pub fn tile_map(&self, area: TileMapArea) -> TileMapSnapshot {
        let (base_addr, vram_offset) = match area {
            TileMapArea::Map9800 => (0x9800u16, 0x1800usize),
            TileMapArea::Map9C00 => (0x9C00u16, 0x1C00usize),
        };
        let mut entries = [0u8; TILE_MAP_WIDTH * TILE_MAP_HEIGHT];
        let map_len = TILE_MAP_WIDTH * TILE_MAP_HEIGHT;
        entries.copy_from_slice(&self.bus.ppu.vram[vram_offset..vram_offset + map_len]);
        TileMapSnapshot {
            base_addr,
            unsigned_tile_data: (self.bus.ppu.lcdc & (1 << 4)) != 0,
            entries,
        }
    }

    /// Devuelve las 40 entradas de sprites de la tabla OAM decodificadas.
    #[must_use]
    pub fn oam_entries(&self) -> [OamEntry; OAM_ENTRY_COUNT] {
        let mut entries = [OamEntry {
            index: 0,
            y: 0,
            x: 0,
            tile: 0,
            attrs: 0,
            bg_priority: false,
            flip_y: false,
            flip_x: false,
            palette_obp1: false,
        }; OAM_ENTRY_COUNT];

        for (i, entry) in entries.iter_mut().enumerate() {
            let base = i * 4;
            let y = self.bus.ppu.oam[base];
            let x = self.bus.ppu.oam[base + 1];
            let tile = self.bus.ppu.oam[base + 2];
            let attrs = self.bus.ppu.oam[base + 3];
            *entry = OamEntry {
                index: i as u8,
                y,
                x,
                tile,
                attrs,
                bg_priority: (attrs & (1 << 7)) != 0,
                flip_y: (attrs & (1 << 6)) != 0,
                flip_x: (attrs & (1 << 5)) != 0,
                palette_obp1: (attrs & (1 << 4)) != 0,
            };
        }
        entries
    }

    /// Devuelve una instantánea de los registros de E/S principales (PPU, Timer, Joypad, Serial, APU, IRQs).
    #[must_use]
    pub fn io_snapshot(&self) -> IoSnapshot {
        IoSnapshot {
            p1: self.bus.peek8(0xFF00),
            sb: self.bus.peek8(0xFF01),
            sc: self.bus.peek8(0xFF02),
            div: self.bus.peek8(0xFF04),
            tima: self.bus.peek8(0xFF05),
            tma: self.bus.peek8(0xFF06),
            tac: self.bus.peek8(0xFF07),
            if_reg: self.bus.peek8(0xFF0F),
            ie: self.bus.peek8(0xFFFF),
            lcdc: self.bus.peek8(0xFF40),
            stat: self.bus.peek8(0xFF41),
            scy: self.bus.peek8(0xFF42),
            scx: self.bus.peek8(0xFF43),
            ly: self.bus.peek8(0xFF44),
            lyc: self.bus.peek8(0xFF45),
            dma: self.bus.peek8(0xFF46),
            bgp: self.bus.peek8(0xFF47),
            obp0: self.bus.peek8(0xFF48),
            obp1: self.bus.peek8(0xFF49),
            wy: self.bus.peek8(0xFF4A),
            wx: self.bus.peek8(0xFF4B),
            ppu_mode: self.bus.ppu.mode,
            nr50: self.bus.peek8(0xFF24),
            nr51: self.bus.peek8(0xFF25),
            nr52: self.bus.peek8(0xFF26),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};

    fn test_gb(program: &[u8]) -> GameBoy {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        rom[0x0100..0x0100 + program.len()].copy_from_slice(program);
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        GameBoy::new(rom, None, None).expect("ROM de prueba válida")
    }

    #[test]
    fn decode_tile_extracts_2bpp_pixels() {
        let mut gb = test_gb(&[0x00]);
        // Fila 0 del tile 1: lo = 0b1010_0000, hi = 0b1100_0000 -> colores [3, 2, 1, 0, 0, 0, 0, 0].
        gb.bus.ppu.vram[16] = 0b1010_0000;
        gb.bus.ppu.vram[17] = 0b1100_0000;

        let tile = gb.decode_tile(1).expect("tile 1 válido");
        assert_eq!(tile[0], [3, 2, 1, 0, 0, 0, 0, 0]);
        assert!(gb.decode_tile(VRAM_TILE_COUNT).is_none());
    }

    #[test]
    fn oam_and_tile_map_snapshots_reflect_memory() {
        let mut gb = test_gb(&[0x00]);
        gb.bus.ppu.oam[0] = 32;
        gb.bus.ppu.oam[1] = 16;
        gb.bus.ppu.oam[2] = 0x2A;
        gb.bus.ppu.oam[3] = 0b1111_0000;

        let oam = gb.oam_entries();
        assert_eq!(oam[0].y, 32);
        assert_eq!(oam[0].x, 16);
        assert_eq!(oam[0].tile, 0x2A);
        assert!(oam[0].bg_priority);
        assert!(oam[0].flip_y);
        assert!(oam[0].flip_x);
        assert!(oam[0].palette_obp1);

        gb.bus.ppu.vram[0x1800] = 0x77;
        let bg = gb.bg_tile_map();
        assert_eq!(bg.base_addr, 0x9800);
        assert!(bg.unsigned_tile_data);
        assert_eq!(bg.entries[0], 0x77);
    }

    #[test]
    fn trace_buffer_wraps_in_chronological_order() {
        // 0100: NOP, 0101: INC A, 0102: DEC A, 0103: NOP
        let mut gb = test_gb(&[0x00, 0x3C, 0x3D, 0x00]);
        let mut trace = TraceBuffer::new(2);

        for _ in 0..4 {
            trace.record(&gb);
            gb.step().expect("paso válido");
        }

        assert_eq!(trace.len(), 2);
        let lines = trace.format_all();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("0102: DEC A"));
        assert!(lines[1].starts_with("0103: NOP"));
    }

    #[test]
    fn bus_write_tracking_records_memory_writes_for_watchpoints() {
        // 0100: LD A,0x42 ; 0102: LD (0xC000),A
        let mut gb = test_gb(&[0x3E, 0x42, 0xEA, 0x00, 0xC0]);
        gb.bus.track_writes = true;

        gb.bus.clear_write_log();
        gb.step().expect("LD A,0x42");
        assert!(gb.bus.last_writes().is_empty());

        gb.bus.clear_write_log();
        gb.step().expect("LD (0xC000),A");
        assert_eq!(gb.bus.last_writes(), &[(0xC000, 0x42)]);
    }
}
