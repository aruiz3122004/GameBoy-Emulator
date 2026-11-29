# Estado de rustboy

## Fases terminadas
- Fase 0: Diseño (workspace, manifiestos, firmas públicas y flujo de ciclo).
- Fase 1: Bus (mapa completo y OAM DMA), cartucho (cabecera, `Mbc0` y `Mbc1`), carga de ROM y CLI con `clap`.
- Fase 2a: CPU parte 1: registros, flags, ALU (`cpu/alu.rs`), 256 opcodes base por decodificación x/y/z, tabla de ciclos con rama tomada/no tomada, opcodes ilegales y estado inicial sin boot ROM.
- Fase 2b: CPU parte 2: 256 opcodes `0xCB` (`cpu/cb.rs`), despacho de interrupciones (20 T-cycles), `GameBoy::step`/`run_frame`, puerto serie básico (`serial.rs`), `LY = 0x90` fijo temporal (`fixed_ly`) y flags CLI `--headless --frames N`, `--serial`, `--doctor` / `--doctor-out`.

## Siguiente paso
- Fase 3: Timer (`DIV`/`TIMA`/`TMA`/`TAC`), soporte de `02-interrupts` y `cpu_instrs` completo.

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

## Tests
- Pasan: 40 tests unitarios en `gb-core` (34 de fases previas + 4 de `cb` + 2 de interrupciones/HALT en `cpu`), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check` y `wasm32-unknown-unknown`.
- Validación manual reportada: ROMs individuales `01` y `03`..=`11` de `cpu_instrs` con "Passed" y coincidencia con `gameboy-doctor` (`02-interrupts` espera a Fase 3).
- Fallan: ninguno.

## Pendientes
- Fase 3: implementar `Timer` y validar `02-interrupts` y `cpu_instrs` completo.
- Implementar desensamblador (`cpu/disasm.rs`) y `--trace` / `--screenshot`.
- Implementar `Mbc2`, `Mbc3` (con RTC) y `Mbc5`, y guardado automático `.sav` en el bucle del frontend.
- Descargar suites de Mooneye y `dmg-acid2` en `tests/roms/` cuando correspondan sus fases.
