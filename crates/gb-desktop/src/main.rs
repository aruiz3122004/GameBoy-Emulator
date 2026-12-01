//! Punto de entrada del frontend de escritorio `gb-desktop`.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod audio;
mod debugger;

use audio::AudioOutput;
use gb_core::apu::StereoSample;
use gb_core::debug::{TraceBuffer, DEFAULT_TRACE_CAPACITY};

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{Parser, ValueEnum};
use gb_core::cartridge::header::{CartridgeHeader, CgbFlag};
use gb_core::cartridge::Clock;
use gb_core::gameboy::{CLOCK_SPEED_HZ, TCYCLES_PER_FRAME};
use gb_core::joypad::JoypadButton;
use gb_core::ppu::{SCREEN_HEIGHT, SCREEN_WIDTH};
use gb_core::{GameBoy, GbError};
use minifb::{Key, KeyRepeat, ScaleMode, Window, WindowOptions};
use png::{BitDepth, ColorType, Encoder};

/// Duración exacta de un frame DMG: 70.224 / 4.194.304 s ≈ 16,742706 ms (59,7275 FPS).
const FRAME_DURATION_NANOS: u64 =
    (TCYCLES_PER_FRAME as u64 * 1_000_000_000) / (CLOCK_SPEED_HZ as u64);
const FRAME_DURATION: Duration = Duration::from_nanos(FRAME_DURATION_NANOS);

/// Margen para absorber la granularidad de `thread::sleep` en Windows antes del ajuste fino.
const SLEEP_SPIN_MARGIN: Duration = Duration::from_millis(2);

/// Intervalo de refresco del contador de FPS en la barra de título.
const TITLE_UPDATE_INTERVAL: Duration = Duration::from_millis(500);

/// Intervalo de autoguardado periódico de la RAM con batería (`.sav`).
const SAVE_INTERVAL: Duration = Duration::from_secs(5);

/// Reloj del sistema para el RTC de cartuchos MBC3.
struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// Paleta verde clásica inspirada en la pantalla LCD de Game Boy.
const PALETTE_GREEN: [u32; 4] = [0x00E0_F8D0, 0x0088_C070, 0x0034_6856, 0x0008_1820];

/// Paleta en escala de grises uniforme (coincide con referencias estándar como `dmg-acid2`).
const PALETTE_GRAY: [u32; 4] = [0x00FF_FFFF, 0x00AA_AAAA, 0x0055_5555, 0x0000_0000];

/// Paleta de colores seleccionable desde línea de comandos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PaletteChoice {
    /// Tonos verdes clásicos de la pantalla LCD DMG.
    Green,
    /// Escala de grises neutra de alto contraste.
    Gray,
}

impl PaletteChoice {
    /// Devuelve la tabla de 4 colores `0x00RRGGBB` para `minifb` y capturas PNG.
    #[must_use]
    pub const fn colors(self) -> [u32; 4] {
        match self {
            Self::Green => PALETTE_GREEN,
            Self::Gray => PALETTE_GRAY,
        }
    }
}

/// Argumentos de línea de comandos del emulador `rustboy`.
#[derive(Debug, Parser)]
#[command(
    name = "gb-desktop",
    version,
    about = "Emulador de Game Boy original (DMG) escrito en Rust"
)]
pub struct Cli {
    /// Ruta al archivo ROM (.gb) a cargar.
    #[arg(value_name = "ROM")]
    pub rom: PathBuf,

    /// Ruta opcional a una boot ROM DMG de 256 bytes.
    #[arg(long, value_name = "RUTA")]
    pub boot_rom: Option<PathBuf>,

    /// Factor de escalado entero de la ventana (por defecto 4x).
    #[arg(long, value_name = "N", default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=16))]
    pub scale: u32,

    /// Paleta visual para los 4 tonos DMG.
    #[arg(long, value_enum, default_value_t = PaletteChoice::Green)]
    pub palette: PaletteChoice,

    /// Desactiva la salida de audio.
    #[arg(long)]
    pub no_audio: bool,

    /// Directorio alternativo donde leer y guardar los archivos `.sav`.
    #[arg(long, value_name = "DIR")]
    pub save_dir: Option<PathBuf>,

    /// Ejecuta sin abrir ventana gráfica (útil para tests automatizados).
    #[arg(long)]
    pub headless: bool,

    /// Número de frames a ejecutar antes de salir (junto con `--headless`).
    #[arg(long, value_name = "N")]
    pub frames: Option<u64>,

    /// Guarda una captura PNG del último frame al terminar.
    #[arg(long, value_name = "PNG")]
    pub screenshot: Option<PathBuf>,

    /// Imprime por salida estándar los bytes enviados al puerto serie (tests de Blargg).
    #[arg(long)]
    pub serial: bool,

    /// Activa el formato de traza compatible con `gameboy-doctor`.
    #[arg(long)]
    pub doctor: bool,

    /// Archivo de destino para el volcado de `gameboy-doctor`.
    #[arg(long, value_name = "ARCHIVO")]
    pub doctor_out: Option<PathBuf>,

    /// Imprime cada instrucción ejecutada con desensamblado y registros.
    #[arg(long)]
    pub trace: bool,

    /// Inicia con el depurador interactivo activado.
    #[arg(long)]
    pub debug: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Err(message) = run(&cli) {
        eprintln!("Error: {message}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Carga la ROM, inicializa `GameBoy` y lanza el modo headless o la ventana interactiva.
fn run(cli: &Cli) -> Result<(), String> {
    let rom_bytes = fs::read(&cli.rom)
        .map_err(|err| format!("no se pudo leer la ROM '{}': {err}", cli.rom.display()))?;

    let boot_rom = match &cli.boot_rom {
        Some(path) => {
            let bytes = fs::read(path).map_err(|err| {
                format!("no se pudo leer la boot ROM '{}': {err}", path.display())
            })?;
            let array: [u8; 256] = bytes.as_slice().try_into().map_err(|_| {
                GbError::InvalidBootRomSize {
                    actual_bytes: bytes.len(),
                }
                .to_string()
            })?;
            Some(array)
        }
        None => None,
    };

    let expected_checksum = CartridgeHeader::compute_checksum(&rom_bytes);
    let mut gb = GameBoy::new(rom_bytes.clone(), boot_rom, Some(Box::new(SystemClock)))
        .map_err(|err| format!("ROM '{}' inválida: {err}", cli.rom.display()))?;

    let header = &gb.bus.cartridge.header;
    if !header.header_checksum_valid {
        eprintln!(
            "Aviso: checksum de cabecera inválido (en ROM: 0x{:02X}, calculado: 0x{:02X}). Continuando carga.",
            header.header_checksum, expected_checksum
        );
    }

    let save_path = resolve_save_path(cli);
    load_battery_save(&mut gb, &save_path);

    if cli.debug {
        print_header(cli, &gb.bus.cartridge.header, expected_checksum);
        let result = debugger::run_terminal_debugger(&mut gb);
        flush_save_if_dirty(&mut gb, &save_path)?;
        return result;
    }

    if cli.headless {
        return run_headless(cli, &mut gb, &save_path);
    }

    print_header(cli, &gb.bus.cartridge.header, expected_checksum);
    run_window(cli, &mut gb, &rom_bytes, boot_rom, &save_path)
}

/// Calcula la ruta del archivo `.sav` (junto a la ROM o dentro de `--save-dir`).
fn resolve_save_path(cli: &Cli) -> PathBuf {
    let sav_with_ext = cli.rom.with_extension("sav");
    match &cli.save_dir {
        Some(dir) => {
            let file_name = sav_with_ext
                .file_name()
                .unwrap_or_else(|| std::ffi::OsStr::new("save.sav"));
            dir.join(file_name)
        }
        None => sav_with_ext,
    }
}

/// Carga el archivo `.sav` si el cartucho tiene batería y el archivo existe.
fn load_battery_save(gb: &mut GameBoy, save_path: &Path) {
    if !gb.bus.cartridge.header.has_battery {
        return;
    }
    match fs::read(save_path) {
        Ok(bytes) => {
            if let Err(err) = gb.bus.cartridge.load_save_data(&bytes) {
                eprintln!("Aviso: no se pudo cargar '{}': {err}", save_path.display());
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => {
            eprintln!("Aviso: no se pudo leer '{}': {err}", save_path.display());
        }
    }
}

/// Guarda el archivo `.sav` en disco si el cartucho tiene batería y hay cambios pendientes.
fn flush_save_if_dirty(gb: &mut GameBoy, save_path: &Path) -> Result<(), String> {
    if !gb.bus.cartridge.header.has_battery || !gb.bus.cartridge.ram_dirty {
        return Ok(());
    }
    let Some(data) = gb
        .bus
        .cartridge
        .save_data()
        .map_err(|err| format!("error al exportar guardado: {err}"))?
    else {
        return Ok(());
    };
    if let Some(parent) = save_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| {
                format!(
                    "no se pudo crear el directorio '{}': {err}",
                    parent.display()
                )
            })?;
        }
    }
    fs::write(save_path, data)
        .map_err(|err| format!("no se pudo guardar '{}': {err}", save_path.display()))?;
    gb.bus.cartridge.ram_dirty = false;
    Ok(())
}

/// Abre el archivo o salida estándar para `gameboy-doctor` cuando `--doctor` está activo.
fn open_doctor_writer(cli: &Cli, gb: &mut GameBoy) -> Result<Option<Box<dyn Write>>, String> {
    if !cli.doctor {
        return Ok(None);
    }
    gb.bus.fixed_ly = true;
    let writer: Box<dyn Write> = match &cli.doctor_out {
        Some(path) => {
            let file = File::create(path)
                .map_err(|err| format!("no se pudo crear '{}': {err}", path.display()))?;
            Box::new(BufWriter::new(file))
        }
        None => Box::new(BufWriter::new(io::stdout())),
    };
    Ok(Some(writer))
}

/// Ejecuta exactamente un frame (al menos `70.224` T-cycles) registrando `doctor` y `--trace` si procede.
fn step_one_frame(
    gb: &mut GameBoy,
    doctor: &mut Option<Box<dyn Write>>,
    trace: &mut Option<TraceBuffer>,
) -> Result<(), String> {
    let mut cycles = 0;
    while cycles < TCYCLES_PER_FRAME {
        let will_exec = if doctor.is_some() || trace.is_some() {
            gb.cpu.will_execute_instruction(&gb.bus)
        } else {
            false
        };
        if will_exec {
            if let Some(out) = doctor.as_mut() {
                write_doctor_line(out, gb)
                    .map_err(|err| format!("error escribiendo el log de doctor: {err}"))?;
            }
            if let Some(buf) = trace.as_mut() {
                buf.record(gb);
            }
        }
        let step_cycles = match gb.step() {
            Ok(c) => c,
            Err(err) => {
                if let Some(buf) = trace.as_ref() {
                    dump_trace_on_error(buf);
                }
                return Err(format!("emulación detenida: {err}"));
            }
        };
        cycles += step_cycles;
    }
    Ok(())
}

/// Vuelca por `stderr` las últimas instrucciones del buffer circular cuando `--trace` está activo.
fn dump_trace_on_error(trace: &TraceBuffer) {
    let lines = trace.format_all();
    if lines.is_empty() {
        return;
    }
    eprintln!(
        "--- Últimas {} instrucciones ejecutadas (--trace) ---",
        lines.len()
    );
    for line in lines {
        eprintln!("  {line}");
    }
}

/// Ejecuta `--frames N` frames sin ventana, con `--doctor`, `--trace`, `--serial` y `--screenshot` opcionales.
fn run_headless(cli: &Cli, gb: &mut GameBoy, save_path: &Path) -> Result<(), String> {
    let frames = cli
        .frames
        .ok_or_else(|| "--headless requiere --frames N".to_string())?;

    let mut doctor = open_doctor_writer(cli, gb)?;
    let mut trace = cli.trace.then(|| TraceBuffer::new(DEFAULT_TRACE_CAPACITY));
    // Si el log de doctor va a stdout, la salida serie va a stderr para no mezclarlas.
    let serial_to_stderr = cli.doctor && cli.doctor_out.is_none();

    let mut result = Ok(());
    for _ in 0..frames {
        if let Err(err) = step_one_frame(gb, &mut doctor, &mut trace) {
            result = Err(err);
            break;
        }
        if cli.serial {
            flush_serial(gb, serial_to_stderr)?;
        }
    }

    if cli.serial {
        flush_serial(gb, serial_to_stderr)?;
    }
    if let Some(out) = doctor.as_mut() {
        out.flush()
            .map_err(|err| format!("error escribiendo el log de doctor: {err}"))?;
    }
    if let Some(path) = &cli.screenshot {
        save_screenshot_png(path, gb.framebuffer(), cli.palette)?;
    }
    flush_save_if_dirty(gb, save_path)?;
    result
}

/// Bucle principal interactivo con ventana `minifb`, entrada de teclado y limitador a 59,7275 FPS.
fn run_window(
    cli: &Cli,
    gb: &mut GameBoy,
    rom_bytes: &[u8],
    boot_rom: Option<[u8; 256]>,
    save_path: &Path,
) -> Result<(), String> {
    let game_title = resolve_game_title(cli, gb);
    let win_width = SCREEN_WIDTH * (cli.scale as usize);
    let win_height = SCREEN_HEIGHT * (cli.scale as usize);

    let options = WindowOptions {
        resize: true,
        scale_mode: ScaleMode::AspectRatioStretch,
        ..WindowOptions::default()
    };

    let initial_title = format!("rustboy - {game_title} | 0.0 FPS");
    let mut window = Window::new(&initial_title, win_width, win_height, options)
        .map_err(|err| format!("no se pudo abrir la ventana gráfica: {err}"))?;
    // Desactivamos el limitador entero interno de minifb para gobernar exactamente 59,7275 FPS.
    window.set_target_fps(0);

    let mut doctor = open_doctor_writer(cli, gb)?;
    let mut trace = cli.trace.then(|| TraceBuffer::new(DEFAULT_TRACE_CAPACITY));
    let serial_to_stderr = cli.doctor && cli.doctor_out.is_none();

    let audio = if cli.no_audio {
        None
    } else {
        match AudioOutput::new() {
            Ok(out) => {
                gb.bus.apu.set_sample_rate(out.sample_rate());
                Some(out)
            }
            Err(err) => {
                eprintln!("Aviso: audio desactivado ({err}).");
                None
            }
        }
    };
    let mut audio_scratch: Vec<StereoSample> = Vec::with_capacity(1024);

    let mut rgb_buffer = [0u32; SCREEN_WIDTH * SCREEN_HEIGHT];
    render_to_rgb32(gb.framebuffer(), cli.palette, &mut rgb_buffer);

    let mut paused = false;
    let mut screenshot_index: u32 = 1;
    let mut next_deadline = Instant::now() + FRAME_DURATION;
    let mut fps_timer = Instant::now();
    let mut fps_frames: u32 = 0;
    let mut save_timer = Instant::now();

    while window.is_open() && !window.is_key_down(Key::Escape) {
        // Tecla P: alternar pausa.
        if window.is_key_pressed(Key::P, KeyRepeat::No) {
            paused = !paused;
            if paused {
                if let Some(out) = &audio {
                    out.clear();
                }
                window.set_title(&format!("rustboy - {game_title} | [PAUSA]"));
            } else {
                next_deadline = Instant::now() + FRAME_DURATION;
                fps_timer = Instant::now();
                fps_frames = 0;
            }
        }

        // Tecla R: reinicio en caliente conservando la RAM/RTC del cartucho.
        if window.is_key_pressed(Key::R, KeyRepeat::No) {
            let saved_data = gb.bus.cartridge.save_data().ok().flatten();
            let ram_dirty = gb.bus.cartridge.ram_dirty;
            let mut reset_gb =
                GameBoy::new(rom_bytes.to_vec(), boot_rom, Some(Box::new(SystemClock)))
                    .map_err(|err| format!("error al reiniciar la ROM: {err}"))?;
            if let Some(data) = saved_data {
                let _ = reset_gb.bus.cartridge.load_save_data(&data);
                reset_gb.bus.cartridge.ram_dirty = ram_dirty;
            }
            if cli.doctor {
                reset_gb.bus.fixed_ly = true;
            }
            if let Some(out) = &audio {
                reset_gb.bus.apu.set_sample_rate(out.sample_rate());
                out.clear();
            }
            *gb = reset_gb;
            if let Some(buf) = trace.as_mut() {
                buf.clear();
            }
            render_to_rgb32(gb.framebuffer(), cli.palette, &mut rgb_buffer);
            next_deadline = Instant::now() + FRAME_DURATION;
        }

        // Tecla F12: guardar captura PNG numerada sin detener la partida.
        if window.is_key_pressed(Key::F12, KeyRepeat::No) {
            let path = next_screenshot_path(&mut screenshot_index);
            match save_screenshot_png(&path, gb.framebuffer(), cli.palette) {
                Ok(()) => eprintln!("Captura guardada en '{}'", path.display()),
                Err(err) => eprintln!("Aviso: {err}"),
            }
        }

        let turbo = window.is_key_down(Key::Tab);
        update_joypad_from_window(&window, gb);

        if !paused {
            step_one_frame(gb, &mut doctor, &mut trace)?;
            if let Some(out) = &audio {
                audio_scratch.clear();
                gb.drain_audio_samples(&mut audio_scratch);
                out.push_samples(&audio_scratch);
            }
            if cli.serial {
                flush_serial(gb, serial_to_stderr)?;
            }
            render_to_rgb32(gb.framebuffer(), cli.palette, &mut rgb_buffer);
            fps_frames += 1;
        }

        window
            .update_with_buffer(&rgb_buffer, SCREEN_WIDTH, SCREEN_HEIGHT)
            .map_err(|err| format!("error al actualizar la ventana: {err}"))?;

        if !paused {
            let elapsed = fps_timer.elapsed();
            if elapsed >= TITLE_UPDATE_INTERVAL {
                let fps = f64::from(fps_frames) / elapsed.as_secs_f64();
                let suffix = if turbo { " [TURBO]" } else { "" };
                window.set_title(&format!("rustboy - {game_title} | {fps:.1} FPS{suffix}"));
                fps_timer = Instant::now();
                fps_frames = 0;
            }
        }

        if save_timer.elapsed() >= SAVE_INTERVAL {
            if let Err(err) = flush_save_if_dirty(gb, save_path) {
                eprintln!("Aviso: {err}");
            }
            save_timer = Instant::now();
        }

        // Limitador de velocidad: con audio manda el buffer; sin audio, 59,7275 FPS.
        if paused {
            thread::sleep(Duration::from_millis(16));
            next_deadline = Instant::now() + FRAME_DURATION;
        } else if turbo {
            next_deadline = Instant::now() + FRAME_DURATION;
        } else if let Some(out) = &audio {
            out.wait_for_buffer_space();
        } else {
            pace_frame(&mut next_deadline);
        }
    }

    if let Some(out) = doctor.as_mut() {
        out.flush()
            .map_err(|err| format!("error escribiendo el log de doctor: {err}"))?;
    }
    if let Some(path) = &cli.screenshot {
        save_screenshot_png(path, gb.framebuffer(), cli.palette)?;
    }
    flush_save_if_dirty(gb, save_path)?;
    Ok(())
}

/// Espera hasta `next_deadline` combinando `sleep` y espera activa corta para clavar 59,7275 FPS.
fn pace_frame(next_deadline: &mut Instant) {
    let now = Instant::now();
    if *next_deadline > now {
        let remaining = *next_deadline - now;
        if remaining > SLEEP_SPIN_MARGIN {
            thread::sleep(remaining - SLEEP_SPIN_MARGIN);
        }
        while Instant::now() < *next_deadline {
            std::hint::spin_loop();
        }
    }
    *next_deadline += FRAME_DURATION;

    // Si el proceso estuvo bloqueado (p. ej. arrastrando la ventana), evita ráfagas al soltar.
    let after = Instant::now();
    if after > *next_deadline + FRAME_DURATION * 4 {
        *next_deadline = after + FRAME_DURATION;
    }
}

/// Sincroniza el estado de las teclas de `minifb` con los 8 botones del `Joypad`.
fn update_joypad_from_window(window: &Window, gb: &mut GameBoy) {
    gb.set_button(JoypadButton::Right, window.is_key_down(Key::Right));
    gb.set_button(JoypadButton::Left, window.is_key_down(Key::Left));
    gb.set_button(JoypadButton::Up, window.is_key_down(Key::Up));
    gb.set_button(JoypadButton::Down, window.is_key_down(Key::Down));
    gb.set_button(JoypadButton::A, window.is_key_down(Key::Z));
    gb.set_button(JoypadButton::B, window.is_key_down(Key::X));
    gb.set_button(JoypadButton::Start, window.is_key_down(Key::Enter));
    gb.set_button(
        JoypadButton::Select,
        window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift),
    );
}

/// Convierte los índices `0..=3` del framebuffer al formato `0x00RRGGBB` de `minifb`.
fn render_to_rgb32(
    fb: &[u8; SCREEN_WIDTH * SCREEN_HEIGHT],
    palette: PaletteChoice,
    out: &mut [u32; SCREEN_WIDTH * SCREEN_HEIGHT],
) {
    let colors = palette.colors();
    for (dst, &shade) in out.iter_mut().zip(fb.iter()) {
        *dst = colors[usize::from(shade & 0x03)];
    }
}

/// Guarda el framebuffer actual de 160x144 píxeles como imagen PNG RGB de 24 bits.
fn save_screenshot_png(
    path: &Path,
    fb: &[u8; SCREEN_WIDTH * SCREEN_HEIGHT],
    palette: PaletteChoice,
) -> Result<(), String> {
    let colors = palette.colors();
    let mut rgb_bytes = [0u8; SCREEN_WIDTH * SCREEN_HEIGHT * 3];
    for (i, &shade) in fb.iter().enumerate() {
        let color = colors[usize::from(shade & 0x03)];
        let base = i * 3;
        rgb_bytes[base] = ((color >> 16) & 0xFF) as u8;
        rgb_bytes[base + 1] = ((color >> 8) & 0xFF) as u8;
        rgb_bytes[base + 2] = (color & 0xFF) as u8;
    }

    let file = File::create(path)
        .map_err(|err| format!("no se pudo crear la captura '{}': {err}", path.display()))?;
    let writer = BufWriter::new(file);

    let mut encoder = Encoder::new(writer, SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
    encoder.set_color(ColorType::Rgb);
    encoder.set_depth(BitDepth::Eight);

    let mut png_writer = encoder
        .write_header()
        .map_err(|err| format!("error escribiendo cabecera PNG '{}': {err}", path.display()))?;
    png_writer
        .write_image_data(&rgb_bytes)
        .map_err(|err| format!("error guardando datos PNG '{}': {err}", path.display()))
}

/// Genera un nombre `screenshot_NNN.png` libre en el directorio actual para la tecla F12.
fn next_screenshot_path(counter: &mut u32) -> PathBuf {
    loop {
        let candidate = PathBuf::from(format!("screenshot_{:03}.png", *counter));
        *counter = counter.saturating_add(1);
        if !candidate.exists() || *counter == u32::MAX {
            return candidate;
        }
    }
}

/// Obtiene un nombre legible del juego usando el título de la cabecera o el nombre del archivo.
fn resolve_game_title(cli: &Cli, gb: &GameBoy) -> String {
    let header_title = gb.bus.cartridge.header.title.trim();
    if !header_title.is_empty() {
        return header_title.to_string();
    }
    cli.rom
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ROM")
        .to_string()
}

/// Escribe el estado de la CPU en el formato de Game Boy Doctor.
fn write_doctor_line(out: &mut dyn Write, gb: &GameBoy) -> io::Result<()> {
    let r = &gb.cpu.regs;
    let pc = r.pc;
    let mem = |offset: u16| gb.bus.read8(pc.wrapping_add(offset));
    writeln!(
        out,
        "A:{:02X} F:{:02X} B:{:02X} C:{:02X} D:{:02X} E:{:02X} H:{:02X} L:{:02X} SP:{:04X} PC:{:04X} PCMEM:{:02X},{:02X},{:02X},{:02X}",
        r.a,
        r.f(),
        r.b,
        r.c,
        r.d,
        r.e,
        r.h,
        r.l,
        r.sp,
        pc,
        mem(0),
        mem(1),
        mem(2),
        mem(3)
    )
}

/// Vuelca los bytes recibidos por el puerto serie y vacía el buffer (sin liberar su memoria).
fn flush_serial(gb: &mut GameBoy, to_stderr: bool) -> Result<(), String> {
    let buffer = &mut gb.bus.serial.output_buffer;
    if buffer.is_empty() {
        return Ok(());
    }
    let written = if to_stderr {
        let mut err = io::stderr();
        err.write_all(buffer).and_then(|()| err.flush())
    } else {
        let mut out = io::stdout();
        out.write_all(buffer).and_then(|()| out.flush())
    };
    buffer.clear();
    written.map_err(|err| format!("error escribiendo la salida serie: {err}"))
}

/// Imprime en español el resumen legible de la cabecera del cartucho.
fn print_header(cli: &Cli, header: &CartridgeHeader, expected_checksum: u8) {
    let display_title = if header.title.is_empty() {
        "(sin título)"
    } else {
        header.title.as_str()
    };

    let cgb_desc = match header.cgb_flag {
        CgbFlag::DmgOnly => "Solo DMG",
        CgbFlag::DmgAndCgb => "DMG + CGB",
        CgbFlag::CgbOnly => "Solo CGB",
    };

    let rom_kib = header.rom_size_bytes / 1024;
    let rom_banks = header.rom_size_bytes / (16 * 1024);
    let ram_kib = header.ram_size_bytes / 1024;
    let battery_str = if header.has_battery { "sí" } else { "no" };

    let checksum_status = if header.header_checksum_valid {
        "válido".to_string()
    } else {
        format!("INVÁLIDO, esperado 0x{expected_checksum:02X}")
    };

    println!("Archivo   : {}", cli.rom.display());
    println!("Título    : {display_title}");
    println!("Modo CGB  : {cgb_desc}");
    println!(
        "Tipo      : 0x{:02X} ({}, batería: {battery_str})",
        header.cartridge_type_code,
        header.cartridge_type_name()
    );
    println!(
        "Tamaño ROM: {rom_kib} KiB ({} bytes, {rom_banks} bancos)",
        header.rom_size_bytes
    );
    println!(
        "Tamaño RAM: {ram_kib} KiB ({} bytes)",
        header.ram_size_bytes
    );
    println!(
        "Checksum  : 0x{:02X} ({checksum_status})",
        header.header_checksum
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use png::{Decoder, Transformations};

    #[test]
    fn dmg_acid2_matches_reference_png_pixel_for_pixel() {
        let workspace_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let rom_path = workspace_dir.join("tests/roms/dmg-acid2/dmg-acid2.gb");
        let ref_path = workspace_dir.join("tests/roms/dmg-acid2/reference-dmg.png");

        let rom_bytes = fs::read(&rom_path).expect("debe existir dmg-acid2.gb en tests/roms");
        let mut gb = GameBoy::new(rom_bytes, None, None).expect("ROM dmg-acid2 válida");

        for _ in 0..30 {
            gb.run_frame().expect("ejecución de frame sin errores");
        }

        let mut actual_rgb = [0u32; SCREEN_WIDTH * SCREEN_HEIGHT];
        render_to_rgb32(gb.framebuffer(), PaletteChoice::Gray, &mut actual_rgb);

        let ref_file = File::open(&ref_path).expect("debe existir reference-dmg.png");
        let mut decoder = Decoder::new(io::BufReader::new(ref_file));
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
        let mut reader = decoder.read_info().expect("cabecera PNG válida");
        let mut buf = vec![0u8; reader.output_buffer_size().expect("tamaño PNG conocido")];
        let info = reader.next_frame(&mut buf).expect("datos PNG válidos");

        assert_eq!(info.width as usize, SCREEN_WIDTH);
        assert_eq!(info.height as usize, SCREEN_HEIGHT);

        let bytes = &buf[..info.buffer_size()];
        for (i, &actual) in actual_rgb.iter().enumerate() {
            let expected = match info.color_type {
                ColorType::Rgb => {
                    let b = i * 3;
                    (u32::from(bytes[b]) << 16)
                        | (u32::from(bytes[b + 1]) << 8)
                        | u32::from(bytes[b + 2])
                }
                ColorType::Rgba => {
                    let b = i * 4;
                    (u32::from(bytes[b]) << 16)
                        | (u32::from(bytes[b + 1]) << 8)
                        | u32::from(bytes[b + 2])
                }
                ColorType::Grayscale => {
                    let g = u32::from(bytes[i]);
                    (g << 16) | (g << 8) | g
                }
                ColorType::GrayscaleAlpha => {
                    let g = u32::from(bytes[i * 2]);
                    (g << 16) | (g << 8) | g
                }
                ColorType::Indexed => unreachable!("EXPAND convierte Indexed a RGB"),
            };
            assert_eq!(
                actual,
                expected,
                "diferencia en píxel ({}, {})",
                i % SCREEN_WIDTH,
                i / SCREEN_WIDTH
            );
        }
    }
}
