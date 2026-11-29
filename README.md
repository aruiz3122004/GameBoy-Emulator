# rustboy

Emulador de **Game Boy original (DMG)** escrito en Rust, organizado como workspace modular (`gb-core`, `gb-desktop` y `gb-web`), determinista, sin `unsafe` (`#![forbid(unsafe_code)]`) y compatible con `wasm32`.

> **Estado actual:** **Fase 4 / 8** completada *(PPU por scanline + ventana `minifb` + input + limitador a 59,7275 FPS)* — las fases 9 y 10 de `docs/SPEC.md` corresponden al frontend web y pulido final.

---

## Buscador inteligente (índice rápido por tema y palabra clave)

Haz clic en cualquier tema o usa `Ctrl+F` sobre las etiquetas para saltar directo a lo que buscas:

| Qué necesitas | Palabras clave | Ir a |
| :--- | :--- | :--- |
| Jugar ahora con `tobu.gb` o tu ROM | `jugar`, `tobu.gb`, `cargo run`, `rom`, `controles` | [Cómo correr juegos `.gb`](#-cómo-correr-juegos-gb) |
| Teclas, turbo, pausa, reset, capturas | `flechas`, `Z`, `X`, `Tab`, `F12`, `P`, `R`, `Esc` | [Controles y atajos](#-controles-y-atajos) |
| Opciones de consola y depuración | `--scale`, `--palette`, `--headless`, `--serial`, `--doctor` | [Opciones de línea de comandos](#-opciones-de-línea-de-comandos) |
| Estructura del repositorio | `crates`, `gb-core`, `gb-desktop`, `tests/roms`, `docs` | [Mapa de carpetas](#-mapa-de-carpetas) |
| Diseño interno y propiedad | `GameBoy`, `Cpu`, `Bus`, `Ppu`, `Timer`, `Joypad`, `wasm32` | [Arquitectura del emulador](#-arquitectura-del-emulador) |
| Progreso por fases | `fase 0`, `fase 4`, `MBC3`, `APU`, `roadmap` | [Estado actual (Fase 4/8)](#-estado-actual-fase-48) |
| Suites y tests verificados | `Blargg`, `cpu_instrs`, `dmg-acid2`, `tobu.gb`, `clippy` | [Pruebas realizadas](#-pruebas-realizadas) |

---

## Cómo correr juegos `.gb`

El proyecto ya incluye una ROM homebrew DMG lista para probar en `tests/roms/homebrew/tobu.gb` (*Tobu Tobu Girl*, `MBC1`, ignorada en git por `.gitignore`).

### Compilar y jugar en ventana (`~59.73 FPS`)
```powershell
cargo run --release -p gb-desktop -- tests/roms/homebrew/tobu.gb
```

Si quieres cargar cualquier otra ROM DMG (`MBC0` o `MBC1`) desde tu PC:
```powershell
cargo run --release -p gb-desktop -- "C:\ruta\a\tu_juego.gb"
```

> **Nota sobre compatibilidad actual:** `rustboy` emula **Game Boy original (DMG)**. Las ROMs marcadas como *solo Game Boy Color* (`CgbOnly`) se rechazan con un mensaje claro, y los mappers `MBC2`, `MBC3` y `MBC5` llegan en la **Fase 5**.

### Controles y atajos

| Tecla | Acción en Game Boy / Emulador |
| :--- | :--- |
| **Flechas** | Cruceta (Arriba / Abajo / Izquierda / Derecha) |
| **Z** / **X** | Botón **A** / Botón **B** |
| **Enter** / **Shift** | **Start** / **Select** |
| **Tab** (mantener) | Modo turbo (sin límite de FPS) |
| **P** | Pausar / reanudar |
| **R** | Reiniciar ROM (conserva RAM del cartucho) |
| **F12** | Guardar captura PNG (`screenshot_NNN.png`) |
| **Esc** | Salir |

<details>
<summary><strong>Opciones de línea de comandos (CLI)</strong></summary>

```text
gb-desktop <ROM> [OPCIONES]
```

| Flag | Descripción |
| :--- | :--- |
| `--boot-rom <RUTA>` | Carga una boot ROM DMG opcional de 256 bytes. |
| `--scale <N>` | Factor de escalado entero de la ventana (`1..=16`, por defecto `4`). |
| `--palette <green\|gray>` | Paleta DMG: verde clásico (`green`, defecto) o escala de grises (`gray`). |
| `--headless --frames N` | Ejecuta `N` frames sin abrir ventana gráfica. |
| `--screenshot <PNG>` | Guarda una captura PNG de `160x144` al finalizar. |
| `--serial` | Imprime por `stdout` los bytes enviados al puerto serie (tests de Blargg). |
| `--doctor` / `--doctor-out <ARCHIVO>` | Genera traza compatible con `gameboy-doctor`. |
| `--no-audio`, `--save-dir`, `--trace`, `--debug` | Flags reservados para las próximas fases (APU, `.sav` y depurador). |

</details>

---

## Estado actual (Fase 4/8)

| Fase | Contenido | Estado |
| :---: | :--- | :---: |
| **0** | Diseño del workspace, firmas públicas y modelo de propiedad | Completada |
| **1** | Bus completo, OAM DMA, cartucho (`Mbc0`, `Mbc1`) y CLI con `clap` | Completada |
| **2** | CPU LR35902 completa (base + `0xCB`), interrupciones, `--headless` y `--doctor` | Completada |
| **3** | Timer hardware (`DIV`/`TIMA`/`TMA`/`TAC`), Joypad (`0xFF00`) y puerto serie | Completada |
| **4** | PPU por scanline (modos 0-3, STAT OR, fondo, window, sprites) + `minifb` + 59,7275 FPS | **Completada** |
| **5** | Mappers `Mbc2`, `Mbc3` (con RTC), `Mbc5` y guardado automático `.sav` | Pendiente |
| **6** | APU (4 canales) y salida de audio con `cpal` | Pendiente |
| **7** | Precisión por M-cycle, bloqueo VRAM/OAM y suite de Mooneye | Pendiente |
| **8** | Desensamblador y depurador interactivo por terminal | Pendiente |

*(Las fases 9 y 10 en [docs/SPEC.md](docs/SPEC.md) cubren la interfaz web `gb-web` en WASM y el pulido final).*

---

<details>
<summary><strong>Mapa de carpetas del proyecto</strong></summary>

```text
GameBoy Emulator/
├── Cargo.toml                  # Workspace raíz (gb-core, gb-desktop, gb-web)
├── crates/
│   ├── gb-core/                # Núcleo puro, determinista y compatible con wasm32
│   │   └── src/
│   │       ├── lib.rs          # #![forbid(unsafe_code)], sin unwrap/expect/panic
│   │       ├── gameboy.rs      # Estructura raíz GameBoy (step, run_frame, framebuffer)
│   │       ├── bus.rs          # Mapa 0x0000..=0xFFFF, I/O y OAM DMA
│   │       ├── ppu.rs          # PPU por scanline (160x144, STAT OR, BG/Win/Sprites)
│   │       ├── timer.rs        # Contador interno 16-bit, flancos TAC/TIMA y recarga
│   │       ├── joypad.rs       # Matriz P14/P15 e interrupción por flanco de bajada
│   │       ├── serial.rs       # Puerto serie básico (FF01/FF02)
│   │       ├── interrupts.rs   # Registros IE / IF y prioridad de vectores
│   │       ├── error.rs        # Enum GbError y alias GbResult
│   │       ├── cpu/            # CPU Sharp LR35902 (registers, alu, instructions, cb, disasm)
│   │       ├── cartridge/      # Cabecera ROM y mappers (mbc0..mbc5)
│   │       └── apu/            # Esqueleto de canales de audio (Fase 6)
│   ├── gb-desktop/             # Frontend nativo CLI + ventana minifb + capturas PNG
│   └── gb-web/                 # Esqueleto WebAssembly (wasm-bindgen, Fase 9)
├── docs/
│   ├── ESTADO.md               # Bitácora técnica de decisiones y tests por fase
│   └── SPEC.md                 # Especificación completa de hardware y fases
├── tests/roms/                 # ROMs de prueba (ignoradas por git)
│   ├── blargg/                 # Suites cpu_instrs, instr_timing, halt_bug, etc.
│   ├── dmg-acid2/              # dmg-acid2.gb + reference-dmg.png
│   └── homebrew/               # tobu.gb para pruebas jugables locales
└── tools/gameboy-doctor/       # Referencias y herramienta de comparación de trazas
```

</details>

<details>
<summary><strong>Arquitectura del emulador</strong></summary>

```mermaid
flowchart LR
    Frontend["gb-desktop (minifb) / gb-web (WASM)"] -->|"set_button / run_frame / framebuffer"| GB["GameBoy"]
    GB -->|"posee"| CPU["Cpu (LR35902)"]
    GB -->|"posee"| BUS["Bus (0x0000..=0xFFFF)"]
    CPU -->|"&mut Bus en step()"| BUS
    BUS --> Cart["Cartridge (Mbc0 / Mbc1)"]
    BUS --> PPU["Ppu (160x144)"]
    BUS --> Timer["Timer (DIV/TIMA)"]
    BUS --> Joypad["Joypad (FF00)"]
    BUS --> Serial["Serial (FF01/FF02)"]
    BUS --> Int["Interrupts (IE/IF)"]
    BUS --> APU["Apu (Fase 6)"]
```

- **Propiedad simple sin `Rc<RefCell<>>`:** `GameBoy` posee `Cpu` y `Bus`; en cada instrucción la CPU recibe `&mut Bus`.
- **Núcleo puro (`gb-core`):** sin `unsafe`, sin `unwrap`/`expect`/`panic` fuera de tests, sin hilos ni `std::time` (el reloj RTC usa el trait `Clock` inyectable).
- **Limitador de FPS en escritorio:** `gb-desktop` sincroniza cada frame a `70.224 / 4.194.304` s (`59,7275 FPS`) combinando `thread::sleep` y espera activa corta.

</details>

<details>
<summary><strong>Pruebas realizadas y cómo verificarlas</strong></summary>

### Comandos de verificación rápida
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p gb-core -p gb-web --target wasm32-unknown-unknown
```

### Resultados verificados en Fase 4
| Prueba | Alcance | Resultado |
| :--- | :--- | :--- |
| **Tests unitarios (`cargo test --workspace`)** | `gb-core` (59 tests: CPU, Bus, PPU, Timer, Joypad, Cartridge) + `gb-desktop` (1 test) | **60/60 en verde** |
| **Blargg `cpu_instrs`** (`--headless --frames 4500 --serial`) | Subtests `01`..`11` | **`Passed all tests`** |
| **Blargg `instr_timing`** (`--headless --frames 120 --serial`) | Temporización de instrucciones | **`Passed`** |
| **Blargg `02-interrupts`** (`--headless --frames 120 --serial`) | Despacho y prioridad de interrupciones | **`Passed`** |
| **`dmg-acid2`** (`--headless --frames 30 --palette gray --screenshot`) | Comparación píxel a píxel contra `reference-dmg.png` | **0 / 23.040 píxeles distintos** |
| **Juego real `tobu.gb`** (`--headless --frames 2000`) | Ejecución continua de juego `MBC1` en DMG | **Sin errores** |

</details>
