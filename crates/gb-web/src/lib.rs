//! Punto de entrada WebAssembly (`gb-web`) expuesto al navegador mediante `wasm-bindgen`.
//!
//! Actúa como puente fino entre el núcleo puro `gb-core` y la interfaz web
//! (`crates/gb-web/www/`): convierte el framebuffer DMG (0..=3) a RGBA, entrega
//! muestras de audio estéreo para Web Audio, expone la RAM de batería para
//! IndexedDB y genera los datos de los paneles de depuración (tiles y registros).

#![forbid(unsafe_code)]

use gb_core::apu::{StereoSample, DEFAULT_SAMPLE_RATE};
use gb_core::cartridge::Clock;
use gb_core::cpu::registers::{FLAG_C, FLAG_H, FLAG_N, FLAG_Z};
use gb_core::debug::{decode_tile, TILE_HEIGHT, TILE_WIDTH, VRAM_TILE_COUNT};
use gb_core::joypad::JoypadButton;
use gb_core::ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use gb_core::GameBoy;
use wasm_bindgen::prelude::*;

/// Número de tiles por fila en el canvas del visor de VRAM (16 × 24 = 384 tiles).
pub const TILES_PER_ROW: usize = 16;
/// Número de filas de tiles en el visor de VRAM.
pub const TILES_ROWS: usize = VRAM_TILE_COUNT / TILES_PER_ROW;
/// Ancho en píxeles del canvas del visor de tiles (128 px).
pub const TILES_CANVAS_WIDTH: usize = TILES_PER_ROW * TILE_WIDTH;
/// Alto en píxeles del canvas del visor de tiles (192 px).
pub const TILES_CANVAS_HEIGHT: usize = TILES_ROWS * TILE_HEIGHT;

/// Paleta DMG clásica en tonos verde oliva (RGBA por cada índice `0..=3`).
const PALETTE_DMG: [[u8; 4]; 4] = [
    [0xE0, 0xF8, 0xD0, 0xFF],
    [0x88, 0xC0, 0x70, 0xFF],
    [0x34, 0x68, 0x56, 0xFF],
    [0x08, 0x18, 0x20, 0xFF],
];

/// Paleta Game Boy Pocket en escala de grises.
const PALETTE_POCKET: [[u8; 4]; 4] = [
    [0xF4, 0xF4, 0xEC, 0xFF],
    [0xA8, 0xA8, 0x9E, 0xFF],
    [0x58, 0x58, 0x52, 0xFF],
    [0x14, 0x14, 0x12, 0xFF],
];

/// Paleta retro ámbar de alto contraste.
const PALETTE_AMBER: [[u8; 4]; 4] = [
    [0xFF, 0xE6, 0xB8, 0xFF],
    [0xD8, 0x9B, 0x42, 0xFF],
    [0x8A, 0x4B, 0x18, 0xFF],
    [0x24, 0x10, 0x04, 0xFF],
];

/// Reloj RTC basado en `Date.now()` del navegador (en nativo devuelve 0 para tests).
struct WebClock;

impl Clock for WebClock {
    fn now_unix_secs(&self) -> u64 {
        #[cfg(target_arch = "wasm32")]
        {
            let millis = js_sys::Date::now();
            if millis.is_finite() && millis > 0.0 {
                (millis / 1000.0) as u64
            } else {
                0
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            0
        }
    }
}

/// Convierte un identificador numérico enviado desde JavaScript al botón de `gb-core`.
const fn button_from_id(id: u8) -> Option<JoypadButton> {
    match id {
        0 => Some(JoypadButton::Right),
        1 => Some(JoypadButton::Left),
        2 => Some(JoypadButton::Up),
        3 => Some(JoypadButton::Down),
        4 => Some(JoypadButton::A),
        5 => Some(JoypadButton::B),
        6 => Some(JoypadButton::Select),
        7 => Some(JoypadButton::Start),
        _ => None,
    }
}

/// Devuelve la paleta RGBA correspondiente al índice elegido en la interfaz.
const fn palette_by_id(id: u8) -> &'static [[u8; 4]; 4] {
    match id {
        1 => &PALETTE_POCKET,
        2 => &PALETTE_AMBER,
        _ => &PALETTE_DMG,
    }
}

/// Convierte un mensaje de error de Rust a `JsValue` (solo para la frontera WASM).
fn to_js_error(msg: String) -> JsValue {
    JsValue::from_str(&msg)
}

/// Envoltorio WebAssembly alrededor de `gb_core::GameBoy`.
#[wasm_bindgen]
pub struct WasmEmulator {
    /// Instancia del emulador (`None` hasta que el usuario cargue una ROM).
    gb: Option<GameBoy>,
    /// Copia de los bytes de la ROM actual para permitir reiniciar sin volver a pedir el archivo.
    rom_backup: Vec<u8>,
    /// Frecuencia de muestreo configurada por el `AudioContext` del navegador.
    sample_rate: u32,
    /// Identificador de paleta de color activa (`0 = DMG`, `1 = Pocket`, `2 = Ámbar`).
    palette_id: u8,
    /// Buffer RGBA preasignado de 160×144 píxeles para evitar realocaciones por frame.
    rgba_frame: Vec<u8>,
    /// Buffer intermedio preasignado para drenar muestras estéreo desde la APU.
    raw_audio: Vec<StereoSample>,
    /// Buffer intercalado `[L0, R0, L1, R1, ...]` listo para enviar al `AudioWorklet`.
    interleaved_audio: Vec<f32>,
}

impl Default for WasmEmulator {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmEmulator {
    /// Crea una instancia vacía lista para recibir una ROM desde la interfaz web.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        let mut rgba_frame = vec![0u8; SCREEN_WIDTH * SCREEN_HEIGHT * 4];
        fill_solid_rgba(&mut rgba_frame, PALETTE_DMG[0]);
        Self {
            gb: None,
            rom_backup: Vec::new(),
            sample_rate: DEFAULT_SAMPLE_RATE,
            palette_id: 0,
            rgba_frame,
            raw_audio: Vec::with_capacity(2048),
            interleaved_audio: Vec::with_capacity(4096),
        }
    }

    /// Ancho de la pantalla DMG en píxeles (160).
    #[must_use]
    pub fn screen_width() -> u32 {
        SCREEN_WIDTH as u32
    }

    /// Alto de la pantalla DMG en píxeles (144).
    #[must_use]
    pub fn screen_height() -> u32 {
        SCREEN_HEIGHT as u32
    }

    /// Ancho del canvas del visor de tiles en píxeles (128).
    #[must_use]
    pub fn tiles_canvas_width() -> u32 {
        TILES_CANVAS_WIDTH as u32
    }

    /// Alto del canvas del visor de tiles en píxeles (192).
    #[must_use]
    pub fn tiles_canvas_height() -> u32 {
        TILES_CANVAS_HEIGHT as u32
    }

    /// Indica si hay una ROM cargada en la instancia actual.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.gb.is_some()
    }

    /// Carga una ROM en el emulador desde un `Uint8Array` de JavaScript.
    pub fn load_rom(&mut self, rom_bytes: &[u8]) -> Result<(), JsValue> {
        self.load_rom_inner(rom_bytes.to_vec()).map_err(to_js_error)
    }

    /// Reinicia la consola manteniendo la ROM actualmente cargada.
    pub fn reset(&mut self) -> Result<(), JsValue> {
        self.reset_inner().map_err(to_js_error)
    }

    /// Configura la frecuencia de muestreo del `AudioContext` (p. ej. 44100 o 48000 Hz).
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let valid_rate = sample_rate.max(8_000);
        self.sample_rate = valid_rate;
        if let Some(gb) = self.gb.as_mut() {
            gb.bus.apu.set_sample_rate(valid_rate);
        }
    }

    /// Cambia la paleta visual (`0 = DMG`, `1 = Pocket`, `2 = Ámbar`) y refresca el framebuffer.
    pub fn set_palette(&mut self, palette_id: u8) {
        self.palette_id = palette_id;
        self.refresh_rgba_framebuffer();
    }

    /// Actualiza el estado de un botón del joypad (`0..=7`: Right, Left, Up, Down, A, B, Select, Start).
    pub fn set_button(&mut self, button_id: u8, pressed: bool) {
        if let (Some(gb), Some(button)) = (self.gb.as_mut(), button_from_id(button_id)) {
            gb.set_button(button, pressed);
        }
    }

    /// Avanza un frame completo (70.224 T-cycles), actualiza el framebuffer RGBA y recolecta audio.
    pub fn run_frame(&mut self) -> Result<u32, JsValue> {
        self.run_frame_inner().map_err(to_js_error)
    }

    /// Ejecuta una única instrucción de CPU (útil en el panel de depuración).
    pub fn step_instruction(&mut self) -> Result<u32, JsValue> {
        self.step_instruction_inner().map_err(to_js_error)
    }

    /// Devuelve una copia del framebuffer actual en formato RGBA (`160 * 144 * 4` bytes).
    #[must_use]
    pub fn framebuffer_rgba(&self) -> Vec<u8> {
        self.rgba_frame.clone()
    }

    /// Extrae las muestras de audio estéreo intercaladas `[L0, R0, L1, R1, ...]` acumuladas.
    #[must_use]
    pub fn take_audio_samples(&mut self) -> Vec<f32> {
        let out = self.interleaved_audio.clone();
        self.interleaved_audio.clear();
        out
    }

    /// Título de la ROM cargada (o cadena vacía si no hay ninguna).
    #[must_use]
    pub fn rom_title(&self) -> String {
        self.gb
            .as_ref()
            .map(|gb| gb.bus.cartridge.header.title.clone())
            .unwrap_or_default()
    }

    /// Resumen legible de la cabecera del cartucho para mostrar en la barra de estado.
    #[must_use]
    pub fn rom_info_text(&self) -> String {
        let Some(gb) = self.gb.as_ref() else {
            return String::from("Sin ROM cargada");
        };
        let header = &gb.bus.cartridge.header;
        let rom_kib = header.rom_size_bytes / 1024;
        let battery = if header.has_battery {
            "Con batería"
        } else {
            "Sin batería"
        };
        let checksum_note = if header.header_checksum_valid {
            ""
        } else {
            " · Checksum inválido"
        };
        format!(
            "{} · {:?} · {} KiB · {}{}",
            header.title, header.mapper, rom_kib, battery, checksum_note
        )
    }

    /// Clave estable para guardar/cargar la partida de esta ROM en IndexedDB.
    #[must_use]
    pub fn save_key(&self) -> String {
        let Some(gb) = self.gb.as_ref() else {
            return String::new();
        };
        let header = &gb.bus.cartridge.header;
        format!(
            "rustboy-sav-{}-{:02X}-{}",
            header.title, header.header_checksum, header.rom_size_bytes
        )
    }

    /// Indica si el cartucho cargado dispone de batería para persistencia `.sav`.
    #[must_use]
    pub fn has_battery(&self) -> bool {
        self.gb
            .as_ref()
            .is_some_and(|gb| gb.bus.cartridge.header.has_battery)
    }

    /// Devuelve `true` si la RAM externa cambió desde la última consulta y limpia el flag.
    pub fn take_ram_dirty(&mut self) -> bool {
        let Some(gb) = self.gb.as_mut() else {
            return false;
        };
        let dirty = gb.bus.cartridge.ram_dirty;
        gb.bus.cartridge.ram_dirty = false;
        dirty
    }

    /// Exporta los bytes de RAM de batería (y RTC en MBC3) para guardar en IndexedDB o `.sav`.
    pub fn export_save_data(&self) -> Result<Option<Vec<u8>>, JsValue> {
        self.export_save_data_inner().map_err(to_js_error)
    }

    /// Restaura los bytes de guardado previamente almacenados en IndexedDB o importados desde `.sav`.
    pub fn load_save_data(&mut self, data: &[u8]) -> Result<(), JsValue> {
        self.load_save_data_inner(data).map_err(to_js_error)
    }

    /// Renderiza los 384 tiles de VRAM en una imagen RGBA de 128×192 píxeles (16×24 tiles).
    #[must_use]
    pub fn vram_tiles_rgba(&self) -> Vec<u8> {
        let palette = palette_by_id(self.palette_id);
        let mut out = vec![0u8; TILES_CANVAS_WIDTH * TILES_CANVAS_HEIGHT * 4];
        let Some(gb) = self.gb.as_ref() else {
            fill_solid_rgba(&mut out, palette[0]);
            return out;
        };

        for tile_idx in 0..VRAM_TILE_COUNT {
            let Some(pixels) = decode_tile(&gb.bus.ppu.vram, tile_idx) else {
                continue;
            };
            let tile_col = tile_idx % TILES_PER_ROW;
            let tile_row = tile_idx / TILES_PER_ROW;
            let base_x = tile_col * TILE_WIDTH;
            let base_y = tile_row * TILE_HEIGHT;

            for (py, row) in pixels.iter().enumerate() {
                for (px, &shade) in row.iter().enumerate() {
                    let rgba = palette[usize::from(shade & 0x03)];
                    let offset = ((base_y + py) * TILES_CANVAS_WIDTH + (base_x + px)) * 4;
                    out[offset..offset + 4].copy_from_slice(&rgba);
                }
            }
        }
        out
    }

    /// Devuelve un volcado legible de registros de CPU, interrupciones e I/O para el panel de debug.
    #[must_use]
    pub fn debug_registers_text(&self) -> String {
        let Some(gb) = self.gb.as_ref() else {
            return String::from("Carga una ROM para inspeccionar los registros.");
        };
        let cpu = gb.cpu_snapshot();
        let io = gb.io_snapshot();
        let r = cpu.regs;
        let z = if r.flag(FLAG_Z) { 'Z' } else { '-' };
        let n = if r.flag(FLAG_N) { 'N' } else { '-' };
        let h = if r.flag(FLAG_H) { 'H' } else { '-' };
        let c = if r.flag(FLAG_C) { 'C' } else { '-' };

        format!(
            "CPU\n\
             AF: {:04X}  BC: {:04X}  DE: {:04X}\n\
             HL: {:04X}  SP: {:04X}  PC: {:04X}\n\
             Flags: {}{}{}{}  IME: {}  HALT: {}\n\
             IE: {:02X}    IF: {:02X}\n\
             \n\
             PPU / I/O\n\
             LCDC: {:02X}  STAT: {:02X}  MODE: {:?}\n\
             LY:   {:02X}  LYC:  {:02X}  SCX/Y: {:02X}/{:02X}\n\
             BGP:  {:02X}  OBP0: {:02X}  OBP1:  {:02X}\n\
             DIV:  {:02X}  TIMA: {:02X}  TAC:   {:02X}\n\
             NR50: {:02X}  NR51: {:02X}  NR52:  {:02X}",
            r.af(),
            r.bc(),
            r.de(),
            r.hl(),
            r.sp,
            r.pc,
            z,
            n,
            h,
            c,
            u8::from(cpu.ime),
            u8::from(cpu.halted),
            cpu.ie,
            cpu.if_reg,
            io.lcdc,
            io.stat,
            io.ppu_mode,
            io.ly,
            io.lyc,
            io.scx,
            io.scy,
            io.bgp,
            io.obp0,
            io.obp1,
            io.div,
            io.tima,
            io.tac,
            io.nr50,
            io.nr51,
            io.nr52,
        )
    }

    /// Desensambla `count` instrucciones a partir del `PC` actual para el panel de depuración.
    #[must_use]
    pub fn debug_disasm_text(&self, count: usize) -> String {
        let Some(gb) = self.gb.as_ref() else {
            return String::new();
        };
        let pc = gb.cpu.regs.pc;
        let capped = count.clamp(1, 32);
        let instrs = gb.disassemble_range(pc, capped);
        let mut out = String::new();
        for instr in instrs {
            let marker = if instr.addr == pc { '>' } else { ' ' };
            out.push_str(&format!(
                "{} {:04X}: {}\n",
                marker, instr.addr, instr.mnemonic
            ));
        }
        out
    }
}

/// Métodos internos en Rust puro (sin `JsValue`) para facilitar pruebas unitarias nativas.
impl WasmEmulator {
    fn load_rom_inner(&mut self, rom_bytes: Vec<u8>) -> Result<(), String> {
        let clock: Box<dyn Clock> = Box::new(WebClock);
        let mut gb =
            GameBoy::new(rom_bytes.clone(), None, Some(clock)).map_err(|err| err.to_string())?;
        gb.bus.apu.set_sample_rate(self.sample_rate);
        self.rom_backup = rom_bytes;
        self.gb = Some(gb);
        self.interleaved_audio.clear();
        self.refresh_rgba_framebuffer();
        Ok(())
    }

    fn reset_inner(&mut self) -> Result<(), String> {
        if self.rom_backup.is_empty() {
            return Err(String::from("No hay ninguna ROM cargada para reiniciar"));
        }
        let rom_copy = self.rom_backup.clone();
        self.load_rom_inner(rom_copy)
    }

    fn run_frame_inner(&mut self) -> Result<u32, String> {
        let Some(gb) = self.gb.as_mut() else {
            return Err(String::from("No hay ninguna ROM cargada"));
        };
        let cycles = gb.run_frame().map_err(|err| err.to_string())?;
        self.collect_audio();
        self.refresh_rgba_framebuffer();
        Ok(cycles)
    }

    fn step_instruction_inner(&mut self) -> Result<u32, String> {
        let Some(gb) = self.gb.as_mut() else {
            return Err(String::from("No hay ninguna ROM cargada"));
        };
        let cycles = gb.step().map_err(|err| err.to_string())?;
        self.collect_audio();
        self.refresh_rgba_framebuffer();
        Ok(cycles)
    }

    fn export_save_data_inner(&self) -> Result<Option<Vec<u8>>, String> {
        let Some(gb) = self.gb.as_ref() else {
            return Ok(None);
        };
        gb.bus.cartridge.save_data().map_err(|err| err.to_string())
    }

    fn load_save_data_inner(&mut self, data: &[u8]) -> Result<(), String> {
        let Some(gb) = self.gb.as_mut() else {
            return Err(String::from("No hay ninguna ROM cargada"));
        };
        gb.bus
            .cartridge
            .load_save_data(data)
            .map_err(|err| err.to_string())
    }

    /// Convierte el framebuffer DMG (`0..=3`) en píxeles RGBA usando la paleta activa.
    fn refresh_rgba_framebuffer(&mut self) {
        let palette = palette_by_id(self.palette_id);
        let Some(gb) = self.gb.as_ref() else {
            fill_solid_rgba(&mut self.rgba_frame, palette[0]);
            return;
        };
        let fb = gb.framebuffer();
        for (i, &shade) in fb.iter().enumerate() {
            let rgba = palette[usize::from(shade & 0x03)];
            let offset = i * 4;
            self.rgba_frame[offset..offset + 4].copy_from_slice(&rgba);
        }
    }

    /// Drena las muestras estéreo generadas por la APU al buffer intercalado para Web Audio.
    fn collect_audio(&mut self) {
        let Some(gb) = self.gb.as_mut() else {
            return;
        };
        self.raw_audio.clear();
        gb.drain_audio_samples(&mut self.raw_audio);
        // Límite defensivo por si la pestaña queda en segundo plano sin drenar audio.
        const MAX_INTERLEAVED_FLOATS: usize = 16_384;
        if self.interleaved_audio.len() >= MAX_INTERLEAVED_FLOATS {
            self.interleaved_audio.clear();
        }
        for sample in &self.raw_audio {
            self.interleaved_audio.push(sample.left);
            self.interleaved_audio.push(sample.right);
        }
    }
}

/// Rellena un buffer RGBA completo con un único color sólido.
fn fill_solid_rgba(buf: &mut [u8], color: [u8; 4]) {
    for chunk in buf.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gb_core::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};

    /// Construye una ROM mínima válida en memoria (MBC1+RAM+Batería opcional).
    fn build_test_rom(title: &str, with_battery: bool) -> Vec<u8> {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        // Programa mínimo en 0x0100: bucle infinito (NOP; JR -3).
        rom[0x0100] = 0x00;
        rom[0x0101] = 0x18;
        rom[0x0102] = 0xFD;

        for (i, byte) in title.bytes().take(15).enumerate() {
            rom[0x0134 + i] = byte;
        }
        if with_battery {
            rom[0x0147] = 0x03; // MBC1 + RAM + BATTERY
            rom[0x0149] = 0x02; // 8 KiB RAM
        } else {
            rom[0x0147] = 0x00; // ROM ONLY
            rom[0x0149] = 0x00;
        }
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        rom
    }

    #[test]
    fn load_rom_runs_frame_and_produces_video_and_audio() {
        let mut emu = WasmEmulator::new();
        assert!(!emu.is_initialized());

        let rom = build_test_rom("WEBTEST", false);
        emu.load_rom_inner(rom).expect("ROM válida");
        assert!(emu.is_initialized());
        assert_eq!(emu.rom_title(), "WEBTEST");

        let cycles = emu.run_frame_inner().expect("frame válido");
        assert!(cycles >= gb_core::gameboy::TCYCLES_PER_FRAME);
        assert_eq!(
            emu.framebuffer_rgba().len(),
            SCREEN_WIDTH * SCREEN_HEIGHT * 4
        );

        let audio = emu.take_audio_samples();
        assert!(!audio.is_empty());
        assert_eq!(audio.len() % 2, 0);
        assert!(emu.take_audio_samples().is_empty());
    }

    #[test]
    fn battery_save_roundtrip_works() {
        let mut emu = WasmEmulator::new();
        let rom = build_test_rom("SAVETEST", true);
        emu.load_rom_inner(rom).expect("ROM con batería válida");
        assert!(emu.has_battery());
        assert!(emu.save_key().starts_with("rustboy-sav-SAVETEST-"));

        let mut save = vec![0u8; 8192];
        save[0] = 0x42;
        save[8191] = 0x99;
        emu.load_save_data_inner(&save).expect("carga de .sav");

        let exported = emu
            .export_save_data_inner()
            .expect("exportación válida")
            .expect("debe devolver datos");
        assert_eq!(exported[0], 0x42);
        assert_eq!(exported[8191], 0x99);
    }

    #[test]
    fn debug_panels_produce_tiles_registers_and_disasm() {
        let mut emu = WasmEmulator::new();
        let rom = build_test_rom("DBGTEST", false);
        emu.load_rom_inner(rom).expect("ROM válida");

        let tiles = emu.vram_tiles_rgba();
        assert_eq!(tiles.len(), TILES_CANVAS_WIDTH * TILES_CANVAS_HEIGHT * 4);

        let regs = emu.debug_registers_text();
        assert!(regs.contains("PC: 0100"));
        assert!(regs.contains("LCDC:"));

        let disasm = emu.debug_disasm_text(4);
        assert!(disasm.contains("> 0100: NOP"));
    }
}
