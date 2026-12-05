<p align="right">
  <a href="README.es.md">
    <img src="https://img.shields.io/badge/Idioma-Español-blue?style=for-the-badge" alt="Leer en Español">
  </a>
</p>

# rustboy

An **original Game Boy (DMG)** emulator written in Rust as a modular workspace (`gb-core`, `gb-desktop`, and `gb-web`). Deterministic, `unsafe`-free in the core (`#![forbid(unsafe_code)]`), and compilable to WebAssembly (`wasm32-unknown-unknown`).

> **Status:** **Phase 10 Complete** · DMG Core · Interactive Debugger (`--debug`) · Desktop (`minifb` + `cpal` + `.sav`) · Web (`wasm-bindgen` + Web Audio + IndexedDB) · GitHub Actions CI/CD.
>
> **Play in the browser (GitHub Pages):** https://aruiz3122004.github.io/rustboy/

---

## Quick Index

| Section | Contents | Go |
| :--- | :--- | :--- |
| **Showcase** | Emulator screenshots | [View](#visual-showcase) |
| **Run Locally** | Build and run `gb-desktop` + CLI | [View](#running-locally-gb-desktop) |
| **Run in Browser** | Build `gb-web` (WASM) & GitHub Pages | [View](#running-in-the-browser-gb-web--wasm) |
| **ROMs & Web Catalog** | Where to get `.gb` games, compatibility, legality & `catalog.json` | [View](#homebrew-roms-compatibility-and-web-catalog) |
| **Controls** | Keyboard & touch mappings | [View](#controls) |
| **Architecture & Phases** | Mermaid diagram, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) & roadmap | [View](#architecture-and-development-phases) |
| **Tests & Performance** | Test suite, Blargg, `dmg-acid2` & headless FPS | [View](#tests-and-performance) |
| **Limitations & License** | Current DMG scope & `MIT` License | [View](#known-limitations) |

---

## Visual Showcase

| | |
| :---: | :---: |
| ![rustboy screenshot 1](imgs/emugb_1.png) | ![rustboy screenshot 2](imgs/emugb_2.png) |
| ![rustboy screenshot 3](imgs/emugb_3.png) | ![rustboy screenshot 4](imgs/emugb_4.png) |

---

## Running Locally (`gb-desktop`)

### Requirements
- Stable **Rust** toolchain (`rustup` / `cargo`).

### Run a ROM in a Window (`59.7275 FPS`)
```powershell
cargo run --release -p gb-desktop -- crates/gb-web/www/roms/tobu.gb
```

To load any other `.gb` ROM from your machine:
```powershell
cargo run --release -p gb-desktop -- "C:\path\to\your_game.gb"
```

<details>
<summary><strong>Command-Line Options (CLI)</strong></summary>

```text
gb-desktop <ROM> [OPTIONS]
```

| Flag | Description |
| :--- | :--- |
| `--boot-rom <PATH>` | Load an optional 256-byte DMG Boot ROM. |
| `--scale <N>` | Integer window scale factor (`1..=16`, default `4`). |
| `--palette <green\|gray>` | DMG palette: classic green (`green`, default) or grayscale (`gray`). |
| `--no-audio` | Disable audio output (`cpal`). |
| `--save-dir <DIR>` | Custom directory to read/write `.sav` battery files. |
| `--headless --frames N` | Run `N` frames without opening a window. |
| `--screenshot <PNG>` | Save a `160×144` PNG screenshot upon completion. |
| `--serial` | Print bytes sent to the serial port to `stdout` (Blargg tests). |
| `--doctor` / `--doctor-out <FILE>` | Output execution trace compatible with `gameboy-doctor`. |
| `--trace` | Dump recent executed instructions on error. |
| `--debug` | Launch the interactive terminal debugger (breakpoints, watchpoints, `step`, dumps). |

</details>

---

## Running in the Browser (`gb-web` / WASM)

The web interface (`crates/gb-web/www/`) features a preloaded homebrew sidebar, resizable & fullscreen `160×144` canvas, palette switcher, keyboard + multitouch controls, file picker / drag-and-drop ROM loading, automatic **IndexedDB** persistence (plus `.sav` export/import), stereo **AudioWorklet** sound, and a debug panel (CPU/IO registers, disassembly, and 384-tile VRAM viewer).

<details>
<summary><strong>Build and Serve the Web Version Locally</strong></summary>

1. Add the `wasm32` target and install `wasm-pack` (first time only):
   ```powershell
   rustup target add wasm32-unknown-unknown
   cargo install wasm-pack
   ```
2. Build the WASM package (`--dev` for fast iteration or `--release` for production):
   ```powershell
   wasm-pack build crates/gb-web --target web --release --out-dir www/pkg
   ```
3. Serve `crates/gb-web/www` over HTTP (required for ES modules and `AudioWorklet`):
   ```powershell
   python -m http.server -d crates/gb-web/www 8080
   ```
4. Open `http://localhost:8080` in your browser.

</details>

<details>
<summary><strong>Automatic Deployment to GitHub Pages</strong></summary>

The workflow [`.github/workflows/deploy-pages.yml`](.github/workflows/deploy-pages.yml) compiles `gb-web` with `wasm-pack` and publishes `crates/gb-web/www` to GitHub Pages on pushes to `main` or manual `workflow_dispatch`. Requires a public repository (on GitHub Free) or GitHub Pro/Education.

</details>

---

## Homebrew ROMs, Compatibility, and Web Catalog

`rustboy` **does not include commercial ROMs** or Nintendo's original Boot ROM.

### 1. Where to Find Legal `.gb` Games
- **Homebrew Hub** ([hh.gbdev.io](https://hh.gbdev.io/)): open Game Boy homebrew directory; filter by platform **GB** and check each entry's license.
- **GitHub Releases**: many open-source projects publish ready-to-play `.gb` binaries alongside their `LICENSE` file:
  - **Tobu Tobu Girl** (`MBC1`, MIT code / CC BY 4.0 assets, *bundled in the web catalog*): [github.com/SimonLarsen/tobutobugirl](https://github.com/SimonLarsen/tobutobugirl)
  - **Porklike GB** (turn-based roguelike, MIT code): [github.com/binji/porklike.gb](https://github.com/binji/porklike.gb)

### 2. Supported vs. Unsupported ROMs

| Criterion | ✅ Supported | ❌ Not Supported |
| :--- | :--- | :--- |
| **Hardware** | **Original Game Boy (DMG)** and dual **DMG + GBC** games (`0x0143 = 0x80`, in DMG mode) | **Game Boy Color-exclusive** games (`CgbOnly`, `0x0143 = 0xC0`) |
| **Mappers (MBC)** | `MBC0` (ROM ONLY), `MBC1`, `MBC2`, `MBC3` (+RTC), and `MBC5` | Unimplemented special mappers (`HuC1`, `MMM01`, `Pocket Camera`, etc.) |
| **Integrity** | `.gb` files whose size matches the header (`0x0148`) | Truncated or corrupted files with invalid size |
| **Legality (for GitHub)** | Open-license homebrew (**MIT, Apache-2.0, BSD, GPL, CC0, CC BY**) with attribution | Copyrighted commercial ROMs or *"All rights reserved"* homebrew |

> For legal safety, [`.gitignore`](.gitignore) ignores all `*.gb`, `*.gbc`, `*.sav`, `*.rtc`, and `tests/roms/*`, making an exception only for authorized homebrew ROMs in `crates/gb-web/www/roms/*.gb`.

<details>
<summary><strong>3. How to Add a New Game to the Web Catalog</strong></summary>

1. Copy the `.gb` file (with a redistributable open license) into `crates/gb-web/www/roms/` (e.g. `porklike.gb`).
2. Add an entry to [`crates/gb-web/www/roms/catalog.json`](crates/gb-web/www/roms/catalog.json):
   ```json
   {
     "id": "porklike",
     "title": "Porklike GB",
     "author": "Ben Smith",
     "license": "MIT",
     "file": "./roms/porklike.gb",
     "description": "Minimalist turn-based roguelike."
   }
   ```
3. Reload the web app (`http://localhost:8080` or GitHub Pages after pushing) and it will appear in the **Preloaded Games** sidebar.

</details>

---

## Controls

| Game Boy Action | Desktop (`gb-desktop`) | Web (`gb-web`) |
| :--- | :--- | :--- |
| **D-Pad** | Arrow keys | Arrow keys / `W A S D` / Touch D-Pad |
| **A Button** | `Z` | `Z` / `J` / Touch `A` |
| **B Button** | `X` | `X` / `K` / Touch `B` |
| **Start** | `Enter` | `Enter` / Touch `START` |
| **Select** | `Shift` | `Shift` / `Backspace` / Touch `SELECT` |
| **Pause / Resume** | `P` | `Space` / Pause button |
| **Turbo** | `Tab` (hold) | `Tab` (hold) |
| **Reset** | `R` | Reset button |
| **PNG Screenshot / Quit** | `F12` / `Esc` | — |

---

## Architecture and Development Phases

Full technical documentation in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

```mermaid
flowchart LR
    Front["gb-desktop (minifb + cpal) / gb-web (WASM)"] -->|"step / run_frame / set_button"| GB["GameBoy"]
    GB -->|"owns"| CPU["Cpu (LR35902)"]
    GB -->|"owns"| BUS["Bus (0x0000..=0xFFFF)"]
    CPU -->|"&mut Bus in step()"| BUS
    BUS --> Cart["Cartridge (Mbc0..Mbc5)"]
    BUS --> PPU["Ppu (160x144)"]
    BUS --> APU["Apu (CH1..CH4)"]
    BUS --> Timer["Timer (DIV/TIMA)"]
    BUS --> Joypad["Joypad (FF00)"]
    BUS --> Serial["Serial (FF01..FF02)"]
    BUS --> Int["Interrupts (IE/IF)"]
```

<details>
<summary><strong>Completed Development Phases and Workspace Layout</strong></summary>

| Phase | Summary | Status |
| :---: | :--- | :---: |
| **0** | Workspace (`gb-core`, `gb-desktop`, `gb-web`), public APIs, and ownership model | Completed |
| **1** | Full memory bus, OAM DMA, cartridge (`Mbc0`, `Mbc1`), and `clap` CLI | Completed |
| **2a–2b** | Full LR35902 CPU (base + `0xCB`), interrupts, `--headless`, `--serial`, `--doctor` | Completed |
| **3** | Hardware timer (`DIV`/`TIMA`/`TMA`/`TAC`), Joypad (`0xFF00`), and serial port | Completed |
| **4** | Scanline PPU (`160×144`, `STAT` OR, BG, Window, Sprites) + `minifb` + 59.7275 FPS | Completed |
| **8** | Inspection API, `TraceBuffer`, `--trace`, and interactive debugger (`--debug`) | Completed |
| **9** | WASM web frontend (`gb-web`), Web Audio, IndexedDB, debug panels, and GitHub Pages | Completed |
| **10** | Documentation (`README.md`, `README.es.md`, `docs/ARCHITECTURE.md`), CI, headless benchmark, and polish | Completed |

*(Additionally, `gb-core` and `gb-desktop` already include `Mbc2`/`Mbc3` with RTC/`Mbc5`/`.sav` support and `Apu` with `cpal`, detailed in [docs/ESTADO.md](docs/ESTADO.md)).*

</details>

---

## Tests and Performance

<details>
<summary><strong>Local and CI Verification Commands</strong></summary>

Automatically run on [`.github/workflows/ci.yml`](.github/workflows/ci.yml):
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p gb-core -p gb-web --target wasm32-unknown-unknown --release
```

</details>

| Test | Scope | Result |
| :--- | :--- | :--- |
| **Unit tests (`cargo test --workspace`)** | `gb-core` (77 + 1 ignored), `gb-desktop` (3), `gb-web` (3) | **83/83 passing** |
| **Blargg `cpu_instrs`** (`--headless --serial`) | Subtests `01`..`11` | **`Passed all tests`** |
| **Blargg `instr_timing`** (`--headless --serial`) | Instruction timing | **`Passed`** |
| **Blargg `02-interrupts`** (`--headless --serial`) | Interrupt dispatch and priority | **`Passed`** |
| **`dmg-acid2`** (`--headless --palette gray --screenshot`) | Pixel-by-pixel comparison vs `reference-dmg.png` | **0 / 23,040 pixel differences** |
| **Headless performance (`--release`)** | `cpu_instrs.gb` · `5,000` frames in `4.492 s` | **~1,113 FPS** (~18.6× DMG) |

---

## Known Limitations

- **DMG only:** Game Boy Color-exclusive ROMs (`CgbOnly`, `0x0143 = 0xC0`) are rejected with `GbError::CgbOnlyUnsupported`.
- **PPU/Bus timing:** scanline-based PPU with fixed Mode 3 duration and VRAM/OAM locking (`ppu_memory_lock`) disabled until Phase 7 cycle-accuracy work.
- **Mooneye:** Mooneye acceptance suites are pending download and validation in `tests/roms/`.
- **`STOP`:** consumes the extra byte and acts as a minimal `NOP`.

---

## License

Distributed under the **MIT License**. See [LICENSE](LICENSE) for the full text and third-party homebrew ROM notices.
