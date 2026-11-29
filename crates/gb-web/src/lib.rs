//! Punto de entrada WebAssembly (`gb-web`) expuesto al navegador mediante `wasm-bindgen`.

use js_sys as _;
use wasm_bindgen::prelude::*;
use web_sys as _;

/// Envoltorio WebAssembly alrededor de `gb_core::GameBoy` (se completará en la Fase 9).
#[wasm_bindgen]
pub struct WasmEmulator {
    initialized: bool,
}

#[wasm_bindgen]
impl WasmEmulator {
    /// Constructor básico para verificar el enlace WASM desde la Fase 0.
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        let _ = gb_core::gameboy::CLOCK_SPEED_HZ;
        Self { initialized: false }
    }

    /// Indica si hay una ROM cargada en la instancia actual.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }
}

impl Default for WasmEmulator {
    fn default() -> Self {
        Self::new()
    }
}
