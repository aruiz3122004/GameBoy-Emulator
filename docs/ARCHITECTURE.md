# Arquitectura de `rustboy`

`rustboy` es un emulador de **Game Boy original (DMG)** escrito en Rust como workspace de tres crates:

- `gb-core`: núcleo puro de emulación (`#![forbid(unsafe_code)]`, sin `unwrap`/`expect`/`panic` fuera de tests, sin hilos ni `std::time`), determinista y compilable a `wasm32-unknown-unknown`.
- `gb-desktop`: frontend nativo de escritorio con CLI (`clap`), ventana interactiva (`minifb`), audio (`cpal`), capturas PNG y depurador interactivo por terminal (`--debug`).
- `gb-web`: puente WebAssembly (`wasm-bindgen`) e interfaz estática en `crates/gb-web/www/` con canvas 160×144, controles de teclado/táctiles, Web Audio (`AudioWorklet`), guardado en IndexedDB y paneles de depuración.

---

## Modelo de propiedad y flujo de datos

Para evitar `Rc<RefCell<>>` y lifetimes complejos, la jerarquía de propiedad es un árbol estricto:

```mermaid
flowchart LR
    Front["gb-desktop / gb-web"] -->|"step / run_frame / set_button"| GB["GameBoy"]
    GB -->|"posee"| CPU["Cpu (Sharp LR35902)"]
    GB -->|"posee"| BUS["Bus (0x0000..=0xFFFF)"]
    CPU -->|"&mut Bus en step()"| BUS
    BUS --> Cart["Cartridge (Mbc0..Mbc5)"]
    BUS --> PPU["Ppu (160x144)"]
    BUS --> APU["Apu (CH1..CH4)"]
    BUS --> Timer["Timer (DIV / TIMA)"]
    BUS --> Joypad["Joypad (0xFF00)"]
    BUS --> Serial["Serial (0xFF01..0xFF02)"]
    BUS --> Int["Interrupts (IE / IF)"]
```

- `GameBoy` posee `Cpu` y `Bus`.
- En cada instrucción (`GameBoy::step`), `Cpu::step(&mut self.bus)` toma prestado `&mut Bus`.
- El `Bus` posee todos los periféricos y avanza su estado al compás de los ciclos consumidos (`Bus::tick`).
- El reloj RTC de `Mbc3` usa el trait inyectable `Clock` (`SystemClock` en escritorio, `WebClock` en navegador, o reloj determinista en tests).

---

## Ciclo de ejecución por frame

Un frame DMG equivale exactamente a **70.224 T-cycles** (154 scanlines × 456 T-cycles por línea) a una frecuencia maestra de **4.194.304 Hz** (~59,7275 FPS):

```mermaid
sequenceDiagram
    participant F as Frontend (Desktop / Web)
    participant G as GameBoy
    participant C as Cpu
    participant B as Bus + Periféricos

    F->>G: set_button(...)
    loop Hasta >= 70.224 T-cycles
        G->>C: step(&mut bus)
        C->>B: read8 / write8 / tick(cycles)
        B->>B: Avanza Timer, PPU, APU, DMA, Serial e IRQs
        C-->>G: T-cycles consumidos
    end
    F->>G: framebuffer() -> &[u8; 160*144]
    F->>G: drain_audio_samples(&mut buf)
```

---

## Subsistemas de `gb-core`

### 1. CPU (`crates/gb-core/src/cpu/`)
- Decodificación de los 256 opcodes base por patrones `x/y/z` y tabla de ciclos (con coste diferenciado en saltos tomados/no tomados).
- Subconjunto `0xCB` (256 opcodes de rotación, desplazamiento y bits).
- ALU pura sobre `Registers` (enmascarando a `0` el nibble bajo de `F`).
- Despacho de interrupciones (20 T-cycles), retraso de 1 instrucción en `EI`, `RETI` inmediato y emulación del *HALT bug*.
- Desensamblador LR35902 completo (`cpu/disasm.rs`) usado por `--doctor`, `--trace`, `--debug` y `gb-web`.

### 2. Bus y memoria (`crates/gb-core/src/bus.rs`)
- Mapa completo `0x0000..=0xFFFF`: ROM fija/conmutable, VRAM (`0x8000..=0x9FFF`), RAM externa (`0xA000..=0xBFFF`), WRAM + Echo RAM, OAM (`0xFE00..=0xFE9F`), I/O (`0xFF00..=0xFF7F`), HRAM (`0xFF80..=0xFFFE`) e `IE` (`0xFFFF`).
- OAM DMA (`0xFF46`): transfiere 160 bytes bloqueando OAM durante 160 M-cycles.
- `Bus::peek8` para lectura sin efectos secundarios en el depurador y `Bus::track_writes` con array fijo (sin asignaciones en el heap) para watchpoints de escritura.

### 3. Cartucho (`crates/gb-core/src/cartridge/`)
- Despacho cerrado mediante `enum Mbc` (sin `Box<dyn Mbc>`): `Mbc0`, `Mbc1`, `Mbc2`, `Mbc3` (con RTC) y `Mbc5`.
- Exportación e importación de RAM con batería (`.sav`) y estado RTC.
- Validación de cabecera (`0x0100..=0x014F`); las ROMs `CgbOnly` (`0xC0`) se rechazan con `GbError::CgbOnlyUnsupported`.

### 4. PPU (`crates/gb-core/src/ppu.rs`)
- Renderizado por scanline al finalizar Modo 3 (ciclo 252): Background, Window (con contador interno de línea) y hasta 10 sprites por línea (`8×8` u `8×16`) con prioridad por menor `X` y menor índice OAM.
- Línea OR combinada de interrupción `STAT` con detección de flanco de subida.
- Salida en índices DMG `0..=3` (`160 × 144` bytes), convertida a color por cada frontend.

### 5. Timer, Joypad, Serial y APU
- **Timer (`timer.rs`)**: contador interno de 16 bits (`DIV = 0xAB` tras boot), flanco de bajada `(TAC.bit2 & bit)` para `TIMA` y retardo de 4 T-cycles en recarga de `TMA`.
- **Joypad (`joypad.rs`)**: matriz activa en bajo (`P14`/`P15`) e interrupción por flanco de bajada.
- **Serial (`serial.rs`)**: transferencia con reloj interno (4096 T-cycles) y buffer de salida para tests de Blargg.
- **APU (`apu/`)**: 4 canales (CH1 sweep, CH2 cuadrada, CH3 wave RAM y CH4 ruido LFSR), frame sequencer a 512 Hz, filtro paso alto y remuestreo entero a buffer de `StereoSample`.

### 6. Depuración (`debug.rs`)
- API de inspección sin efectos secundarios: `cpu_snapshot`, `io_snapshot`, `decode_tile`, `decode_all_tiles`, `bg_tile_map`, `window_tile_map`, `oam_entries`, `disassemble_range` y `TraceBuffer` circular preasignado.
