<p align="right">
  <a href="README.md">
    <img src="https://img.shields.io/badge/Language-English-blue?style=for-the-badge" alt="Read in English">
  </a>
</p>

# rustboy

Emulador de **Game Boy original (DMG)** escrito en Rust como workspace modular (`gb-core`, `gb-desktop` y `gb-web`), determinista, sin `unsafe` en el núcleo (`#![forbid(unsafe_code)]`) y compilable a WebAssembly (`wasm32-unknown-unknown`).

> **Estado:** **Fase 10 completada** · Núcleo DMG · Depurador interactivo (`--debug`) · Escritorio (`minifb` + `cpal` + `.sav`) · Web (`wasm-bindgen` + Web Audio + IndexedDB) · CI/CD en GitHub Actions.
>
> **Demo en el navegador (GitHub Pages):** https://aruiz3122004.github.io/rustboy/

---

## Índice rápido

| Sección | Contenido | Ir |
| :--- | :--- | :--- |
| **Demostración** | Capturas del emulador | [Ver](#demostración-visual) |
| **Jugar en local** | Compilar y ejecutar `gb-desktop` + CLI | [Ver](#cómo-compilar-y-ejecutar-en-local-gb-desktop) |
| **Jugar en navegador** | Compilar `gb-web` (WASM) y GitHub Pages | [Ver](#cómo-compilar-y-probar-en-el-navegador-gb-web--wasm) |
| **ROMs y catálogo web** | Dónde conseguir `.gb`, compatibilidad, legalidad y `catalog.json` | [Ver](#roms-homebrew-compatibilidad-y-catálogo-web) |
| **Controles** | Mapeo de teclado y controles táctiles | [Ver](#controles) |
| **Arquitectura y fases** | Diagrama Mermaid, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) y roadmap | [Ver](#arquitectura-y-fases-de-desarrollo) |
| **Tests y rendimiento** | Suite de pruebas, Blargg, `dmg-acid2` y FPS en headless | [Ver](#tests-y-rendimiento) |
| **Limitaciones y licencia** | Alcance DMG actual y licencia `MIT` | [Ver](#limitaciones-conocidas) |

---

## Demostración visual

| | |
| :---: | :---: |
| ![Captura 1 de rustboy](imgs/emugb_1.png) | ![Captura 2 de rustboy](imgs/emugb_2.png) |
| ![Captura 3 de rustboy](imgs/emugb_3.png) | ![Captura 4 de rustboy](imgs/emugb_4.png) |

---

## Cómo compilar y ejecutar en local (`gb-desktop`)

### Requisitos
- Toolchain estable de **Rust** (`rustup` / `cargo`).

### Ejecutar una ROM en ventana (`59,7275 FPS`)
```powershell
cargo run --release -p gb-desktop -- crates/gb-web/www/roms/tobu.gb
```

Para cargar cualquier otra ROM `.gb` desde tu equipo:
```powershell
cargo run --release -p gb-desktop -- "C:\ruta\a\tu_juego.gb"
```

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
| `--no-audio` | Desactiva la salida de audio (`cpal`). |
| `--save-dir <DIR>` | Directorio alternativo donde leer/guardar archivos `.sav`. |
| `--headless --frames N` | Ejecuta `N` frames sin abrir ventana gráfica. |
| `--screenshot <PNG>` | Guarda una captura PNG de `160×144` al finalizar. |
| `--serial` | Imprime por `stdout` los bytes enviados al puerto serie (tests de Blargg). |
| `--doctor` / `--doctor-out <ARCHIVO>` | Genera traza compatible con `gameboy-doctor`. |
| `--trace` | Vuelca las últimas instrucciones ejecutadas si ocurre un error. |
| `--debug` | Inicia el depurador interactivo por terminal (breakpoints, watchpoints, `step`, volcados). |

</details>

---

## Cómo compilar y probar en el navegador (`gb-web` / WASM)

La interfaz web (`crates/gb-web/www/`) incluye barra lateral con catálogo precargado, canvas `160×144` redimensionable y pantalla completa, selector de paletas, teclado + controles táctiles multitouch, carga por selector o arrastre, guardado automático en **IndexedDB** (más exportar/importar `.sav`), audio estéreo vía **AudioWorklet** y panel de depuración (registros, desensamblado y visor de los 384 tiles de VRAM).

<details>
<summary><strong>Compilar y servir la versión web en local</strong></summary>

1. Instala el target `wasm32` y `wasm-pack` (una sola vez):
   ```powershell
   rustup target add wasm32-unknown-unknown
   cargo install wasm-pack
   ```
2. Compila el paquete WASM (`--dev` para iterar en segundos o `--release` para producción):
   ```powershell
   wasm-pack build crates/gb-web --target web --release --out-dir www/pkg
   ```
3. Sirve `crates/gb-web/www` por HTTP (necesario para módulos ES y `AudioWorklet`):
   ```powershell
   python -m http.server -d crates/gb-web/www 8080
   ```
4. Abre `http://localhost:8080` en el navegador.

</details>

<details>
<summary><strong>Despliegue automático en GitHub Pages</strong></summary>

El workflow [`.github/workflows/deploy-pages.yml`](.github/workflows/deploy-pages.yml) compila `gb-web` con `wasm-pack` y publica `crates/gb-web/www` en GitHub Pages al hacer `push` a `main` o mediante ejecución manual (`workflow_dispatch`). Requiere repositorio público (en GitHub Free) o GitHub Pro/Education.

</details>

---

## ROMs homebrew, compatibilidad y catálogo web

`rustboy` **no incluye ROMs comerciales** ni la Boot ROM original de Nintendo.

### 1. Dónde conseguir juegos `.gb` legales
- **Homebrew Hub** ([hh.gbdev.io](https://hh.gbdev.io/)): catálogo abierto de homebrew de Game Boy; filtra por plataforma **GB** y revisa la licencia en cada ficha.
- **GitHub Releases**: muchos proyectos publican el `.gb` listo para descargar junto con su archivo `LICENSE`:
  - **Tobu Tobu Girl** (`MBC1`, código MIT / assets CC BY 4.0, *incluido en el catálogo web*): [github.com/SimonLarsen/tobutobugirl](https://github.com/SimonLarsen/tobutobugirl)
  - **Porklike GB** (roguelike por turnos, código MIT): [github.com/binji/porklike.gb](https://github.com/binji/porklike.gb)

### 2. Qué ROMs acepta y cuáles rechaza `rustboy`

| Criterio | ✅ SÍ acepta | ❌ NO acepta |
| :--- | :--- | :--- |
| **Hardware** | **Game Boy original (DMG)** y juegos duales **DMG + GBC** (`0x0143 = 0x80`, en modo DMG) | Exclusivos de **Game Boy Color** (`CgbOnly`, `0x0143 = 0xC0`) |
| **Mappers (MBC)** | `MBC0` (ROM ONLY), `MBC1`, `MBC2`, `MBC3` (+RTC) y `MBC5` | Mappers especiales no implementados (`HuC1`, `MMM01`, `Pocket Camera`, etc.) |
| **Integridad** | Archivo `.gb` cuyo tamaño coincide con la cabecera (`0x0148`) | Archivos recortados o corruptos con tamaño inválido |
| **Legalidad (para subir a GitHub)** | Homebrew con licencia abierta (**MIT, Apache-2.0, BSD, GPL, CC0, CC BY**) con atribución | ROMs comerciales con copyright o homebrew *"All rights reserved"* |

> Por seguridad legal, [`.gitignore`](.gitignore) ignora todos los `*.gb`, `*.gbc`, `*.sav`, `*.rtc` y `tests/roms/*`, haciendo excepción únicamente con las ROMs homebrew autorizadas en `crates/gb-web/www/roms/*.gb`.

<details>
<summary><strong>3. Cómo añadir un juego nuevo al catálogo web</strong></summary>

1. Copia el archivo `.gb` (con licencia de libre redistribución) dentro de `crates/gb-web/www/roms/` (por ejemplo `porklike.gb`).
2. Agrega una entrada al arreglo de [`crates/gb-web/www/roms/catalog.json`](crates/gb-web/www/roms/catalog.json):
   ```json
   {
     "id": "porklike",
     "title": "Porklike GB",
     "author": "Ben Smith",
     "license": "MIT",
     "file": "./roms/porklike.gb",
     "description": "Roguelike minimalista por turnos."
   }
   ```
3. Recarga la web (`http://localhost:8080` o tu GitHub Pages tras hacer push) y aparecerá en la barra lateral **Juegos precargados** con su botón de inicio.

</details>

---

## Controles

| Acción Game Boy | Escritorio (`gb-desktop`) | Web (`gb-web`) |
| :--- | :--- | :--- |
| **Cruceta** | Flechas | Flechas / `W A S D` / D-Pad táctil |
| **Botón A** | `Z` | `Z` / `J` / botón táctil `A` |
| **Botón B** | `X` | `X` / `K` / botón táctil `B` |
| **Start** | `Enter` | `Enter` / botón táctil `START` |
| **Select** | `Shift` | `Shift` / `Backspace` / botón táctil `SELECT` |
| **Pausa / Reanudar** | `P` | `Espacio` / botón de pausa |
| **Turbo** | `Tab` (mantener) | `Tab` (mantener) |
| **Reiniciar** | `R` | Botón de reinicio |
| **Captura PNG / Salir** | `F12` / `Esc` | — |

---

## Arquitectura y fases de desarrollo

Documentación técnica detallada en [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```mermaid
flowchart LR
    Front["gb-desktop (minifb + cpal) / gb-web (WASM)"] -->|"step / run_frame / set_button"| GB["GameBoy"]
    GB -->|"posee"| CPU["Cpu (LR35902)"]
    GB -->|"posee"| BUS["Bus (0x0000..=0xFFFF)"]
    CPU -->|"&mut Bus en step()"| BUS
    BUS --> Cart["Cartridge (Mbc0..Mbc5)"]
    BUS --> PPU["Ppu (160x144)"]
    BUS --> APU["Apu (CH1..CH4)"]
    BUS --> Timer["Timer (DIV/TIMA)"]
    BUS --> Joypad["Joypad (FF00)"]
    BUS --> Serial["Serial (FF01..FF02)"]
    BUS --> Int["Interrupts (IE/IF)"]
```

<details>
<summary><strong>Fases de desarrollo completadas y estructura del workspace</strong></summary>

| Fase | Resumen | Estado |
| :---: | :--- | :---: |
| **0** | Workspace (`gb-core`, `gb-desktop`, `gb-web`), firmas públicas y modelo de propiedad | Completada |
| **1** | Bus completo, OAM DMA, cartucho (`Mbc0`, `Mbc1`) y CLI con `clap` | Completada |
| **2a–2b** | CPU LR35902 completa (base + `0xCB`), interrupciones, `--headless`, `--serial`, `--doctor` | Completada |
| **3** | Timer hardware (`DIV`/`TIMA`/`TMA`/`TAC`), Joypad (`0xFF00`) y puerto serie | Completada |
| **4** | PPU por scanline (`160×144`, `STAT` OR, BG, Window, Sprites) + `minifb` + 59,7275 FPS | Completada |
| **8** | API de inspección, `TraceBuffer`, `--trace` y depurador interactivo (`--debug`) | Completada |
| **9** | Frontend web WASM (`gb-web`), Web Audio, IndexedDB, paneles de debug y GitHub Pages | Completada |
| **10** | Documentación (`README.md`, `README.es.md`, `docs/ARCHITECTURE.md`), CI, benchmark headless y pulido | Completada |

*(Además, `gb-core` y `gb-desktop` integran soporte de `Mbc2`/`Mbc3` con RTC/`Mbc5`/`.sav` y `Apu` con `cpal`, detallados en [docs/ESTADO.md](docs/ESTADO.md)).*

</details>

---

## Tests y rendimiento

<details>
<summary><strong>Comandos de verificación local y CI</strong></summary>

Ejecutados automáticamente en [`.github/workflows/ci.yml`](.github/workflows/ci.yml):
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p gb-core -p gb-web --target wasm32-unknown-unknown --release
```

</details>

| Prueba | Alcance | Resultado |
| :--- | :--- | :--- |
| **Tests unitarios (`cargo test --workspace`)** | `gb-core` (77 + 1 ignorado), `gb-desktop` (3), `gb-web` (3) | **83/83 en verde** |
| **Blargg `cpu_instrs`** (`--headless --serial`) | Subtests `01`..`11` | **`Passed all tests`** |
| **Blargg `instr_timing`** (`--headless --serial`) | Temporización de instrucciones | **`Passed`** |
| **Blargg `02-interrupts`** (`--headless --serial`) | Despacho y prioridad de interrupciones | **`Passed`** |
| **`dmg-acid2`** (`--headless --palette gray --screenshot`) | Comparación píxel a píxel contra `reference-dmg.png` | **0 / 23.040 píxeles distintos** |
| **Rendimiento headless (`--release`)** | `cpu_instrs.gb` · `5.000` frames en `4,492 s` | **~1.113 FPS** (~18,6× DMG) |

---

## Limitaciones conocidas

- **Solo Game Boy DMG:** las ROMs exclusivas de Game Boy Color (`CgbOnly`, `0x0143 = 0xC0`) se rechazan con `GbError::CgbOnlyUnsupported`.
- **Temporización PPU/Bus:** la PPU renderiza por scanline con modo 3 de duración fija y el bloqueo de VRAM/OAM (`ppu_memory_lock`) permanece desactivado hasta completar la Fase 7 de precisión por ciclo.
- **Mooneye:** las suites de aceptación de Mooneye están pendientes de descarga y validación en `tests/roms/`.
- **`STOP`:** consume el byte extra y actúa como `NOP` mínimo.

---

## Licencia

Distribuido bajo la **Licencia MIT**. Consulta el archivo [LICENSE](LICENSE) para ver el texto completo y los avisos sobre ROMs homebrew de terceros.
