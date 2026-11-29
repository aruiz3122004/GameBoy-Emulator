# Estado de rustboy

## Fases terminadas
- Fase 0: Diseño (workspace, manifiestos, firmas públicas y flujo de ciclo).
- Fase 1: Bus (mapa completo y OAM DMA), cartucho (cabecera, `Mbc0` y `Mbc1`), carga de ROM y CLI con `clap`.
- Fase 2a: CPU parte 1: registros, flags, ALU (`cpu/alu.rs`), 256 opcodes base por decodificación x/y/z, tabla de ciclos con rama tomada/no tomada, opcodes ilegales y estado inicial sin boot ROM.
- Fase 2b: CPU parte 2: 256 opcodes `0xCB` (`cpu/cb.rs`), despacho de interrupciones (20 T-cycles), `GameBoy::step`/`run_frame`, puerto serie básico (`serial.rs`), `LY = 0x90` fijo temporal (`fixed_ly`) y flags CLI `--headless --frames N`, `--serial`, `--doctor` / `--doctor-out`.
- Fase 3: Timer completo (`timer.rs`), Joypad (`joypad.rs`), interrupción de Timer y de Joypad integradas en el `Bus`; `02-interrupts`, `instr_timing` y `cpu_instrs` completo pasan.

## Siguiente paso
- Fase 4: PPU por scanline (LCDC/STAT/SCY/SCX/LY/LYC/BGP/OBP, fondo, window y sprites) y `dmg-acid2`; después ventana con `minifb`.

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
- `Bus::fixed_ly`: `GameBoy::new` lo activa a `true` hasta que exista la PPU (y `--doctor` lo fuerza) para que `LY` (`0xFF44`) devuelva `0x90`.
- `--doctor`: usa `Cpu::will_execute_instruction` para emitir línea con `BufWriter` solo antes de instrucciones reales (no durante espera en `HALT` ni despacho de interrupciones).
- `Serial`: transferencia mínima con reloj interno (4096 T-cycles) acumulando bytes en `output_buffer` para `--serial`.
- `Timer`: el contador interno sube 1 por T-cycle y TIMA sube en el flanco de bajada de `(TAC.bit2 AND bit seleccionado)`; escribir DIV o TAC puede provocar un incremento extra y escribir TIMA durante la recarga la cancela. El arranque post-boot deja `DIV = 0xAB` (`internal_counter = 0xAB00`).
- `Timer`: el desbordamiento deja TIMA a 0 durante 4 T-cycles (1 M-cycle) y después recarga TMA y pide `Interrupt::Timer` (no antes).
- `Joypad`: `pressed_mask` usa 0-3 = derecha/izquierda/arriba/abajo y 4-7 = A/B/Select/Start; `P14`/`P15` a 0 seleccionan cada línea. La interrupción se pide en el flanco de bajada de una línea seleccionada, incluso si la bajada la provoca escribir la selección con el botón ya pulsado.
- `Bus::tick` consume el flag del joypad y pide `Interrupt::Joypad`; así el `Joypad` no necesita conocer `Interrupts`.

## Tests
- Pasan: 53 tests unitarios en `gb-core` (40 previos + 6 de `timer` + 5 de `joypad` + 2 de integración Timer/Joypad en `bus`), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` y build `wasm32-unknown-unknown`.
- Verificado con `--headless --serial`: `02-interrupts` → "Passed"; `instr_timing` → "Passed"; `cpu_instrs` combinada → "Passed all tests" (01..=11 ok).
- Validación previa reportada: ROMs individuales `01` y `03`..=`11` con "Passed" y coincidencia con `gameboy-doctor`.
- Fallan: ninguno.

## Pendientes
- Fase 4: PPU por scanline, registros LCD, fondo, window, sprites y `dmg-acid2`; luego ventana `minifb`, input y limitador de FPS.
- Implementar desensamblador (`cpu/disasm.rs`) y `--trace` / `--screenshot`.
- Implementar `Mbc2`, `Mbc3` (con RTC) y `Mbc5`, y guardado automático `.sav` en el bucle del frontend.
- Descargar suites de Mooneye y `dmg-acid2` en `tests/roms/` cuando correspondan sus fases.
