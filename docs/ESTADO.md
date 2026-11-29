# Estado de rustboy

## Fases terminadas
- Fase 0: Diseño (workspace, manifiestos, firmas públicas y flujo de ciclo).
- Fase 1: Bus (mapa completo y OAM DMA), cartucho (cabecera, `Mbc0` y `Mbc1`), carga de ROM y CLI con `clap`.

## Siguiente paso
- Fase 2a: CPU LR35902 parte 1 (registros, flags, fetch/decode, `LD`, ALU 8/16 bits, saltos, llamadas, pila y desensamblador).

## Decisiones de diseño
- Propiedad: `GameBoy` posee `Cpu` y `Bus`; `Bus` posee `Cartridge`, `Ppu`, `Apu`, `Timer`, `Joypad`, `Serial` e `Interrupts`.
- Mappers: `enum Mbc` cerrado sin `dyn` para despacho estático y compatibilidad sencilla con save states.
- Reloj RTC: `trait Clock` inyectable en `Cartridge::from_rom` (sin `std::time` en `gb-core`, compatible con `wasm32`).
- `Mbc1`: remapeo `0 -> 1` sobre los 5 bits bajos antes de enmascarar al número real de bancos de ROM (según Pan Docs/Mooneye; sin multicart `MBC1M`).
- `Bus`: bloqueo de VRAM (modo 3) y OAM (modos 2/3) detrás de `ppu_memory_lock = false` hasta Fase 7; OAM DMA copia 160 bytes en 160 M-cycles bloqueando OAM.
- Cabecera: checksum `0x014D` inválido emite aviso en `stderr` sin bloquear; `0xC0` (`CgbOnly`) devuelve `GbError::CgbOnlyUnsupported`.

## Tests
- Pasan: 15 tests unitarios en `gb-core` (`bus`, `header`, `mbc0`, `mbc1`, guardado `.sav`), `cargo clippy --workspace --all-targets -- -D warnings`, `wasm32-unknown-unknown` y lectura de ROMs reales en `gb-desktop`.
- Fallan: ninguno.

## Pendientes
- Implementar CPU (Fases 2a y 2b) y validar contra `gameboy-doctor` y `cpu_instrs` de Blargg.
- Implementar `Mbc2`, `Mbc3` (con RTC) y `Mbc5`, y guardado automático `.sav` en el bucle del frontend.
- Descargar suites de Mooneye y `dmg-acid2` en `tests/roms/` cuando correspondan sus fases.
