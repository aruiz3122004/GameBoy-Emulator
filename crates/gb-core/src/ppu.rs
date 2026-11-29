//! Unidad de procesamiento gráfico (PPU) de Game Boy DMG: 160x144 píxeles y 4 tonos.
//!
//! Implementación por línea de escaneo (scanline):
//! - 154 líneas por frame (`0..=143` visibles, `144..=153` VBlank) de 456 T-cycles cada una.
//! - Modos por línea visible: Modo 2 (OAM Scan, 80 T), Modo 3 (Drawing, 172 T) y Modo 0 (HBlank, 204 T).
//! - Registro STAT con señal interna combinada ("línea OR"): solo pide interrupción en flanco de subida.
//! - Fondo (SCX/SCY), Window con contador de línea interno propio y Sprites (8x8/8x16, máx. 10/línea).

use crate::interrupts::{Interrupt, Interrupts};

/// Ancho visible de la pantalla LCD en píxeles.
pub const SCREEN_WIDTH: usize = 160;
/// Alto visible de la pantalla LCD en píxeles.
pub const SCREEN_HEIGHT: usize = 144;
/// Tamaño de la Video RAM en DMG (8 KiB en 0x8000..=0x9FFF).
pub const VRAM_SIZE: usize = 8 * 1024;
/// Tamaño de la Object Attribute Memory (160 bytes, 40 sprites en 0xFE00..=0xFE9F).
pub const OAM_SIZE: usize = 160;

/// Duración fija de una línea de escaneo completa en T-cycles.
const TCYCLES_PER_LINE: u32 = 456;
/// Duración del Modo 2 (OAM Scan) en T-cycles.
const OAM_SCAN_CYCLES: u32 = 80;
/// Duración fija inicial del Modo 3 (Drawing) en T-cycles.
const DRAWING_CYCLES: u32 = 172;
/// Ciclo dentro de la línea en el que termina el Modo 3 y empieza HBlank (80 + 172).
const MODE3_END_CYCLES: u32 = OAM_SCAN_CYCLES + DRAWING_CYCLES;
/// Número de líneas visibles antes de entrar en VBlank.
const VISIBLE_LINES: u8 = 144;
/// Número total de líneas por frame (144 visibles + 10 de VBlank).
const TOTAL_LINES: u8 = 154;
/// Máximo de entradas OAM en memoria y máximo seleccionable por línea.
const OAM_SPRITE_COUNT: usize = 40;
const MAX_SPRITES_PER_LINE: usize = 10;

// Bits del registro de control LCDC (0xFF40).
const LCDC_BG_WIN_ENABLE: u8 = 1 << 0;
const LCDC_OBJ_ENABLE: u8 = 1 << 1;
const LCDC_OBJ_SIZE: u8 = 1 << 2;
const LCDC_BG_MAP: u8 = 1 << 3;
const LCDC_TILE_DATA: u8 = 1 << 4;
const LCDC_WIN_ENABLE: u8 = 1 << 5;
const LCDC_WIN_MAP: u8 = 1 << 6;
const LCDC_ENABLE: u8 = 1 << 7;

// Bits de habilitación de interrupción en STAT (0xFF41).
const STAT_HBLANK_INT: u8 = 1 << 3;
const STAT_VBLANK_INT: u8 = 1 << 4;
const STAT_OAM_INT: u8 = 1 << 5;
const STAT_LYC_INT: u8 = 1 << 6;
const STAT_WRITABLE_MASK: u8 = 0x78;

// Atributos de cada sprite en el byte 3 de su entrada OAM.
const OBJ_PALETTE_OBP1: u8 = 1 << 4;
const OBJ_FLIP_X: u8 = 1 << 5;
const OBJ_FLIP_Y: u8 = 1 << 6;
const OBJ_BG_PRIORITY: u8 = 1 << 7;

/// Copia compacta en pila de un sprite seleccionado durante el escaneo OAM de una línea.
#[derive(Clone, Copy, Default)]
struct SpriteCandidate {
    y_pos: u8,
    x_pos: u8,
    tile_index: u8,
    attrs: u8,
}

/// Modos de estado internos de la PPU durante cada línea de escaneo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PpuMode {
    /// Modo 0: Horizontal Blank.
    HBlank = 0,
    /// Modo 1: Vertical Blank (líneas 144..=153).
    VBlank = 1,
    /// Modo 2: Escaneo de OAM (80 T-cycles).
    OamScan = 2,
    /// Modo 3: Transferencia de píxeles al LCD.
    Drawing = 3,
}

/// Estado completo de la PPU (VRAM, OAM, registros LCD y framebuffer de salida).
pub struct Ppu {
    pub vram: [u8; VRAM_SIZE],
    pub oam: [u8; OAM_SIZE],
    pub mode: PpuMode,
    pub line_cycles: u32,
    pub ly: u8,
    /// LCD Control (`0xFF40`).
    pub lcdc: u8,
    /// Bits escribibles (3..=6) del registro LCD Status (`0xFF41`).
    pub stat: u8,
    /// Scroll Y del fondo (`0xFF42`).
    pub scy: u8,
    /// Scroll X del fondo (`0xFF43`).
    pub scx: u8,
    /// Línea de comparación LY Compare (`0xFF45`).
    pub lyc: u8,
    /// Paleta del fondo y window (`0xFF47`).
    pub bgp: u8,
    /// Paleta 0 de sprites (`0xFF48`).
    pub obp0: u8,
    /// Paleta 1 de sprites (`0xFF49`).
    pub obp1: u8,
    /// Posición Y de inicio del window (`0xFF4A`).
    pub wy: u8,
    /// Posición X + 7 del window (`0xFF4B`).
    pub wx: u8,
    /// Contador interno de línea exclusivo del window (solo avanza cuando el window dibuja).
    window_line_counter: u8,
    /// Se activa durante el frame en cuanto `LY == WY` se cumple en una línea visible.
    wy_triggered: bool,
    /// Último estado de la señal OR de STAT para detectar únicamente flancos de subida.
    stat_irq_line: bool,
    ///Última coincidencia `LY == LYC` (se congela mientras el LCD está apagado).
    lyc_flag: bool,
    /// Petición STAT producida al escribir registros (`LCDC`, `STAT` o `LYC`), consumida por el Bus.
    stat_interrupt_pending: bool,
    frame_buffer: [u8; SCREEN_WIDTH * SCREEN_HEIGHT],
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    /// Crea la PPU en su estado inicial post-boot DMG (según Pan Docs).
    #[must_use]
    pub fn new() -> Self {
        Self {
            vram: [0; VRAM_SIZE],
            oam: [0; OAM_SIZE],
            mode: PpuMode::OamScan,
            line_cycles: 0,
            ly: 0,
            lcdc: 0x91,
            stat: 0x00,
            scy: 0x00,
            scx: 0x00,
            lyc: 0x00,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0x00,
            wx: 0x00,
            window_line_counter: 0,
            wy_triggered: false,
            stat_irq_line: false,
            lyc_flag: true,
            stat_interrupt_pending: false,
            frame_buffer: [0; SCREEN_WIDTH * SCREEN_HEIGHT],
        }
    }

    /// Indica si el LCD está encendido (`LCDC` bit 7 = 1).
    #[must_use]
    pub const fn is_lcd_enabled(&self) -> bool {
        (self.lcdc & LCDC_ENABLE) != 0
    }

    /// Extrae la petición de interrupción STAT generada por escrituras en registros LCD.
    pub fn take_stat_interrupt(&mut self) -> bool {
        let pending = self.stat_interrupt_pending;
        self.stat_interrupt_pending = false;
        pending
    }

    /// Avanza la PPU `t_cycles` ciclos y solicita interrupciones VBlank o STAT si procede.
    pub fn tick(&mut self, t_cycles: u32, interrupts: &mut Interrupts) {
        if self.take_stat_interrupt() {
            interrupts.request(Interrupt::LcdStat);
        }
        if !self.is_lcd_enabled() {
            return;
        }

        let mut remaining = t_cycles;
        while remaining > 0 {
            let next_boundary = if self.ly < VISIBLE_LINES {
                if self.line_cycles < OAM_SCAN_CYCLES {
                    OAM_SCAN_CYCLES
                } else if self.line_cycles < MODE3_END_CYCLES {
                    MODE3_END_CYCLES
                } else {
                    TCYCLES_PER_LINE
                }
            } else {
                TCYCLES_PER_LINE
            };

            let needed = next_boundary.saturating_sub(self.line_cycles);
            if remaining < needed {
                self.line_cycles += remaining;
                break;
            }

            self.line_cycles += needed;
            remaining -= needed;

            if self.ly < VISIBLE_LINES {
                if self.line_cycles == OAM_SCAN_CYCLES {
                    if self.ly == self.wy {
                        self.wy_triggered = true;
                    }
                    self.mode = PpuMode::Drawing;
                    if self.evaluate_stat_line() {
                        interrupts.request(Interrupt::LcdStat);
                    }
                } else if self.line_cycles == MODE3_END_CYCLES {
                    self.render_scanline();
                    self.mode = PpuMode::HBlank;
                    if self.evaluate_stat_line() {
                        interrupts.request(Interrupt::LcdStat);
                    }
                } else if self.line_cycles >= TCYCLES_PER_LINE {
                    self.advance_line(interrupts);
                }
            } else if self.line_cycles >= TCYCLES_PER_LINE {
                self.advance_line(interrupts);
            }
        }
    }

    /// Devuelve una referencia al framebuffer actual (valores de paleta 0..=3 por píxel).
    #[must_use]
    pub fn framebuffer(&self) -> &[u8; SCREEN_WIDTH * SCREEN_HEIGHT] {
        &self.frame_buffer
    }

    /// Lee un registro de vídeo (`0xFF40..=0xFF4B`).
    #[must_use]
    pub fn read_reg(&self, addr: u16) -> u8 {
        match addr {
            0xFF40 => self.lcdc,
            0xFF41 => {
                let coincidence = if self.is_lcd_enabled() {
                    self.ly == self.lyc
                } else {
                    self.lyc_flag
                };
                let mode_bits = if self.is_lcd_enabled() {
                    self.mode as u8
                } else {
                    0
                };
                0x80 | (self.stat & STAT_WRITABLE_MASK) | (u8::from(coincidence) << 2) | mode_bits
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => self.ly,
            0xFF45 => self.lyc,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            _ => 0xFF,
        }
    }

    /// Escribe en un registro de vídeo (`0xFF40..=0xFF4B`).
    pub fn write_reg(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF40 => self.write_lcdc(val),
            0xFF41 => {
                self.stat = val & STAT_WRITABLE_MASK;
                if self.evaluate_stat_line() {
                    self.stat_interrupt_pending = true;
                }
            }
            0xFF42 => self.scy = val,
            0xFF43 => self.scx = val,
            0xFF44 => {}
            0xFF45 => {
                self.lyc = val;
                if self.evaluate_stat_line() {
                    self.stat_interrupt_pending = true;
                }
            }
            0xFF47 => self.bgp = val,
            0xFF48 => self.obp0 = val,
            0xFF49 => self.obp1 = val,
            0xFF4A => self.wy = val,
            0xFF4B => self.wx = val,
            _ => {}
        }
    }

    /// Gestiona el encendido y apagado del controlador LCD al escribir en `LCDC` (`0xFF40`).
    fn write_lcdc(&mut self, val: u8) {
        let was_enabled = self.is_lcd_enabled();
        self.lcdc = val;
        let now_enabled = self.is_lcd_enabled();

        if was_enabled && !now_enabled {
            // Al apagar el LCD: LY=0, modo 0, línea STAT baja y pantalla en blanco (tono 0).
            self.lyc_flag = self.ly == self.lyc;
            self.ly = 0;
            self.line_cycles = 0;
            self.mode = PpuMode::HBlank;
            self.window_line_counter = 0;
            self.wy_triggered = false;
            self.stat_irq_line = false;
            self.frame_buffer.fill(0);
        } else if !was_enabled && now_enabled {
            // Al encender el LCD: comienza en línea 0, ciclo 0 y reevalúa STAT.
            self.ly = 0;
            self.line_cycles = 0;
            self.mode = PpuMode::OamScan;
            self.window_line_counter = 0;
            self.wy_triggered = self.wy == 0;
            if self.evaluate_stat_line() {
                self.stat_interrupt_pending = true;
            }
        }
    }

    /// Pasa a la siguiente línea de escaneo tras completar 456 T-cycles.
    fn advance_line(&mut self, interrupts: &mut Interrupts) {
        self.line_cycles = 0;
        self.ly = self.ly.wrapping_add(1);

        if self.ly == VISIBLE_LINES {
            // Entrada en VBlank (línea 144): reinicia estado del window y pide IF bit 0.
            self.mode = PpuMode::VBlank;
            self.window_line_counter = 0;
            self.wy_triggered = false;
            interrupts.request(Interrupt::VBlank);
        } else if self.ly >= TOTAL_LINES {
            // Fin del frame tras la línea 153: vuelve a la línea 0 en OAM Scan.
            self.ly = 0;
            self.mode = PpuMode::OamScan;
            if self.ly == self.wy {
                self.wy_triggered = true;
            }
        } else if self.ly < VISIBLE_LINES {
            // Nueva línea visible (1..=143) en OAM Scan.
            self.mode = PpuMode::OamScan;
            if self.ly == self.wy {
                self.wy_triggered = true;
            }
        }

        if self.evaluate_stat_line() {
            interrupts.request(Interrupt::LcdStat);
        }
    }

    /// Calcula la señal combinada OR de STAT y devuelve `true` solo en su flanco de subida (0 -> 1).
    fn evaluate_stat_line(&mut self) -> bool {
        if !self.is_lcd_enabled() {
            self.stat_irq_line = false;
            return false;
        }

        let coincidence = self.ly == self.lyc;
        self.lyc_flag = coincidence;

        let signal = (coincidence && (self.stat & STAT_LYC_INT) != 0)
            || (self.mode == PpuMode::OamScan && (self.stat & STAT_OAM_INT) != 0)
            || (self.mode == PpuMode::VBlank && (self.stat & STAT_VBLANK_INT) != 0)
            || (self.mode == PpuMode::HBlank && (self.stat & STAT_HBLANK_INT) != 0);

        let rising_edge = !self.stat_irq_line && signal;
        self.stat_irq_line = signal;
        rising_edge
    }

    /// Renderiza en el framebuffer la línea visible actual `self.ly` (fondo, window y sprites).
    fn render_scanline(&mut self) {
        if self.ly >= VISIBLE_LINES {
            return;
        }
        if self.ly == self.wy {
            self.wy_triggered = true;
        }

        let line_offset = usize::from(self.ly) * SCREEN_WIDTH;
        // Guardamos el índice de color crudo (0..=3) de fondo/window antes de la paleta BGP,
        // porque la prioridad de los sprites depende de si este índice es 0 o 1..=3.
        let mut bg_color_ids = [0u8; SCREEN_WIDTH];

        let bg_win_enabled = (self.lcdc & LCDC_BG_WIN_ENABLE) != 0;
        let window_enabled = bg_win_enabled && (self.lcdc & LCDC_WIN_ENABLE) != 0;
        let win_start_x = i16::from(self.wx) - 7;
        let mut window_drawn_on_line = false;

        if bg_win_enabled {
            let bg_map_base: usize = if (self.lcdc & LCDC_BG_MAP) != 0 {
                0x1C00
            } else {
                0x1800
            };
            let win_map_base: usize = if (self.lcdc & LCDC_WIN_MAP) != 0 {
                0x1C00
            } else {
                0x1800
            };
            let unsigned_tiles = (self.lcdc & LCDC_TILE_DATA) != 0;
            let bg_y = self.ly.wrapping_add(self.scy);
            let win_y = self.window_line_counter;

            for (x, bg_id_slot) in bg_color_ids.iter_mut().enumerate() {
                let screen_x = x as i16;
                let color_id = if window_enabled && self.wy_triggered && screen_x >= win_start_x {
                    window_drawn_on_line = true;
                    let win_x = (screen_x - win_start_x) as usize;
                    self.fetch_bg_or_win_pixel(
                        win_map_base,
                        win_x,
                        usize::from(win_y),
                        unsigned_tiles,
                    )
                } else {
                    let bg_x = (x as u8).wrapping_add(self.scx);
                    self.fetch_bg_or_win_pixel(
                        bg_map_base,
                        usize::from(bg_x),
                        usize::from(bg_y),
                        unsigned_tiles,
                    )
                };

                *bg_id_slot = color_id;
                self.frame_buffer[line_offset + x] = Self::apply_palette(self.bgp, color_id);
            }
        } else {
            // En DMG, LCDC.0 = 0 apaga tanto fondo como window: el índice crudo queda a 0
            // y la salida muestra el color 0 de BGP.
            let shade0 = Self::apply_palette(self.bgp, 0);
            for x in 0..SCREEN_WIDTH {
                self.frame_buffer[line_offset + x] = shade0;
            }
        }

        if window_drawn_on_line {
            self.window_line_counter = self.window_line_counter.wrapping_add(1);
        }

        if (self.lcdc & LCDC_OBJ_ENABLE) != 0 {
            self.render_sprites_on_line(line_offset, &bg_color_ids);
        }
    }

    /// Obtiene el color crudo `0..=3` de un píxel del mapa de tiles de fondo o window.
    fn fetch_bg_or_win_pixel(
        &self,
        map_base: usize,
        pixel_x: usize,
        pixel_y: usize,
        unsigned_tiles: bool,
    ) -> u8 {
        let tile_col = (pixel_x / 8) & 0x1F;
        let tile_row = (pixel_y / 8) & 0x1F;
        let tile_index = self.vram[map_base + tile_row * 32 + tile_col];

        let tile_vram_addr = if unsigned_tiles {
            // Modo 0x8000 sin signo: tiles 0..=255 en 0x0000..=0x1FF0 de VRAM.
            usize::from(tile_index) * 16
        } else {
            // Modo 0x8800 con signo: el índice 0 apunta a 0x9000 (offset 0x1000 en VRAM).
            let signed_index = i32::from(tile_index as i8);
            (0x1000_i32 + signed_index * 16) as usize
        };

        let row_in_tile = pixel_y & 7;
        let col_in_tile = pixel_x & 7;
        self.decode_tile_pixel(tile_vram_addr, row_in_tile, col_in_tile)
    }

    /// Selecciona hasta 10 sprites en orden de OAM y los mezcla sobre la línea actual.
    fn render_sprites_on_line(&mut self, line_offset: usize, bg_color_ids: &[u8; SCREEN_WIDTH]) {
        let sprite_height: i16 = if (self.lcdc & LCDC_OBJ_SIZE) != 0 {
            16
        } else {
            8
        };
        let ly_i16 = i16::from(self.ly);

        // Fase de selección (OAM Scan): máximo 10 sprites cuya Y intercepta LY,
        // respetando el orden de OAM incluso si X = 0 o está fuera de pantalla.
        let mut selected = [SpriteCandidate::default(); MAX_SPRITES_PER_LINE];
        let mut count = 0;

        for idx in 0..OAM_SPRITE_COUNT {
            let base = idx * 4;
            let y_pos = self.oam[base];
            let sprite_top = i16::from(y_pos) - 16;

            if ly_i16 >= sprite_top && ly_i16 < sprite_top + sprite_height {
                selected[count] = SpriteCandidate {
                    y_pos,
                    x_pos: self.oam[base + 1],
                    tile_index: self.oam[base + 2],
                    attrs: self.oam[base + 3],
                };
                count += 1;
                if count == MAX_SPRITES_PER_LINE {
                    break;
                }
            }
        }

        if count == 0 {
            return;
        }

        // Para cada píxel X elegimos primero el sprite opaco ganador:
        // gana el de menor coordenada X; en empate, el de menor índice OAM
        // (como `selected` ya está en orden OAM ascendente, basta usar `<` estricto).
        for (x, &bg_color_id) in bg_color_ids.iter().enumerate() {
            let screen_x = x as i16;
            let mut winner: Option<(u8, u8, u8)> = None; // (x_pos, color_id, attrs)

            for sprite in &selected[..count] {
                let sprite_left = i16::from(sprite.x_pos) - 8;
                if screen_x < sprite_left || screen_x >= sprite_left + 8 {
                    continue;
                }

                // Si ya tenemos un ganador con menor o igual X (y menor índice OAM), no puede perder.
                if let Some((best_x, _, _)) = winner {
                    if sprite.x_pos >= best_x {
                        continue;
                    }
                }

                let color_id = self.fetch_sprite_pixel(*sprite, ly_i16, screen_x, sprite_height);
                // El color 0 siempre es transparente en los sprites, al margen de OBP0/OBP1.
                if color_id != 0 {
                    winner = Some((sprite.x_pos, color_id, sprite.attrs));
                }
            }

            if let Some((_, obj_color_id, attrs)) = winner {
                let hidden_behind_bg = (attrs & OBJ_BG_PRIORITY) != 0 && bg_color_id != 0;
                if !hidden_behind_bg {
                    let palette = if (attrs & OBJ_PALETTE_OBP1) != 0 {
                        self.obp1
                    } else {
                        self.obp0
                    };
                    self.frame_buffer[line_offset + x] = Self::apply_palette(palette, obj_color_id);
                }
            }
        }
    }

    /// Obtiene el color crudo `0..=3` de un píxel concreto dentro de un sprite 8x8 u 8x16.
    fn fetch_sprite_pixel(
        &self,
        sprite: SpriteCandidate,
        ly: i16,
        screen_x: i16,
        sprite_height: i16,
    ) -> u8 {
        let sprite_top = i16::from(sprite.y_pos) - 16;
        let sprite_left = i16::from(sprite.x_pos) - 8;

        let mut row = (ly - sprite_top) as usize;
        if (sprite.attrs & OBJ_FLIP_Y) != 0 {
            row = (sprite_height as usize - 1) - row;
        }

        let mut col = (screen_x - sprite_left) as usize;
        if (sprite.attrs & OBJ_FLIP_X) != 0 {
            col = 7 - col;
        }

        let (tile_index, row_in_tile) = if sprite_height == 16 {
            // En modo 8x16 se ignora el bit 0 del índice de tile: par arriba, impar abajo.
            let base_tile = sprite.tile_index & 0xFE;
            if row < 8 {
                (base_tile, row)
            } else {
                (base_tile | 0x01, row - 8)
            }
        } else {
            (sprite.tile_index, row)
        };

        let tile_vram_addr = usize::from(tile_index) * 16;
        self.decode_tile_pixel(tile_vram_addr, row_in_tile, col)
    }

    /// Decodifica un píxel 2bpp (`0..=3`) a partir del offset del tile en VRAM.
    fn decode_tile_pixel(&self, tile_vram_addr: usize, row: usize, col: usize) -> u8 {
        let addr = tile_vram_addr + row * 2;
        let byte_lo = self.vram[addr];
        let byte_hi = self.vram[addr + 1];
        let bit = 7 - col;
        let lo = (byte_lo >> bit) & 0x01;
        let hi = (byte_hi >> bit) & 0x01;
        (hi << 1) | lo
    }

    /// Traduce un índice de color crudo `0..=3` al tono final `0..=3` según la paleta dada.
    const fn apply_palette(palette: u8, color_id: u8) -> u8 {
        (palette >> ((color_id & 0x03) * 2)) & 0x03
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Escribe una fila de 8 píxeles (valores 0..=3) en un tile de VRAM (formato 2bpp).
    fn write_tile_row(ppu: &mut Ppu, vram_offset: usize, row: usize, pixels: [u8; 8]) {
        let mut lo = 0u8;
        let mut hi = 0u8;
        for (col, &px) in pixels.iter().enumerate() {
            let bit = 7 - col;
            lo |= (px & 1) << bit;
            hi |= ((px >> 1) & 1) << bit;
        }
        ppu.vram[vram_offset + row * 2] = lo;
        ppu.vram[vram_offset + row * 2 + 1] = hi;
    }

    #[test]
    fn modes_and_vblank_follow_456_tcycle_scanlines() {
        let mut ppu = Ppu::new();
        let mut interrupts = Interrupts::new();
        interrupts.if_reg = 0xE0;

        assert_eq!(ppu.mode, PpuMode::OamScan);
        assert_eq!(ppu.ly, 0);

        // 80 T-cycles -> Modo 3 (Drawing).
        ppu.tick(80, &mut interrupts);
        assert_eq!(ppu.mode, PpuMode::Drawing);

        // +172 T-cycles (252) -> Modo 0 (HBlank).
        ppu.tick(172, &mut interrupts);
        assert_eq!(ppu.mode, PpuMode::HBlank);

        // +204 T-cycles (456) -> línea 1 en Modo 2.
        ppu.tick(204, &mut interrupts);
        assert_eq!(ppu.ly, 1);
        assert_eq!(ppu.mode, PpuMode::OamScan);

        // Avanzar las 143 líneas restantes hasta entrar en la línea 144 (VBlank).
        ppu.tick(143 * 456, &mut interrupts);
        assert_eq!(ppu.ly, 144);
        assert_eq!(ppu.mode, PpuMode::VBlank);
        assert_ne!(interrupts.if_reg & Interrupt::VBlank.mask(), 0);

        // 10 líneas de VBlank (144..=153) devuelven a LY = 0 en OAM Scan.
        ppu.tick(10 * 456, &mut interrupts);
        assert_eq!(ppu.ly, 0);
        assert_eq!(ppu.mode, PpuMode::OamScan);
    }

    #[test]
    fn stat_or_line_blocks_consecutive_active_sources() {
        let mut ppu = Ppu::new();
        let mut interrupts = Interrupts::new();
        interrupts.if_reg = 0xE0;

        // Habilitamos tanto HBlank (bit 3) como OAM Scan (bit 5).
        ppu.write_reg(0xFF41, STAT_HBLANK_INT | STAT_OAM_INT);
        // Al estar ya en OAM Scan, la línea OR sube de 0 a 1 y pide STAT una vez.
        ppu.tick(0, &mut interrupts);
        assert_ne!(interrupts.if_reg & Interrupt::LcdStat.mask(), 0);
        interrupts.if_reg = 0xE0;

        // En Modo 3 la línea OR cae a 0; al entrar en HBlank (252) vuelve a subir -> pide STAT.
        ppu.tick(252, &mut interrupts);
        assert_eq!(ppu.mode, PpuMode::HBlank);
        assert_ne!(interrupts.if_reg & Interrupt::LcdStat.mask(), 0);
        interrupts.if_reg = 0xE0;

        // Al pasar directamente de HBlank (línea 0) a OAM Scan (línea 1), la señal OR
        // se mantiene en 1 sin bajar a 0 -> bloqueo STAT: NO vuelve a disparar interrupción.
        ppu.tick(204, &mut interrupts);
        assert_eq!(ppu.ly, 1);
        assert_eq!(ppu.mode, PpuMode::OamScan);
        assert_eq!(interrupts.if_reg & Interrupt::LcdStat.mask(), 0);
    }

    #[test]
    fn background_signed_addressing_and_window_internal_line_counter() {
        let mut ppu = Ppu::new();
        let mut interrupts = Interrupts::new();
        // Paleta identidad: color 0->0, 1->1, 2->2, 3->3.
        ppu.write_reg(0xFF47, 0b11_10_01_00);

        // Tile 0 en modo firmado 0x8800 vive en 0x9000 (offset 0x1000 en VRAM): todo color 1.
        write_tile_row(&mut ppu, 0x1000, 0, [1; 8]);
        write_tile_row(&mut ppu, 0x1000, 1, [1; 8]);
        write_tile_row(&mut ppu, 0x1000, 2, [1; 8]);

        // Tile 1 del window en 0x9010 (offset 0x1010): fila 0 = color 2, fila 1 = color 3.
        write_tile_row(&mut ppu, 0x1010, 0, [2; 8]);
        write_tile_row(&mut ppu, 0x1010, 1, [3; 8]);
        // Mapa del window en 0x9C00 (offset 0x1C00) apunta al tile 1.
        ppu.vram[0x1C00] = 1;

        // WY = 0, WX = 7 (empieza en X = 0), LCDC: LCD on, Win map 0x9C00, Win on, signed tiles, BG on.
        ppu.write_reg(0xFF4A, 0);
        ppu.write_reg(0xFF4B, 7);
        ppu.write_reg(
            0xFF40,
            LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_BG_WIN_ENABLE,
        );

        // Línea 0: el window está activo -> dibuja fila 0 del window (color 2) e incrementa su contador a 1.
        ppu.tick(456, &mut interrupts);
        assert_eq!(ppu.framebuffer()[0], 2);

        // Línea 1: apagamos el window -> dibuja fondo (color 1) y NO incrementa el contador del window.
        ppu.write_reg(0xFF40, LCDC_ENABLE | LCDC_WIN_MAP | LCDC_BG_WIN_ENABLE);
        ppu.tick(456, &mut interrupts);
        assert_eq!(ppu.framebuffer()[SCREEN_WIDTH], 1);

        // Línea 2: reactivamos el window -> retoma la fila 1 del window (color 3), no la fila 2.
        ppu.write_reg(
            0xFF40,
            LCDC_ENABLE | LCDC_WIN_MAP | LCDC_WIN_ENABLE | LCDC_BG_WIN_ENABLE,
        );
        ppu.tick(456, &mut interrupts);
        assert_eq!(ppu.framebuffer()[2 * SCREEN_WIDTH], 3);
    }

    #[test]
    fn sprites_respect_10_per_line_x_priority_and_bg_priority() {
        let mut ppu = Ppu::new();
        let mut interrupts = Interrupts::new();
        ppu.write_reg(0xFF47, 0b11_10_01_00);
        ppu.write_reg(0xFF48, 0b11_10_01_00);
        ppu.write_reg(0xFF49, 0b11_10_01_00);
        ppu.write_reg(
            0xFF40,
            LCDC_ENABLE | LCDC_TILE_DATA | LCDC_OBJ_ENABLE | LCDC_BG_WIN_ENABLE,
        );

        // Tile 1 = lleno de color 1; Tile 2 = lleno de color 2; Tile 3 = lleno de color 3.
        write_tile_row(&mut ppu, 0x0010, 0, [1; 8]);
        write_tile_row(&mut ppu, 0x0020, 0, [2; 8]);
        write_tile_row(&mut ppu, 0x0030, 0, [3; 8]);

        // Sprite 0 en X=16 (pantalla X=8), color 2. Sprite 1 en X=12 (pantalla X=4), color 3.
        // En el solape X=8..=11 debe ganar Sprite 1 por tener menor X (12 < 16).
        ppu.oam[0..4].copy_from_slice(&[16, 16, 2, 0x00]);
        ppu.oam[4..8].copy_from_slice(&[16, 12, 3, 0x00]);

        // Rellenamos entradas 2..=9 con sprites en X=0 (ocultos pero en la misma Y=16),
        // y ponemos un 11.º sprite en la entrada 10 en X=40: debe descartarse por el límite de 10.
        for i in 2..10 {
            ppu.oam[i * 4..i * 4 + 4].copy_from_slice(&[16, 0, 1, 0x00]);
        }
        ppu.oam[10 * 4..10 * 4 + 4].copy_from_slice(&[16, 40, 3, 0x00]);

        ppu.tick(456, &mut interrupts);
        let fb = ppu.framebuffer();
        // En X=8 gana Sprite 1 (color 3); en X=13 ya no está Sprite 1, se ve Sprite 0 (color 2).
        assert_eq!(fb[8], 3);
        assert_eq!(fb[13], 2);
        // En X=32 (X_pos=40) el 11.º sprite fue ignorado -> queda fondo (color 0).
        assert_eq!(fb[32], 0);
    }

    #[test]
    fn sprites_8x16_flip_and_lcd_disable_reset_state() {
        let mut ppu = Ppu::new();
        let mut interrupts = Interrupts::new();
        ppu.write_reg(0xFF47, 0b11_10_01_00);
        ppu.write_reg(0xFF48, 0b11_10_01_00);
        ppu.write_reg(
            0xFF40,
            LCDC_ENABLE | LCDC_OBJ_SIZE | LCDC_OBJ_ENABLE | LCDC_BG_WIN_ENABLE,
        );

        // En 8x16, escribir tile_index = 3 debe usar base 2 (arriba) y 3 (abajo).
        // Con Y-flip activo, en la fila 0 de pantalla se verá la última fila (fila 7) del tile 3.
        write_tile_row(&mut ppu, 0x0030, 7, [0, 0, 0, 0, 0, 0, 0, 2]);
        // Con X-flip activo, el píxel derecho (col 7 = color 2) pasa a la columna 0 (X = 0).
        ppu.oam[0..4].copy_from_slice(&[16, 8, 3, OBJ_FLIP_X | OBJ_FLIP_Y]);

        ppu.tick(456, &mut interrupts);
        assert_eq!(ppu.framebuffer()[0], 2);
        assert_eq!(ppu.ly, 1);

        // Apagar LCDC.7 pone LY=0, modo 0 (HBlank) y blanquea el framebuffer.
        ppu.write_reg(0xFF40, 0x00);
        assert_eq!(ppu.ly, 0);
        assert_eq!(ppu.mode, PpuMode::HBlank);
        assert_eq!(ppu.read_reg(0xFF41) & 0x03, 0);
        assert_eq!(ppu.framebuffer()[0], 0);
    }
}
