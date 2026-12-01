# Estado de rustboy

## Fases terminadas
- Fase 0: Diseño (workspace, manifiestos, firmas públicas y flujo de ciclo).
- Fase 1: Bus (mapa completo y OAM DMA), cartucho (cabecera, `Mbc0` y `Mbc1`), carga de ROM y CLI con `clap`.
- Fase 2a: CPU parte 1: registros, flags, ALU (`cpu/alu.rs`), 256 opcodes base por decodificación x/y/z, tabla de ciclos con rama tomada/no tomada, opcodes ilegales y estado inicial sin boot ROM.
- Fase 2b: CPU parte 2: 256 opcodes `0xCB` (`cpu/cb.rs`), despacho de interrupciones (20 T-cycles), `GameBoy::step`/`run_frame`, puerto serie básico (`serial.rs`), `LY = 0x90` fijo temporal (`fixed_ly`) y flags CLI `--headless --frames N`, `--serial`, `--doctor` / `--doctor-out`.
- Fase 3: Timer completo (`timer.rs`), Joypad (`joypad.rs`), interrupción de Timer y de Joypad integradas en el `Bus`; `02-interrupts`, `instr_timing` y `cpu_instrs` completo pasan.
- Fase 4: PPU por scanline completa (`ppu.rs`: modos 0-3, línea OR de `STAT`, fondo, window con contador interno y sprites 8x8/8x16 con prioridades), `LY` real activo por defecto, ventana interactiva con `minifb`, controles, capturas PNG (`--screenshot` / `F12`) y limitador de 59,7275 FPS en `gb-desktop`; `dmg-acid2` coincide píxel a píxel (0/23.040 diferencias).
- Fase 8: Depurador — desensamblador LR35902 completo (`cpu/disasm.rs`), lectura sin bloqueos (`Bus::peek8`) y registro de escrituras sin asignaciones (`Bus::track_writes`), API de inspección y `TraceBuffer` circular (`debug.rs`), soporte de `--trace` (volcado en error) y depurador interactivo por terminal (`--debug` en `gb-desktop/src/debugger.rs`) con breakpoints por PC, watchpoints de escritura, `step`, `continue`, `frame` y volcados de registros, desensamblado, memoria, tiles, BG/Window, OAM e I/O.
- Fase 9: Web (`gb-web`) — enlace `wasm-bindgen` (`WasmEmulator` con `WebClock` vía `js_sys::Date::now()`), interfaz estática en `crates/gb-web/www/` con canvas 160×144 escalado, paletas seleccionables, teclado y controles táctiles multitouch, carga de ROM por selector o arrastre (sin ROMs comerciales), guardado automático de batería en IndexedDB (más exportar/importar `.sav`), audio estéreo con Web Audio (`AudioWorklet`), paneles de debug (registros CPU/I/O, desensamblado y visor de los 384 tiles de VRAM) y workflow de despliegue a GitHub Pages (`.github/workflows/deploy-pages.yml`).
- Fase 10: Pulido — `README.md` completo (controles, guías desktop/WASM, juegos homebrew legales, diagrama Mermaid, tabla de tests, rendimiento headless y limitaciones), `docs/ARCHITECTURE.md`, workflow de CI (`.github/workflows/ci.yml`) y medición de rendimiento en headless (`~1.113 FPS` en `--release`).

## Siguiente paso
- Siguiente fase según `SPEC.md`.

## Decisiones de diseño
- Propiedad: `GameBoy` posee `Cpu` y `Bus`; `Bus` posee `Cartridge`, `Ppu`, `Apu`, `Timer`, `Joypad`, `Serial` e `Interrupts`.
- Mappers: `enum Mbc` cerrado sin `dyn` para despacho estático y compatibilidad sencilla con save states.
- Reloj RTC: `trait Clock` inyectable en `Cartridge::from_rom` (sin `std::time` en `gb-core`, compatible con `wasm32`).
- `Mbc1`: remapeo `0 -> 1` sobre los 5 bits bajos antes de enmascarar al número real de bancos de ROM (según Pan Docs/Mooneye; sin multicart `MBC1M`).
- `Bus`: bloqueo de VRAM (modo 3) y OAM (modos 2/3) detrás de `ppu_memory_lock = false` hasta Fase 7; OAM DMA copia 160 bytes en 160 M-cycles bloqueando OAM.
- Cabecera: checksum `0x014D` inválido emite aviso en `stderr` sin bloquear; `0xC0` (`CgbOnly`) devuelve `GbError::CgbOnlyUnsupported`.
- CPU: temporización por instrucción (`step` devuelve T-cycles); `BASE_CYCLES` guarda el coste no tomado y se suman extras fijos (JR/JP +4, CALL/RET +12).
- ALU como funciones puras sobre `Registers`; `set_f`/`set_af`/`set_flag` fuerzan a 0 el nibble bajo de F.
- Opcode ilegal: devuelve `GbError::IllegalOpcode` y deja PC en el opcode (CPU bloqueada, repite el error).
- EI con retraso de una instrucción (DI lo cancela); RETI activa IME al instante; HALT con IME=0 e interrupción pendiente activa el HALT bug.
- STOP mínimo: consume el byte extra y actúa como NOP (no reinicia DIV ni apaga LCD; comportamiento real no verificado).
- `Bus::fixed_ly`: desactivado por defecto desde la Fase 4 (la PPU gobierna `LY`); `--doctor` lo fuerza a `true` para mantener `0x90` en `gameboy-doctor`.
- `Ppu`: renderizado por scanline al finalizar Modo 3 (ciclo 252); `STAT` usa señal OR combinada con detección de flanco de subida; el contador interno del window solo avanza en líneas donde el window llega a dibujarse; el pipeline de sprites selecciona hasta 10 entradas en orden OAM (incluidas `X=0`), resuelve prioridad por menor `X` y menor índice OAM sobre píxeles opacos, y compara después contra el índice crudo de fondo/window.
- `gb-desktop`: limitador híbrido (`sleep` + `spin_loop`) a `70.224 / 4.194.304` s (59,7275 FPS), desactivable manteniendo `Tab` (turbo).
- `--doctor`: usa `Cpu::will_execute_instruction` para emitir línea con `BufWriter` solo antes de instrucciones reales (no durante espera en `HALT` ni despacho de interrupciones).
- `Serial`: transferencia mínima con reloj interno (4096 T-cycles) acumulando bytes en `output_buffer` para `--serial`.
- `Timer`: el contador interno sube 1 por T-cycle y TIMA sube en el flanco de bajada de `(TAC.bit2 AND bit seleccionado)`; escribir DIV o TAC puede provocar un incremento extra y escribir TIMA durante la recarga la cancela. El arranque post-boot deja `DIV = 0xAB` (`internal_counter = 0xAB00`).
- `Timer`: el desbordamiento deja TIMA a 0 durante 4 T-cycles (1 M-cycle) y después recarga TMA y pide `Interrupt::Timer` (no antes).
- `Joypad`: `pressed_mask` usa 0-3 = derecha/izquierda/arriba/abajo y 4-7 = A/B/Select/Start; `P14`/`P15` a 0 seleccionan cada línea. La interrupción se pide en el flanco de bajada de una línea seleccionada, incluso si la bajada la provoca escribir la selección con el botón ya pulsado.
- `Bus::tick` consume el flag del joypad y pide `Interrupt::Joypad`; así el `Joypad` no necesita conocer `Interrupts`.
- `Bus::peek8` lee VRAM/OAM sin bloqueos ni efectos secundarios para el depurador y desensamblador; `Bus::track_writes` registra hasta 4 pares `(addr, val)` por instrucción en un array fijo sin asignaciones en el heap para watchpoints de escritura.
- `TraceBuffer` (`gb-core/src/debug.rs`) pre-asigna un buffer circular de entradas compactas `(pc, [u8; 3], Registers)` para no asignar en el bucle de emulación y solo desensambla/formatea al volcar (`--trace` o comando `trace`).

## Tests
- Pasan: 77 tests unitarios en `gb-core` (1 ignorado), 3 tests en `gb-desktop` (`dmg-acid2` + 2 de `debugger`), 3 tests en `gb-web`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`, `cargo check -p gb-core --target wasm32-unknown-unknown` y `cargo build -p gb-web --target wasm32-unknown-unknown --release`.
- Verificado con `--headless --screenshot`: `dmg-acid2` coincide al 100 % con `reference-dmg.png` (23.040/23.040 píxeles idénticos).
- Verificado con `--headless --serial`: `02-interrupts` → "Passed"; `instr_timing` → "Passed"; `cpu_instrs` combinada → "Passed all tests" (01..=11 ok).
- Validación previa reportada: ROMs individuales `01` y `03`..=`11` con "Passed" y coincidencia con `gameboy-doctor`.
- Fallan: ninguno.

## Pendientes
- Fase 7 (precisión por M-cycle, bloqueo VRAM/OAM, modo 3 variable) y descargar suites de Mooneye en `tests/roms/` cuando correspondan.
- Opcional: save states y grabación de GIFs de demostración en `docs/media/demo.gif`.
