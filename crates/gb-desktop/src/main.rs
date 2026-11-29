//! Punto de entrada del frontend de escritorio `gb-desktop`.

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

// Dependencias de ventana, audio e imagen reservadas para las fases gráficas y de sonido.
use cpal as _;
use minifb as _;
use png as _;

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use gb_core::cartridge::header::{CartridgeHeader, CgbFlag};
use gb_core::gameboy::TCYCLES_PER_FRAME;
use gb_core::{GameBoy, GbError};

/// Paleta de colores seleccionable desde línea de comandos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PaletteChoice {
    /// Tonos verdes clásicos de la pantalla LCD DMG.
    Green,
    /// Escala de grises neutra de alto contraste.
    Gray,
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

/// Carga la ROM, inicializa `GameBoy` y muestra los metadatos de la cabecera.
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
    let mut gb = GameBoy::new(rom_bytes, boot_rom, None)
        .map_err(|err| format!("ROM '{}' inválida: {err}", cli.rom.display()))?;

    let header = &gb.bus.cartridge.header;
    if !header.header_checksum_valid {
        eprintln!(
            "Aviso: checksum de cabecera inválido (en ROM: 0x{:02X}, calculado: 0x{:02X}). Continuando carga.",
            header.header_checksum, expected_checksum
        );
    }

    if cli.headless {
        return run_headless(cli, &mut gb);
    }

    print_header(cli, header, expected_checksum);
    eprintln!("Aviso: la ventana llega en una fase posterior; usa --headless --frames N.");
    Ok(())
}

/// Ejecuta `--frames N` frames sin ventana, con `--doctor` y `--serial` opcionales.
fn run_headless(cli: &Cli, gb: &mut GameBoy) -> Result<(), String> {
    let frames = cli
        .frames
        .ok_or_else(|| "--headless requiere --frames N".to_string())?;

    // Log de gameboy-doctor: a archivo con --doctor-out o a stdout.
    let mut doctor: Option<Box<dyn Write>> = if cli.doctor {
        gb.bus.fixed_ly = true;
        Some(match &cli.doctor_out {
            Some(path) => {
                let file = File::create(path)
                    .map_err(|err| format!("no se pudo crear '{}': {err}", path.display()))?;
                Box::new(BufWriter::new(file))
            }
            None => Box::new(BufWriter::new(io::stdout())),
        })
    } else {
        None
    };

    // Si el log de doctor va a stdout, la salida serie va a stderr para no mezclarlas.
    let serial_to_stderr = cli.doctor && cli.doctor_out.is_none();

    let mut result = Ok(());
    'frames: for _ in 0..frames {
        let mut cycles = 0;
        while cycles < TCYCLES_PER_FRAME {
            if let Some(out) = doctor.as_mut() {
                if gb.cpu.will_execute_instruction(&gb.bus) {
                    if let Err(err) = write_doctor_line(out, gb) {
                        result = Err(format!("error escribiendo el log de doctor: {err}"));
                        break 'frames;
                    }
                }
            }
            match gb.step() {
                Ok(c) => cycles += c,
                Err(err) => {
                    result = Err(format!("emulación detenida: {err}"));
                    break 'frames;
                }
            }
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
    result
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
