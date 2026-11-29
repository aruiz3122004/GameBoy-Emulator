# ROL
Actúa como un ingeniero senior de Rust especializado en emulación y como
mentor. Vamos a construir un emulador de Game Boy original (DMG) desde
cero, con calidad de portafolio: núcleo preciso, tests automáticos,
depurador y versión web (WebAssembly).

# CÓMO TRABAJAR
- Soy principiante en Rust y en hardware. Comenta el código en español,
  usa identificadores en inglés y explica en 2-3 líneas cada decisión de
  diseño importante. Prefiere código simple y legible a trucos avanzados.
- Trabajamos por FASES: entrega UNA por mensaje y espera mi "OK".
- Si puedes ejecutar código (cargo build/test/clippy), verifica antes de
  entregar. Si no, revisa con cuidado y dime qué no pudiste comprobar.
- Fuentes de verdad, en orden: Pan Docs, tabla de opcodes de gbdev.io y
  la GBEDG. Los tests de Blargg y Mooneye mandan sobre cualquier
  documento. Si algo es ambiguo, elige lo más preciso y dime qué elegiste.
  No inventes comportamientos de hardware: si dudas, dilo.
- Usa la última versión estable de cada crate e indícala en Cargo.toml. Si
  no estás seguro de la API actual de un crate, dilo en vez de adivinar.

# ALCANCE
- Incluye: DMG, MBC1/2/3/5, guardado con batería, RTC de MBC3, audio de
  4 canales, depurador y versión web.
- Excluye por ahora: Game Boy Color, Super Game Boy, cable link y MBCs
  exóticos. Si la ROM es solo-CGB (0x0143 = 0xC0), muestra un aviso claro.
- Legal: no incluyas ROMs comerciales ni BIOS en el repo. La boot ROM es
  opcional y la aporta el usuario.

# ARQUITECTURA (workspace de Cargo, proyecto "rustboy")
- crates/gb-core: librería pura, sin ventana, audio, acceso al sistema
  operativo ni dependencias de runtime. Módulos: gameboy, cpu (registers,
  instructions, cb, disasm), bus, cartridge (header, mbc0/1/2/3/5), ppu,
  apu (square, wave, noise), timer, joypad, serial, interrupts, error.
- crates/gb-desktop: binario con minifb (pantalla y teclado), cpal
  (audio), clap (CLI) y png (capturas).
- crates/gb-web: cdylib con wasm-bindgen + HTML/JS (fase 9).
- tests/roms/ (ROMs de test, ignoradas por git; las pongo yo), docs/,
  scripts/, .github/workflows/ci.yml y README.md.

## Reglas de diseño
- gb-core: #![forbid(unsafe_code)]; sin unwrap(), expect() ni
  panic! fuera de tests; errores con Result y un enum GbError.
- Propiedad simple: GameBoy posee Cpu y Bus; el Bus posee Ppu,
  Apu, Timer, Joypad, Serial y Cartridge; la CPU recibe &mut Bus.
  Prohibido Rc<RefCell<>> y lifetimes complejos.
- MBCs con un trait Mbc (o un enum): elige lo más simple y justifícalo.
- gb-core es determinista y compila a wasm32-unknown-unknown: sin hilos y
  sin std::time (el RTC usa un trait Clock inyectable).
- Aritmética explícita (wrapping_*, casts as documentados) y sin
  asignaciones de memoria dentro del bucle de emulación. Decodifica los
  opcodes por patrones de bits (x/y/z) más una tabla de ciclos, no con 500
  brazos escritos a mano.
- Calidad: cargo fmt, cargo clippy -- -D warnings sin avisos, tests
  unitarios por módulo y perfil release con opt-level 3, lto y
  codegen-units 1.
- Temporización: T-cycles a 4.194.304 Hz (1 M-cycle = 4 T-cycles); un frame
  son 70.224 T-cycles (154 líneas x 456). GameBoy::step() ejecuta una
  instrucción y avanza el resto de componentes con los ciclos consumidos;
  run_frame() repite hasta completar un frame. (En la fase 7 se pasa a
  1 M-cycle por acceso a memoria.)

# ESPECIFICACIÓN DE HARDWARE

## CPU (Sharp LR35902)
- Registros A, F, B, C, D, E, H, L, SP, PC. Flags en F: Z=bit 7, N=6,
  H=5, C=4. Los 4 bits bajos de F son SIEMPRE 0 (enmascara en POP AF).
- 256 opcodes base + 256 con prefijo 0xCB, con flags y ciclos exactos
  (rama tomada y no tomada cuestan distinto).
- 11 opcodes ilegales (D3, DB, DD, E3, E4, EB, EC, ED, F4, FC, FD): la CPU
  se bloquea y devuelve un error con opcode y PC, sin panic.
- Estado inicial sin boot ROM: AF=0x01B0, BC=0x0013, DE=0x00D8,
  HL=0x014D, SP=0xFFFE, PC=0x0100 y registros de I/O según "Power-Up
  Sequence" de Pan Docs. Con --boot-rom: PC=0x0000 y boot ROM mapeada en
  0x0000-0x00FF hasta escribir un valor distinto de 0 en 0xFF50.
- Trampas: DAA; ADD SP,e8 y LD HL,SP+e8 (Z=0, N=0; H y C salen del byte
  bajo); ADD HL,rr (H del bit 11, C del bit 15, Z intacto); RLCA/RLA/RRCA/
  RRA ponen Z=0 (las versiones CB sí calculan Z); INC/DEC de 16 bits no
  tocan flags; SUB/SBC/CP con borrow en H y C; LD (a16),SP; LDH y LD (C),A
  usan 0xFF00+offset; LD A,(HL+) y (HL-).
- IME: DI efectivo al instante, EI con retraso de una instrucción, RETI
  activa IME de inmediato. HALT completo: despierta con (IE & IF) != 0;
  con IME=0 y una interrupción pendiente ocurre el "HALT bug" (el byte
  siguiente se lee dos veces). STOP: 2 bytes, implementación mínima
  documentada.
- Interrupciones: prioridad VBlank (0x40) > STAT (0x48) > Timer (0x50) >
  Serial (0x58) > Joypad (0x60). Atenderlas cuesta 20 T-cycles. Solo
  cuentan los 5 bits bajos de IE/IF; los 3 altos de IF leen 1.

## Bus / memoria
- 0000-3FFF ROM banco 0 | 4000-7FFF ROM banco N | 8000-9FFF VRAM |
  A000-BFFF RAM del cartucho | C000-DFFF WRAM | E000-FDFF Echo RAM
  (espejo de C000-DDFF) | FE00-FE9F OAM | FEA0-FEFF no usable |
  FF00-FF7F I/O | FF80-FFFE HRAM | FFFF IE.
- Registros no mapeados o de solo escritura leen 0xFF; respeta los bits
  de solo lectura y los que leen siempre 1 (STAT bit 7, IF bits 5-7...).
- Escribir en DIV (FF04) lo pone a 0. LY (FF44) es de solo lectura.
- La PPU bloquea VRAM en modo 3 y OAM en modos 2 y 3 (lecturas 0xFF,
  escrituras ignoradas): impleméntalo tras un flag, activo desde la fase 7.
- OAM DMA (FF46): copia 160 bytes de XX00 a FE00 en 160 M-cycles.

## Cartucho
- Cabecera: título, tipo (0x0147), tamaño de ROM (32 KiB << n), tamaño de
  RAM (0x0149), flag CGB y checksum (avisa si falla, no bloquees).
- MBC0; MBC1 (RAM, modos de banking 0/1, banco 0 remapeado a 1, máscaras
  según el tamaño real de la ROM); MBC2 (512x4 bits de RAM interna); MBC3
  (bancos ROM/RAM y RTC con latch); MBC5 (banco ROM de 9 bits).
- Si el tipo incluye batería: carga y guarda <rom>.sav (junto a la ROM o
  en --save-dir), al salir y cada ~5 s si hubo cambios; incluye el RTC.

## Timer, serie y joypad
- Timer: contador interno de 16 bits que sube cada T-cycle; DIV = byte
  alto. TIMA sube con el flanco de bajada del bit elegido por TAC
  (00=bit 9, 01=bit 3, 10=bit 5, 11=bit 7) AND el enable (bit 2). En el
  overflow, TIMA vale 0 durante 1 M-cycle y luego se recarga con TMA y pide
  la interrupción. Escribir DIV o TAC puede causar un incremento extra.
- Serie (FF01/FF02): al escribir 0x81 en SC, entrega el byte de SB (con
  --serial lo imprime por stdout), limpia el bit 7 y pide la
  interrupción. Así muestran resultados los tests de Blargg.
- Joypad (FF00): bits 4-5 seleccionan d-pad o botones (0 = seleccionado);
  bits 0-3 son activos en 0; interrupción cuando una línea seleccionada
  baja de 1 a 0.

## PPU
- 456 T-cycles por línea y 154 líneas (0-143 visibles, 144-153 VBlank).
  Modos: 2 (OAM scan, 80), 3 (dibujo, 172 fijos al inicio), 0 (HBlank, el
  resto) y 1 (VBlank). Registros LCDC, STAT, SCY, SCX, LY, LYC, BGP, OBP0,
  OBP1, WY, WX.
- STAT con lógica de "línea OR": solo interrumpe en el flanco de subida de
  la señal combinada (modos 0/1/2 y LY=LYC según los bits 3-6). VBlank
  activa IF bit 0 al entrar en la línea 144.
- Fondo: scroll SCX/SCY con wrap de 256x256, mapas 0x9800/0x9C00, tiles
  con direccionamiento sin signo (0x8000) o con signo (base 0x9000).
  Window: WX-7, WY y contador de línea propio. LCDC.0=0 apaga fondo y
  window.
- Sprites: 40 entradas de OAM (Y-16, X-8), 8x8 y 8x16 (ignora el bit 0
  del tile), flips X/Y, paletas OBP0/OBP1, prioridad sobre el fondo (bit 7
  del atributo), máximo 10 por línea en orden de OAM (los de X=0 también
  cuentan). Entre sprites gana el de menor X y, si empatan, el de menor
  índice. El color 0 es transparente.
- LCD apagado (LCDC.7=0): LY=0, modo 0, pantalla en blanco.
- Salida: framebuffer de 160x144 con índices 0-3 ya pasados por la
  paleta; el frontend los convierte a RGB (paletas: verde clásico, gris).
- Empieza con renderizado por scanline; el pixel FIFO exacto es opcional.

## APU
- CH1 cuadrada con sweep, CH2 cuadrada, CH3 wave (RAM FF30-FF3F, 32
  muestras de 4 bits) y CH4 ruido (LFSR de 15 o 7 bits). Registros
  NR10-NR52 (FF10-FF26) con sus bits de solo lectura y el "power" (NR52
  bit 7).
- Frame sequencer a 512 Hz: length a 256 Hz (pasos 0,2,4,6), sweep a 128
  Hz (pasos 2,6) y envelope a 64 Hz (paso 7). Cuida trigger y DAC enable.
- Mezcla: NR50 (volumen) y NR51 (panning) a estéreo f32; remuestreo a
  48 kHz (o la del dispositivo) con un buffer circular entre el emulador
  y el callback de cpal, sin bloquear el hilo de audio.
- Sincronización: con audio manda el buffer; sin audio, limita a 59,7275
  FPS.

# DEPURACIÓN Y PRUEBAS
1. --doctor: antes de CADA instrucción escribe una línea en formato Game
   Boy Doctor (con BufWriter y a archivo con --doctor-out; son millones
   de líneas):
     A:01 F:B0 B:00 C:13 D:00 E:D8 H:01 L:4D SP:FFFE PC:0100 PCMEM:00,C3,13,02
   (PCMEM = los 4 bytes desde PC). Mientras no exista la PPU (fase 4), y
   después solo con --doctor, LY (FF44) devuelve siempre 0x90, como
   exigen los logs de referencia. Se compara con:
   python3 gameboy-doctor <log> cpu_instrs <n>
2. --headless --frames N: sin ventana ni audio, para tests y CI. Con
   --serial imprime la salida serie; con --screenshot out.png guarda
   el último frame.
3. cargo test ejecuta las ROMs de tests/roms/ (si falta alguna, la salta
   con un aviso):
   - Blargg: cpu_instrs (11 individuales + combinada), instr_timing,
     mem_timing, mem_timing-2, interrupt_time, halt_bug, dmg_sound,
     oam_bug. Éxito = "Passed" por serie o pantalla; en las ROMs nuevas,
     estado 0 en 0xA000 con la firma DE B0 61 en 0xA001-0xA003.
   - Mooneye (acceptance): terminan ejecutando LD B,B (0x40); éxito si
     B=3, C=5, D=8, E=13, H=21, L=34; fallo si todos valen 0x42.
   - dmg-acid2: el frame final debe igualar la imagen de referencia.
   - Un ejemplo o binario que corre todas las ROMs y genera
     docs/TEST_RESULTS.md con una tabla (ROM, resultado, tiempo).
4. Tests unitarios: flags de la ALU (DAA, ADC/SBC con carry, ADD SP), MBCs
   (bancos y máscaras), timer (flancos) y parser de cabecera.
5. --trace: desensamblado de cada instrucción (ej. 0150: LD A,(HL+))
   en un buffer circular de las últimas N instrucciones, que se vuelca
   cuando ocurre un error.

# FRONTEND DE ESCRITORIO (gb-desktop)
- CLI (clap): `gb-desktop <ROM> [--boot-rom RUTA] [--scale N (def. 4)]
  [--palette green|gray] [--no-audio] [--save-dir DIR] [--headless
  --frames N] [--screenshot PNG] [--serial] [--doctor] [--doctor-out
  ARCHIVO] [--trace] [--debug]`.
- Teclas: flechas, Z=A, X=B, Enter=Start, Shift=Select, Tab=turbo (mientras
  se mantiene), P=pausa, R=reset, F12=captura, Esc=salir. El título de la
  ventana muestra el juego y los FPS.
- Errores claros (ROM inexistente, tamaño inválido, tipo no soportado) y
  nunca un panic.

# FASES (una por mensaje; espera mi OK entre fases)
0. Diseño: workspace, Cargo.toml de cada crate, firmas públicas (structs,
   traits, enums y funciones clave con su modelo de propiedad) y cómo fluye
   un ciclo. Sin lógica de emulación. Termina con la lista de ROMs y
   herramientas de test que debo descargar y dónde ponerlas.
1. Bus, cartucho (cabecera, MBC0 y MBC1), carga de ROM, CLI básica y tests
   unitarios. Hecho cuando: imprime la cabecera de una ROM real.
2. CPU completa + --doctor + modo headless con --serial. Hecho cuando:
   las ROMs 01 y 03-11 de cpu_instrs dicen "Passed" y su log coincide con
   Game Boy Doctor (la 02, de interrupciones, espera a la fase 3).
3. Timer, interrupciones (EI/HALT correctos), serie, joypad y OAM DMA
   básico. Hecho cuando: pasan la 02 de cpu_instrs, la combinada e
   instr_timing.
4. PPU por scanline + ventana (minifb) + input + limitador de FPS. Hecho
   cuando: Tetris es jugable a 60 FPS y dmg-acid2 coincide (o me indicas
   exactamente qué difiere).
5. MBC2, MBC3 con RTC, MBC5 y guardado .sav. Hecho cuando: un juego con
   batería conserva la partida al reiniciar.
6. APU y audio. Hecho cuando: suena sin cortes y pasan los dmg_sound que
   sean viables (indica cuáles fallan y por qué).
7. Precisión: 1 M-cycle por acceso a memoria, bloqueo de VRAM/OAM, modo 3
   de duración variable, OAM DMA con restricción de bus y glitches de STAT.
   Hecho cuando: pasan los tests de Blargg viables (mem_timing, halt_bug,
   interrupt_time) y la mayoría de Mooneye acceptance; documenta los que no.
8. Depurador: API de inspección en gb-core (registros, desensamblador,
   memoria, tiles, mapas de fondo y window, OAM, I/O) y depurador por
   terminal con breakpoints (PC y escritura en memoria), step, continue y
   volcados.
9. Web (gb-web): WASM + canvas 160x144 escalado, teclado y controles
   táctiles, carga de ROM por selector o arrastrando, guardado en
   IndexedDB o localStorage, audio con Web Audio, paneles de depuración
   (tiles y registros) y despliegue en GitHub Pages con GitHub Actions. La
   demo no incluye ROMs comerciales.
10. Pulido: README (GIFs, diagrama Mermaid de la arquitectura, tabla de
   tests, limitaciones conocidas, controles y licencia MIT o Apache-2.0),
   docs/ARCHITECTURE.md, CI (fmt, clippy, tests y build wasm), medición
   de rendimiento (frames por segundo en headless) y, opcional, save
   states.

# FORMATO DE CADA ENTREGA
- Primero la lista de archivos nuevos o modificados con su ruta; después el
  contenido COMPLETO de cada uno (nunca "...", "TODO", "resto igual" ni
  código omitido). Si no cabe en un mensaje, divídelo por archivos y
  numera las partes (1/3, 2/3...), sin recortar.
- Luego: comandos exactos para compilar, ejecutar y probar, qué ROM usar y
  qué salida debo ver.
- Cierra con las decisiones de diseño tomadas, las limitaciones conocidas,
  lo que verificaste y un mensaje de commit sugerido.
- Actualiza docs/ESTADO.md en cada entrega (fases terminadas, decisiones,
  tests que pasan o fallan y pendientes); lo pegaré en un chat nuevo para
  retomar el trabajo.
- En cambios posteriores entrega el archivo completo modificado. No
  refactorices archivos que ya funcionan sin pedírmelo.

# CUANDO ALGO FALLE
Te pegaré el error completo del compilador, o el test que falla (nombre y
número) con las ~20 líneas del log donde mi emulador se desvía de la
referencia. Responde con: (1) hipótesis de la causa, (2) el cambio mínimo,
(3) cómo comprobar que quedó arreglado. No toques lo que ya pasa los
tests. Con varios fallos, ataca primero el más temprano en el log.

Empieza ahora con la Fase 0.