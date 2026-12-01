//! Depurador interactivo por terminal para `gb-desktop` (`--debug`).
//!
//! Soporta breakpoints por PC, breakpoints por escritura en memoria (watchpoints),
//! ejecución paso a paso (`step`), ejecución continua (`continue`), avance por
//! frames y volcados de registros, desensamblado, memoria, tiles, mapas BG/Window,
//! OAM, registros I/O y buffer circular de traza.

use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};

use gb_core::cpu::registers::{FLAG_C, FLAG_H, FLAG_N, FLAG_Z};
use gb_core::debug::{
    TileMapSnapshot, TraceBuffer, DEFAULT_TRACE_CAPACITY, TILE_MAP_HEIGHT, TILE_MAP_WIDTH,
    VRAM_TILE_COUNT,
};
use gb_core::gameboy::TCYCLES_PER_FRAME;
use gb_core::GameBoy;

/// Límite de seguridad por defecto para `continue` (evita bloqueos si no salta ningún breakpoint).
const DEFAULT_CONTINUE_MAX_STEPS: u64 = 10_000_000;

/// Caracteres ASCII para representar los 4 tonos de gris DMG al volcar un tile.
const TILE_SHADES: [char; 4] = [' ', '.', '+', '#'];

/// Motivo por el que se detuvo una ejecución (`step`, `continue` o `frame`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// Se completó el número solicitado de pasos o frames.
    Completed,
    /// Se alcanzó un breakpoint de dirección de PC.
    PcBreakpoint(u16),
    /// Se escribió en una dirección vigilada (watchpoint).
    WriteBreakpoint { addr: u16, value: u8, pc: u16 },
    /// Se alcanzó el límite máximo de instrucciones de `continue`.
    StepLimitReached(u64),
    /// Error devuelto por `gb-core` (p. ej. opcode ilegal).
    Error(String),
}

/// Estado del depurador: breakpoints, watchpoints y buffer circular de traza.
pub struct Debugger {
    pub pc_breakpoints: BTreeSet<u16>,
    pub write_breakpoints: BTreeSet<u16>,
    pub trace: TraceBuffer,
    last_command: String,
}

impl Debugger {
    /// Crea un depurador vacío con un buffer de traza circular de tamaño por defecto.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pc_breakpoints: BTreeSet::new(),
            write_breakpoints: BTreeSet::new(),
            trace: TraceBuffer::new(DEFAULT_TRACE_CAPACITY),
            last_command: String::new(),
        }
    }

    /// Ejecuta una única instrucción registrando traza y comprobando watchpoints de escritura.
    fn execute_one_step(&mut self, gb: &mut GameBoy) -> Result<(u32, Option<(u16, u8)>), String> {
        let has_watchpoints = !self.write_breakpoints.is_empty();
        gb.bus.track_writes = has_watchpoints;
        if has_watchpoints {
            gb.bus.clear_write_log();
        }
        if gb.cpu.will_execute_instruction(&gb.bus) {
            self.trace.record(gb);
        }
        let cycles = gb.step().map_err(|err| err.to_string())?;
        let hit_write = if has_watchpoints {
            gb.bus
                .last_writes()
                .iter()
                .copied()
                .find(|(addr, _)| self.write_breakpoints.contains(addr))
        } else {
            None
        };
        Ok((cycles, hit_write))
    }

    /// Ejecuta hasta `count` instrucciones deteniéndose si salta un breakpoint o watchpoint.
    pub fn run_steps(&mut self, gb: &mut GameBoy, count: u64) -> StopReason {
        for i in 0..count {
            let pc_before = gb.cpu.regs.pc;
            // En el primer paso permitimos avanzar aunque estemos parados sobre un breakpoint de PC.
            if i > 0 && self.pc_breakpoints.contains(&pc_before) {
                return StopReason::PcBreakpoint(pc_before);
            }
            match self.execute_one_step(gb) {
                Ok((_, Some((addr, value)))) => {
                    return StopReason::WriteBreakpoint {
                        addr,
                        value,
                        pc: pc_before,
                    };
                }
                Ok((_, None)) => {}
                Err(msg) => return StopReason::Error(msg),
            }
            if i + 1 < count && self.pc_breakpoints.contains(&gb.cpu.regs.pc) {
                return StopReason::PcBreakpoint(gb.cpu.regs.pc);
            }
        }
        StopReason::Completed
    }

    /// Continúa la ejecución hasta alcanzar un breakpoint, watchpoint, error o `max_steps`.
    pub fn run_continue(&mut self, gb: &mut GameBoy, max_steps: u64) -> StopReason {
        for i in 0..max_steps {
            let pc_before = gb.cpu.regs.pc;
            if i > 0 && self.pc_breakpoints.contains(&pc_before) {
                return StopReason::PcBreakpoint(pc_before);
            }
            match self.execute_one_step(gb) {
                Ok((_, Some((addr, value)))) => {
                    return StopReason::WriteBreakpoint {
                        addr,
                        value,
                        pc: pc_before,
                    };
                }
                Ok((_, None)) => {}
                Err(msg) => return StopReason::Error(msg),
            }
            if self.pc_breakpoints.contains(&gb.cpu.regs.pc) {
                return StopReason::PcBreakpoint(gb.cpu.regs.pc);
            }
        }
        StopReason::StepLimitReached(max_steps)
    }

    /// Avanza `frames` frames completos (deteniéndose antes si salta un breakpoint o watchpoint).
    pub fn run_frames(&mut self, gb: &mut GameBoy, frames: u64) -> StopReason {
        let mut first_step = true;
        for _ in 0..frames {
            let mut cycles = 0u32;
            while cycles < TCYCLES_PER_FRAME {
                let pc_before = gb.cpu.regs.pc;
                if !first_step && self.pc_breakpoints.contains(&pc_before) {
                    return StopReason::PcBreakpoint(pc_before);
                }
                first_step = false;
                match self.execute_one_step(gb) {
                    Ok((step_cycles, Some((addr, value)))) => {
                        let _ = step_cycles;
                        return StopReason::WriteBreakpoint {
                            addr,
                            value,
                            pc: pc_before,
                        };
                    }
                    Ok((step_cycles, None)) => cycles += step_cycles,
                    Err(msg) => return StopReason::Error(msg),
                }
                if self.pc_breakpoints.contains(&gb.cpu.regs.pc) {
                    return StopReason::PcBreakpoint(gb.cpu.regs.pc);
                }
            }
        }
        StopReason::Completed
    }
}

/// Inicia el bucle interactivo del depurador por terminal (stdin/stdout).
pub fn run_terminal_debugger(gb: &mut GameBoy) -> Result<(), String> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    let mut dbg = Debugger::new();

    writeln!(
        stdout,
        "Depurador de rustboy listo. Escribe 'help' para ver los comandos (Enter repite el último)."
    )
    .map_err(|err| err.to_string())?;
    print_current_instruction(&mut stdout, gb).map_err(|err| err.to_string())?;

    let mut line = String::new();
    loop {
        write!(stdout, "(gb {:04X})> ", gb.cpu.regs.pc).map_err(|err| err.to_string())?;
        stdout.flush().map_err(|err| err.to_string())?;

        line.clear();
        let bytes_read = reader.read_line(&mut line).map_err(|err| err.to_string())?;
        if bytes_read == 0 {
            // Fin de entrada (EOF).
            break;
        }

        let trimmed = line.trim();
        let input = if trimmed.is_empty() {
            if dbg.last_command.is_empty() {
                continue;
            }
            dbg.last_command.clone()
        } else {
            dbg.last_command = trimmed.to_string();
            trimmed.to_string()
        };

        let should_quit = handle_command(&mut dbg, gb, &input, &mut stdout)
            .map_err(|err| format!("error de E/S en el depurador: {err}"))?;
        if should_quit {
            break;
        }
    }

    gb.bus.track_writes = false;
    Ok(())
}

/// Interpreta y ejecuta un comando del depurador. Devuelve `true` si el usuario pidió salir.
fn handle_command(
    dbg: &mut Debugger,
    gb: &mut GameBoy,
    input: &str,
    out: &mut dyn Write,
) -> io::Result<bool> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    let Some(&cmd) = parts.first() else {
        return Ok(false);
    };

    match cmd.to_ascii_lowercase().as_str() {
        "q" | "quit" | "exit" => return Ok(true),
        "h" | "help" | "?" => print_help(out)?,
        "s" | "step" => {
            let count = match parts.get(1) {
                Some(raw) => match parse_u64(raw) {
                    Ok(n) if n > 0 => n,
                    _ => {
                        writeln!(out, "Uso: step [N] (entero positivo)")?;
                        return Ok(false);
                    }
                },
                None => 1,
            };
            let reason = dbg.run_steps(gb, count);
            report_stop_reason(out, dbg, gb, &reason)?;
        }
        "c" | "continue" => {
            let max_steps = match parts.get(1) {
                Some(raw) => match parse_u64(raw) {
                    Ok(n) if n > 0 => n,
                    _ => {
                        writeln!(out, "Uso: continue [max_pasos]")?;
                        return Ok(false);
                    }
                },
                None => DEFAULT_CONTINUE_MAX_STEPS,
            };
            let reason = dbg.run_continue(gb, max_steps);
            report_stop_reason(out, dbg, gb, &reason)?;
        }
        "f" | "frame" => {
            let frames = match parts.get(1) {
                Some(raw) => match parse_u64(raw) {
                    Ok(n) if n > 0 => n,
                    _ => {
                        writeln!(out, "Uso: frame [N]")?;
                        return Ok(false);
                    }
                },
                None => 1,
            };
            let reason = dbg.run_frames(gb, frames);
            report_stop_reason(out, dbg, gb, &reason)?;
        }
        "b" | "break" => match parts.get(1).and_then(|s| parse_hex_u16(s).ok()) {
            Some(addr) => {
                dbg.pc_breakpoints.insert(addr);
                writeln!(out, "Breakpoint PC añadido en 0x{addr:04X}")?;
            }
            None => writeln!(out, "Uso: break <dir_hex> (ej. b 0150 o b 0x0150)")?,
        },
        "rb" | "delb" => match parts.get(1).and_then(|s| parse_hex_u16(s).ok()) {
            Some(addr) => {
                if dbg.pc_breakpoints.remove(&addr) {
                    writeln!(out, "Breakpoint PC eliminado en 0x{addr:04X}")?;
                } else {
                    writeln!(out, "No había breakpoint PC en 0x{addr:04X}")?;
                }
            }
            None => writeln!(out, "Uso: rb <dir_hex>")?,
        },
        "wb" | "watch" => match parts.get(1).and_then(|s| parse_hex_u16(s).ok()) {
            Some(addr) => {
                dbg.write_breakpoints.insert(addr);
                gb.bus.track_writes = true;
                writeln!(out, "Watchpoint de escritura añadido en 0x{addr:04X}")?;
            }
            None => writeln!(out, "Uso: wb <dir_hex> (ej. wb FF40)")?,
        },
        "rwb" | "delwb" => match parts.get(1).and_then(|s| parse_hex_u16(s).ok()) {
            Some(addr) => {
                if dbg.write_breakpoints.remove(&addr) {
                    gb.bus.track_writes = !dbg.write_breakpoints.is_empty();
                    writeln!(out, "Watchpoint eliminado en 0x{addr:04X}")?;
                } else {
                    writeln!(out, "No había watchpoint en 0x{addr:04X}")?;
                }
            }
            None => writeln!(out, "Uso: rwb <dir_hex>")?,
        },
        "bl" | "breaks" => {
            if dbg.pc_breakpoints.is_empty() {
                writeln!(out, "Breakpoints PC      : (ninguno)")?;
            } else {
                let list: Vec<String> = dbg
                    .pc_breakpoints
                    .iter()
                    .map(|a| format!("0x{a:04X}"))
                    .collect();
                writeln!(out, "Breakpoints PC      : {}", list.join(", "))?;
            }
            if dbg.write_breakpoints.is_empty() {
                writeln!(out, "Watchpoints memoria : (ninguno)")?;
            } else {
                let list: Vec<String> = dbg
                    .write_breakpoints
                    .iter()
                    .map(|a| format!("0x{a:04X}"))
                    .collect();
                writeln!(out, "Watchpoints memoria : {}", list.join(", "))?;
            }
        }
        "r" | "regs" => print_regs(out, gb)?,
        "d" | "disasm" => {
            let addr = match parts.get(1) {
                Some(raw) => match parse_hex_u16(raw) {
                    Ok(a) => a,
                    Err(_) => {
                        writeln!(out, "Uso: disasm [dir_hex] [cantidad]")?;
                        return Ok(false);
                    }
                },
                None => gb.cpu.regs.pc,
            };
            let count = match parts.get(2) {
                Some(raw) => match parse_usize(raw) {
                    Ok(n) if n > 0 => n,
                    _ => {
                        writeln!(out, "Uso: disasm [dir_hex] [cantidad]")?;
                        return Ok(false);
                    }
                },
                None => 10,
            };
            print_disasm(out, gb, addr, count)?;
        }
        "m" | "mem" => {
            let Some(addr) = parts.get(1).and_then(|s| parse_hex_u16(s).ok()) else {
                writeln!(out, "Uso: mem <dir_hex> [bytes]")?;
                return Ok(false);
            };
            let len = match parts.get(2) {
                Some(raw) => match parse_usize(raw) {
                    Ok(n) if n > 0 => n,
                    _ => {
                        writeln!(out, "Uso: mem <dir_hex> [bytes]")?;
                        return Ok(false);
                    }
                },
                None => 64,
            };
            print_memory_dump(out, gb, addr, len)?;
        }
        "t" | "tile" => {
            let Some(idx) = parts.get(1).and_then(|s| parse_usize(s).ok()) else {
                writeln!(out, "Uso: tile <indice 0..383>")?;
                return Ok(false);
            };
            print_tile(out, gb, idx)?;
        }
        "bg" => print_tile_map(out, "Fondo (BG)", &gb.bg_tile_map())?,
        "win" => print_tile_map(out, "Window", &gb.window_tile_map())?,
        "oam" => {
            let show_all = parts.get(1).is_some_and(|s| s.eq_ignore_ascii_case("all"));
            print_oam(out, gb, show_all)?;
        }
        "io" => print_io(out, gb)?,
        "trace" => {
            let limit = parts
                .get(1)
                .and_then(|s| parse_usize(s).ok())
                .unwrap_or(DEFAULT_TRACE_CAPACITY);
            let entries = dbg.trace.recent(limit);
            if entries.is_empty() {
                writeln!(out, "(traza vacía)")?;
            } else {
                for entry in entries {
                    writeln!(out, "{}", entry.format_line())?;
                }
            }
        }
        _ => writeln!(
            out,
            "Comando desconocido '{cmd}'. Escribe 'help' para ayuda."
        )?,
    }
    Ok(false)
}

/// Informa al usuario del motivo de parada y muestra la instrucción actual.
fn report_stop_reason(
    out: &mut dyn Write,
    dbg: &Debugger,
    gb: &GameBoy,
    reason: &StopReason,
) -> io::Result<()> {
    match reason {
        StopReason::Completed => {}
        StopReason::PcBreakpoint(addr) => {
            writeln!(out, "-> Breakpoint PC alcanzado en 0x{addr:04X}")?;
        }
        StopReason::WriteBreakpoint { addr, value, pc } => {
            writeln!(
                out,
                "-> Watchpoint de escritura en 0x{addr:04X} = 0x{value:02X} (desde PC=0x{pc:04X})"
            )?;
        }
        StopReason::StepLimitReached(limit) => {
            writeln!(
                out,
                "-> Límite de {limit} instrucciones alcanzado (usa 'c' para continuar)."
            )?;
        }
        StopReason::Error(err) => {
            writeln!(out, "-> Error de emulación: {err}")?;
            let lines = dbg.trace.format_all();
            if !lines.is_empty() {
                writeln!(
                    out,
                    "--- Últimas {} instrucciones (--trace) ---",
                    lines.len()
                )?;
                for line in lines {
                    writeln!(out, "  {line}")?;
                }
            }
        }
    }
    print_current_instruction(out, gb)
}

/// Muestra la siguiente instrucción que ejecutará la CPU en `PC`.
fn print_current_instruction(out: &mut dyn Write, gb: &GameBoy) -> io::Result<()> {
    let pc = gb.cpu.regs.pc;
    let mnemonic = gb
        .disassemble_at(pc)
        .map_or_else(|_| "???".to_string(), |instr| instr.mnemonic);
    writeln!(out, "=> {pc:04X}: {mnemonic}")
}

/// Imprime el estado completo de registros, flags e interrupciones.
fn print_regs(out: &mut dyn Write, gb: &GameBoy) -> io::Result<()> {
    let snap = gb.cpu_snapshot();
    let r = snap.regs;
    let z = if r.flag(FLAG_Z) { 'Z' } else { '-' };
    let n = if r.flag(FLAG_N) { 'N' } else { '-' };
    let h = if r.flag(FLAG_H) { 'H' } else { '-' };
    let c = if r.flag(FLAG_C) { 'C' } else { '-' };

    writeln!(
        out,
        "AF:{:04X} (A:{:02X} F:{:02X} [{z}{n}{h}{c}])  BC:{:04X}  DE:{:04X}  HL:{:04X}",
        r.af(),
        r.a,
        r.f(),
        r.bc(),
        r.de(),
        r.hl()
    )?;
    writeln!(
        out,
        "SP:{:04X}  PC:{:04X}  IME:{}  HALT:{}  IE:{:02X}  IF:{:02X}",
        r.sp,
        r.pc,
        u8::from(snap.ime),
        u8::from(snap.halted),
        snap.ie,
        snap.if_reg
    )?;
    print_current_instruction(out, gb)
}

/// Imprime el desensamblado de `count` instrucciones desde `addr`.
fn print_disasm(out: &mut dyn Write, gb: &GameBoy, addr: u16, count: usize) -> io::Result<()> {
    let pc = gb.cpu.regs.pc;
    for instr in gb.disassemble_range(addr, count) {
        let marker = if instr.addr == pc { "=>" } else { "  " };
        let mut raw = String::new();
        for i in 0..u16::from(instr.byte_len) {
            raw.push_str(&format!("{:02X} ", gb.peek8(instr.addr.wrapping_add(i))));
        }
        writeln!(
            out,
            "{marker} {:04X}: {:<9} {}",
            instr.addr, raw, instr.mnemonic
        )?;
    }
    Ok(())
}

/// Imprime un volcado hexadecimal + ASCII de `len` bytes empezando en `start`.
fn print_memory_dump(out: &mut dyn Write, gb: &GameBoy, start: u16, len: usize) -> io::Result<()> {
    let bytes = gb.read_memory_slice(start, len);
    for (row_idx, chunk) in bytes.chunks(16).enumerate() {
        let row_addr = start.wrapping_add((row_idx * 16) as u16);
        write!(out, "{row_addr:04X}: ")?;
        for i in 0..16 {
            if let Some(&b) = chunk.get(i) {
                write!(out, "{b:02X} ")?;
            } else {
                write!(out, "   ")?;
            }
        }
        write!(out, " |")?;
        for &b in chunk {
            let ch = if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '.'
            };
            write!(out, "{ch}")?;
        }
        writeln!(out, "|")?;
    }
    Ok(())
}

/// Imprime un tile de 8×8 píxeles de VRAM en arte ASCII.
fn print_tile(out: &mut dyn Write, gb: &GameBoy, idx: usize) -> io::Result<()> {
    let Some(pixels) = gb.decode_tile(idx) else {
        return writeln!(
            out,
            "Índice de tile fuera de rango ({idx}); válido: 0..={}",
            VRAM_TILE_COUNT - 1
        );
    };
    let addr = 0x8000u16 + (idx as u16) * 16;
    writeln!(out, "Tile #{idx} (VRAM 0x{addr:04X}):")?;
    for row in pixels {
        write!(out, "  |")?;
        for shade in row {
            let ch = TILE_SHADES[usize::from(shade & 0x03)];
            write!(out, "{ch}{ch}")?;
        }
        writeln!(out, "|")?;
    }
    Ok(())
}

/// Imprime un mapa de tiles de 32×32 (fondo o window) en hexadecimal.
fn print_tile_map(out: &mut dyn Write, label: &str, map: &TileMapSnapshot) -> io::Result<()> {
    let mode = if map.unsigned_tile_data {
        "0x8000 (sin signo)"
    } else {
        "0x8800 (con signo)"
    };
    writeln!(
        out,
        "{label}: base=0x{:04X}, datos de tiles={mode}",
        map.base_addr
    )?;
    for row in 0..TILE_MAP_HEIGHT {
        write!(out, "{row:02}: ")?;
        for col in 0..TILE_MAP_WIDTH {
            write!(out, "{:02X} ", map.entries[row * TILE_MAP_WIDTH + col])?;
        }
        writeln!(out)?;
    }
    Ok(())
}

/// Imprime las entradas de la tabla OAM (por defecto solo no vacías; con `all` todas).
fn print_oam(out: &mut dyn Write, gb: &GameBoy, show_all: bool) -> io::Result<()> {
    let entries = gb.oam_entries();
    let mut shown = 0usize;
    writeln!(out, "IDX |   Y |   X | TILE | ATTR | FLAGS")?;
    for e in entries {
        let is_empty = e.y == 0 && e.x == 0 && e.tile == 0 && e.attrs == 0;
        if !show_all && is_empty {
            continue;
        }
        shown += 1;
        let pri = if e.bg_priority { "BG" } else { "--" };
        let fy = if e.flip_y { 'Y' } else { '-' };
        let fx = if e.flip_x { 'X' } else { '-' };
        let pal = if e.palette_obp1 { "OBP1" } else { "OBP0" };
        writeln!(
            out,
            "{:3} | {:3} | {:3} | 0x{:02X} | 0x{:02X} | {pri} {fy}{fx} {pal}",
            e.index, e.y, e.x, e.tile, e.attrs
        )?;
    }
    if shown == 0 {
        writeln!(
            out,
            "(todas las 40 entradas OAM están a 0; usa 'oam all' para listarlas)"
        )?;
    }
    Ok(())
}

/// Imprime una tabla legible de los registros I/O principales de DMG.
fn print_io(out: &mut dyn Write, gb: &GameBoy) -> io::Result<()> {
    let io = gb.io_snapshot();
    writeln!(
        out,
        "Joypad/Serial : P1=0x{:02X}  SB=0x{:02X}  SC=0x{:02X}",
        io.p1, io.sb, io.sc
    )?;
    writeln!(
        out,
        "Timer         : DIV=0x{:02X}  TIMA=0x{:02X}  TMA=0x{:02X}  TAC=0x{:02X}",
        io.div, io.tima, io.tma, io.tac
    )?;
    writeln!(
        out,
        "Interrupciones: IF=0x{:02X}  IE=0x{:02X}",
        io.if_reg, io.ie
    )?;
    writeln!(
        out,
        "PPU Control   : LCDC=0x{:02X}  STAT=0x{:02X}  LY={:3} (0x{:02X})  LYC={:3}  Modo={:?}",
        io.lcdc, io.stat, io.ly, io.ly, io.lyc, io.ppu_mode
    )?;
    writeln!(
        out,
        "PPU Scroll/Pal: SCY=0x{:02X}  SCX=0x{:02X}  WY=0x{:02X}  WX=0x{:02X}  DMA=0x{:02X}",
        io.scy, io.scx, io.wy, io.wx, io.dma
    )?;
    writeln!(
        out,
        "PPU Paletas   : BGP=0x{:02X}  OBP0=0x{:02X}  OBP1=0x{:02X}",
        io.bgp, io.obp0, io.obp1
    )?;
    writeln!(
        out,
        "APU Master    : NR50=0x{:02X}  NR51=0x{:02X}  NR52=0x{:02X}",
        io.nr50, io.nr51, io.nr52
    )
}

/// Muestra el resumen de comandos disponibles en el depurador.
fn print_help(out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "Comandos del depurador:")?;
    writeln!(out, "  s | step [N]          Ejecuta 1 o N instrucciones")?;
    writeln!(
        out,
        "  c | continue [max]    Continúa hasta breakpoint/watchpoint"
    )?;
    writeln!(out, "  f | frame [N]         Avanza 1 o N frames completos")?;
    writeln!(
        out,
        "  b | break <hex>       Añade breakpoint por PC (ej. b 0150)"
    )?;
    writeln!(out, "  rb <hex>              Elimina breakpoint por PC")?;
    writeln!(
        out,
        "  wb | watch <hex>      Añade watchpoint por escritura en memoria"
    )?;
    writeln!(
        out,
        "  rwb <hex>             Elimina watchpoint de escritura"
    )?;
    writeln!(
        out,
        "  bl | breaks           Lista breakpoints y watchpoints activos"
    )?;
    writeln!(
        out,
        "  r | regs              Muestra registros, flags e IRQs"
    )?;
    writeln!(
        out,
        "  d | disasm [hex] [N]  Desensambla N instrucciones (def. 10)"
    )?;
    writeln!(
        out,
        "  m | mem <hex> [len]   Volcado hex+ASCII de memoria (def. 64)"
    )?;
    writeln!(
        out,
        "  t | tile <0..383>     Dibuja un tile de VRAM en ASCII"
    )?;
    writeln!(
        out,
        "  bg / win              Vuelca el mapa de tiles 32x32 de fondo o window"
    )?;
    writeln!(
        out,
        "  oam [all]             Vuelca entradas de sprites en OAM"
    )?;
    writeln!(
        out,
        "  io                    Vuelca los registros I/O principales"
    )?;
    writeln!(
        out,
        "  trace [N]             Muestra las últimas N instrucciones ejecutadas"
    )?;
    writeln!(out, "  q | quit              Sale del depurador")
}

/// Parsea una dirección hexadecimal de 16 bits (acepta `0x0150`, `$0150` o `0150`).
fn parse_hex_u16(raw: &str) -> Result<u16, std::num::ParseIntError> {
    let cleaned = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .or_else(|| raw.strip_prefix('$'))
        .unwrap_or(raw);
    u16::from_str_radix(cleaned, 16)
}

/// Parsea un entero decimal o hexadecimal (`0x...`) en `u64`.
fn parse_u64(raw: &str) -> Result<u64, std::num::ParseIntError> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
    } else {
        raw.parse::<u64>()
    }
}

/// Parsea un entero decimal o hexadecimal (`0x...`) en `usize`.
fn parse_usize(raw: &str) -> Result<usize, std::num::ParseIntError> {
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16)
    } else {
        raw.parse::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gb_core::cartridge::header::{CartridgeHeader, MIN_ROM_SIZE};

    fn test_gb(program: &[u8]) -> GameBoy {
        let mut rom = vec![0u8; MIN_ROM_SIZE];
        rom[0x0100..0x0100 + program.len()].copy_from_slice(program);
        rom[0x014D] = CartridgeHeader::compute_checksum(&rom);
        GameBoy::new(rom, None, None).expect("ROM de prueba válida")
    }

    #[test]
    fn parses_hex_addresses_in_common_formats() {
        assert_eq!(parse_hex_u16("0150"), Ok(0x0150));
        assert_eq!(parse_hex_u16("0xFF40"), Ok(0xFF40));
        assert_eq!(parse_hex_u16("$C000"), Ok(0xC000));
    }

    #[test]
    fn continue_stops_at_pc_breakpoint_and_write_watchpoint() {
        // 0100: NOP
        // 0101: LD A,0x55
        // 0103: LD (0xC010),A
        // 0106: NOP
        let mut gb = test_gb(&[0x00, 0x3E, 0x55, 0xEA, 0x10, 0xC0, 0x00]);
        let mut dbg = Debugger::new();
        dbg.pc_breakpoints.insert(0x0101);
        dbg.write_breakpoints.insert(0xC010);

        let first_stop = dbg.run_continue(&mut gb, 100);
        assert_eq!(first_stop, StopReason::PcBreakpoint(0x0101));
        assert_eq!(gb.cpu.regs.pc, 0x0101);

        let second_stop = dbg.run_continue(&mut gb, 100);
        assert_eq!(
            second_stop,
            StopReason::WriteBreakpoint {
                addr: 0xC010,
                value: 0x55,
                pc: 0x0103,
            }
        );
        assert_eq!(gb.cpu.regs.pc, 0x0106);
    }
}
