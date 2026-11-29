//! Punto de entrada del frontend de escritorio `gb-desktop`.

// Referenciamos las dependencias del frontend declaradas en Fase 0 para verificar su enlace
use clap as _;
use cpal as _;
use minifb as _;
use png as _;

use std::process::ExitCode;

fn main() -> ExitCode {
    let err = gb_core::GbError::NotImplemented("gb-desktop CLI (Fase 1)");
    eprintln!("rustboy: {err}");
    ExitCode::SUCCESS
}
