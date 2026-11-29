# Estado de rustboy
## Fases terminadas
- Fase 0: Diseño (workspace, manifiestos, firmas públicas y flujo de ciclo)
## Fase actual
- Fase 1: Bus, cartucho (cabecera, MBC0 y MBC1), carga de ROM y CLI básica (pendiente de OK)
## Decisiones de diseño
- Propiedad: `GameBoy` posee `Cpu` y `Bus`; `Bus` posee `Cartridge`, `Ppu`, `Apu`, `Timer`, `Joypad`, `Serial` e `Interrupts`. `Cpu::step(&mut self, bus: &mut Bus)` evita `Rc<RefCell<>>` y lifetimes.
- Mbc: `enum Mbc` (`Mbc0`, `Mbc1`, `Mbc2`, `Mbc3`, `Mbc5`) en vez de `Box<dyn Mbc>` porque el conjunto es cerrado (5 tipos), despacho estático sin vtable a 4.19 MHz y fácil de clonar/serializar.
- Reloj RTC: `trait Clock` inyectable en `Cartridge::from_rom` (sin `std::time` en `gb-core`, compatible con `wasm32-unknown-unknown`).
- Decodificación de opcodes: patrones de bits `x/y/z` + tabla de ciclos (se implementará en Fase 2a/2b).
## Tests
- Pasan: compilación limpia del workspace (`gb-core`, `gb-desktop`, `gb-web`), `cargo clippy -- -D warnings` y `wasm32-unknown-unknown`.
- Fallan: (ninguno; lógica de emulación pendiente para Fase 1+)
## Pendientes / deuda técnica
- Descargar ROMs de test (Blargg, Mooneye, dmg-acid2) en `tests/roms/` y `gameboy-doctor`.
- Implementar Fase 1: mapa de memoria en `Bus`, parser de cabecera, `Mbc0`/`Mbc1` y CLI con `clap`.
## Comandos útiles
- cargo build --workspace
- cargo test -p gb-core
- cargo run -p gb-desktop -- <rom> [--headless --frames N --serial]
