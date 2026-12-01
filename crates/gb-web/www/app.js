// Controlador principal del frontend web de rustboy.
// Gestiona el bucle a 59,7275 FPS, catálogo de ROMs precargadas, canvas 160x144
// redimensionable/pantalla completa, teclado y táctil, Web Audio, IndexedDB y debug.

import init, { WasmEmulator } from "./pkg/gb_web.js";
import { loadSaveFromDb, writeSaveToDb } from "./storage.js";

const GB_FPS = 4_194_304 / 70_224; // ~59.7275 Hz exactos de DMG
const FRAME_MS = 1000 / GB_FPS;
const AUTO_SAVE_INTERVAL_MS = 1000;

const PALETTE_NAMES = ["DMG", "Pocket", "Ámbar"];

// Mapeo de teclas físicas (`event.code`) al índice de botón de WasmEmulator (0..=7).
const KEY_MAP = new Map([
  ["ArrowRight", 0],
  ["KeyD", 0],
  ["ArrowLeft", 1],
  ["KeyA", 1],
  ["ArrowUp", 2],
  ["KeyW", 2],
  ["ArrowDown", 3],
  ["KeyS", 3],
  ["KeyZ", 4],
  ["KeyJ", 4],
  ["KeyX", 5],
  ["KeyK", 5],
  ["ShiftLeft", 6],
  ["ShiftRight", 6],
  ["Backspace", 6],
  ["Enter", 7],
]);

// Referencias al DOM.
const screenCanvas = document.getElementById("screen");
const screenCtx = screenCanvas.getContext("2d", { alpha: false });
const screenWrap = document.getElementById("screen-wrap");
const tilesCanvas = document.getElementById("tiles-canvas");
const tilesCtx = tilesCanvas.getContext("2d", { alpha: false });

const romInput = document.getElementById("rom-input");
const savInput = document.getElementById("sav-input");
const labelImportSav = document.getElementById("label-import-sav");
const btnPause = document.getElementById("btn-pause");
const iconPause = document.getElementById("icon-pause");
const iconPlay = document.getElementById("icon-play");
const btnReset = document.getElementById("btn-reset");
const btnAudio = document.getElementById("btn-audio");
const iconAudioOn = document.getElementById("icon-audio-on");
const iconAudioOff = document.getElementById("icon-audio-off");
const btnPalette = document.getElementById("btn-palette");
const btnExportSav = document.getElementById("btn-export-sav");
const btnDebug = document.getElementById("btn-debug");
const btnStep = document.getElementById("btn-step");
const btnFrame = document.getElementById("btn-frame");
const btnSize = document.getElementById("btn-size");
const iconExpand = document.getElementById("icon-expand");
const iconShrink = document.getElementById("icon-shrink");
const btnFullscreen = document.getElementById("btn-fullscreen");

const romCatalogEl = document.getElementById("rom-catalog");
const libraryInfoWrap = document.getElementById("library-info-wrap");
const btnLibraryInfo = document.getElementById("btn-library-info");
const dropZone = document.getElementById("drop-zone");
const dropOverlay = document.getElementById("drop-overlay");
const powerLed = document.getElementById("power-led");
const romStatus = document.getElementById("rom-status");
const fpsStatus = document.getElementById("fps-status");
const saveStatus = document.getElementById("save-status");
const debugPanel = document.getElementById("debug-panel");
const debugRegisters = document.getElementById("debug-registers");
const debugDisasm = document.getElementById("debug-disasm");

let emu = null;
let paused = false;
let turbo = false;
let audioMuted = false;
let debugVisible = false;
let screenExpanded = false;
let currentPalette = 0;
let activeCatalogId = null;

let audioCtx = null;
let audioNode = null;

let lastTimestamp = 0;
let frameAccumulatorMs = 0;
let fpsFrames = 0;
let fpsLastReport = 0;
let lastSaveCheckMs = 0;

/** Actualiza el texto de estado de guardado solo si el elemento existe en el DOM. */
function setSaveStatus(text) {
  if (saveStatus) {
    saveStatus.textContent = text;
  }
}

/** Inicializa Web Audio (AudioContext + AudioWorklet) tras una interacción del usuario. */
async function ensureAudioStarted() {
  if (audioMuted || !emu) return;
  try {
    if (!audioCtx) {
      const AudioContextCtor = window.AudioContext || window.webkitAudioContext;
      if (!AudioContextCtor) return;
      audioCtx = new AudioContextCtor();
      emu.set_sample_rate(Math.round(audioCtx.sampleRate));

      if (audioCtx.audioWorklet) {
        await audioCtx.audioWorklet.addModule("./audio-worklet.js");
        audioNode = new AudioWorkletNode(audioCtx, "rustboy-audio-processor", {
          outputChannelCount: [2],
        });
        audioNode.connect(audioCtx.destination);
      }
    }
    if (audioCtx.state === "suspended") {
      await audioCtx.resume();
    }
  } catch (err) {
    console.warn("No se pudo iniciar Web Audio:", err);
  }
}

/** Envía las muestras de audio pendientes al AudioWorklet si el sonido está activo. */
function flushAudio() {
  if (!emu) return;
  const samples = emu.take_audio_samples();
  if (audioMuted || !audioNode || samples.length === 0) return;
  audioNode.port.postMessage(samples);
}

/** Dibuja el framebuffer RGBA de 160x144 en el canvas principal. */
function renderScreen() {
  if (!emu) return;
  const rgba = emu.framebuffer_rgba();
  const imageData = new ImageData(new Uint8ClampedArray(rgba), 160, 144);
  screenCtx.putImageData(imageData, 0, 0);
}

/** Actualiza registros, desensamblado y visor de tiles si el panel de debug está abierto. */
function renderDebugPanels() {
  if (!emu || !debugVisible) return;
  debugRegisters.textContent = emu.debug_registers_text();
  debugDisasm.textContent = emu.debug_disasm_text(10);

  const tilesRgba = emu.vram_tiles_rgba();
  const tilesImage = new ImageData(new Uint8ClampedArray(tilesRgba), 128, 192);
  tilesCtx.putImageData(tilesImage, 0, 0);
}

/** Persiste en IndexedDB la RAM de batería si ha cambiado. */
async function persistBatterySave(force = false) {
  if (!emu || !emu.is_initialized() || !emu.has_battery()) return;
  const dirty = emu.take_ram_dirty();
  if (!dirty && !force) return;

  try {
    const data = emu.export_save_data();
    if (data && data.length > 0) {
      await writeSaveToDb(emu.save_key(), data);
      const now = new Date().toLocaleTimeString();
      setSaveStatus(`Partida guardada en IndexedDB (${now})`);
    }
  } catch (err) {
    console.error("Error guardando en IndexedDB:", err);
    setSaveStatus("Error al guardar en IndexedDB");
  }
}

/** Sincroniza el estado visual de iconos, botones y tarjetas del catálogo. */
function updateUiControls() {
  const loaded = Boolean(emu && emu.is_initialized());
  const hasBattery = Boolean(loaded && emu.has_battery());

  btnPause.disabled = !loaded;
  btnReset.disabled = !loaded;
  btnStep.disabled = !loaded;
  btnFrame.disabled = !loaded;
  btnExportSav.disabled = !hasBattery;
  savInput.disabled = !hasBattery;
  labelImportSav.classList.toggle("btn-disabled", !hasBattery);

  iconPause.classList.toggle("hidden", paused);
  iconPlay.classList.toggle("hidden", !paused);
  btnPause.title = paused ? "Reanudar" : "Pausar";
  btnPause.setAttribute("aria-label", btnPause.title);

  iconAudioOn.classList.toggle("hidden", audioMuted);
  iconAudioOff.classList.toggle("hidden", !audioMuted);
  btnAudio.title = audioMuted ? "Activar audio" : "Silenciar audio";
  btnAudio.setAttribute("aria-label", btnAudio.title);

  btnDebug.classList.toggle("active", debugVisible);
  powerLed.classList.toggle("on", loaded && !paused);
  dropOverlay.classList.toggle("hidden", loaded);

  for (const card of romCatalogEl.querySelectorAll(".rom-card")) {
    card.classList.toggle("playing", card.dataset.romId === activeCatalogId);
  }
}

/** Carga una ROM desde un `ArrayBuffer` y restaura su partida previa de IndexedDB si existe. */
async function loadRomBuffer(buffer, displayName, catalogId = null) {
  if (!emu) return;
  try {
    await persistBatterySave(false);
    const bytes = new Uint8Array(buffer);
    emu.load_rom(bytes);
    activeCatalogId = catalogId;

    if (audioCtx) {
      emu.set_sample_rate(Math.round(audioCtx.sampleRate));
    }

    if (emu.has_battery()) {
      const saved = await loadSaveFromDb(emu.save_key());
      if (saved) {
        try {
          emu.load_save_data(saved);
          setSaveStatus("Partida restaurada desde IndexedDB");
        } catch (err) {
          console.warn("Guardado previo incompatible:", err);
          setSaveStatus("Guardado previo incompatible; iniciando limpio");
        }
      } else {
        setSaveStatus("Guardado automático activo en IndexedDB");
      }
    } else {
      setSaveStatus("Este cartucho no usa batería");
    }

    paused = false;
    frameAccumulatorMs = 0;
    romStatus.textContent = displayName || emu.rom_title() || "ROM cargada";
    updateUiControls();
    renderScreen();
    renderDebugPanels();
    await ensureAudioStarted();
  } catch (err) {
    romStatus.textContent = `Error al cargar ROM: ${err}`;
    console.error(err);
  }
}

/** Lee un `File` seleccionado o arrastrado por el usuario. */
async function handleRomFile(file) {
  if (!file) return;
  const buffer = await file.arrayBuffer();
  const cleanName = file.name.replace(/\.[^.]+$/, "");
  await loadRomBuffer(buffer, cleanName, null);
}

/** Carga el catálogo de ROMs homebrew precargadas desde `./roms/catalog.json`. */
async function loadCatalog() {
  try {
    const response = await fetch("./roms/catalog.json");
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const entries = await response.json();

    romCatalogEl.innerHTML = "";
    if (!Array.isArray(entries) || entries.length === 0) {
      romCatalogEl.innerHTML = '<p class="catalog-empty">No hay ROMs precargadas.</p>';
      return;
    }

    for (const entry of entries) {
      const card = document.createElement("article");
      card.className = "rom-card";
      card.dataset.romId = entry.id;
      card.title = `${entry.title} — ${entry.author} (${entry.license})`;

      const title = document.createElement("h3");
      title.className = "rom-card-title";
      title.textContent = entry.title;

      const startBtn = document.createElement("button");
      startBtn.type = "button";
      startBtn.className = "icon-btn btn-play-icon";
      startBtn.title = `Iniciar ${entry.title}`;
      startBtn.setAttribute("aria-label", `Iniciar ${entry.title}`);
      startBtn.innerHTML =
        '<svg class="icon icon-sm" viewBox="0 0 24 24" aria-hidden="true"><polygon points="6,4 20,12 6,20"/></svg>';

      startBtn.addEventListener("click", async () => {
        startBtn.disabled = true;
        startBtn.classList.add("is-loading");
        try {
          const romRes = await fetch(entry.file);
          if (!romRes.ok) throw new Error(`No se pudo descargar ${entry.file}`);
          const buffer = await romRes.arrayBuffer();
          await loadRomBuffer(buffer, entry.title, entry.id);
        } catch (err) {
          romStatus.textContent = `Error cargando ${entry.title}: ${err}`;
        } finally {
          startBtn.disabled = false;
          startBtn.classList.remove("is-loading");
        }
      });

      card.append(title, startBtn);
      romCatalogEl.append(card);
    }
  } catch (err) {
    console.warn("No se pudo cargar catalog.json:", err);
    romCatalogEl.innerHTML = '<p class="catalog-empty">Usa "Cargar ROM" o arrastra un archivo .gb.</p>';
  }
}

/** Bucle principal sincronizado a ~59,73 FPS independientemente del refresco del monitor. */
function animationLoop(timestamp) {
  requestAnimationFrame(animationLoop);

  if (!lastTimestamp) {
    lastTimestamp = timestamp;
    fpsLastReport = timestamp;
  }
  const deltaMs = Math.min(timestamp - lastTimestamp, 100);
  lastTimestamp = timestamp;

  if (!emu || !emu.is_initialized() || paused) {
    return;
  }

  const maxFramesThisTick = turbo ? 4 : 2;
  frameAccumulatorMs += turbo ? deltaMs * 3 : deltaMs;

  let ranFrame = false;
  let frames = 0;
  while (frameAccumulatorMs >= FRAME_MS && frames < maxFramesThisTick) {
    try {
      emu.run_frame();
      flushAudio();
      frameAccumulatorMs -= FRAME_MS;
      frames += 1;
      fpsFrames += 1;
      ranFrame = true;
    } catch (err) {
      paused = true;
      romStatus.textContent = `CPU detenida: ${err}`;
      updateUiControls();
      break;
    }
  }

  if (ranFrame) {
    renderScreen();
    renderDebugPanels();
  }

  if (timestamp - fpsLastReport >= 500) {
    const elapsedSec = (timestamp - fpsLastReport) / 1000;
    const fps = fpsFrames / elapsedSec;
    if (fpsStatus) {
      fpsStatus.textContent = `${fps.toFixed(1)} FPS`;
    }
    fpsFrames = 0;
    fpsLastReport = timestamp;
  }

  if (timestamp - lastSaveCheckMs >= AUTO_SAVE_INTERVAL_MS) {
    lastSaveCheckMs = timestamp;
    void persistBatterySave(false);
  }
}

/** Configura los eventos de teclado físico. */
function setupKeyboard() {
  window.addEventListener("keydown", (event) => {
    if (event.code === "Tab") {
      event.preventDefault();
      turbo = true;
      return;
    }
    if (event.code === "Space" && emu && emu.is_initialized()) {
      event.preventDefault();
      paused = !paused;
      updateUiControls();
      return;
    }
    const buttonId = KEY_MAP.get(event.code);
    if (buttonId !== undefined && emu && emu.is_initialized()) {
      event.preventDefault();
      void ensureAudioStarted();
      emu.set_button(buttonId, true);
    }
  });

  window.addEventListener("keyup", (event) => {
    if (event.code === "Tab") {
      turbo = false;
      return;
    }
    const buttonId = KEY_MAP.get(event.code);
    if (buttonId !== undefined && emu && emu.is_initialized()) {
      event.preventDefault();
      emu.set_button(buttonId, false);
    }
  });

  window.addEventListener("blur", () => {
    turbo = false;
    if (!emu || !emu.is_initialized()) return;
    for (let id = 0; id < 8; id += 1) {
      emu.set_button(id, false);
    }
  });
}

/** Configura los controles táctiles/ratón con soporte multitouch mediante Pointer Events. */
function setupTouchControls() {
  const buttons = document.querySelectorAll("[data-button]");
  for (const el of buttons) {
    const buttonId = Number(el.dataset.button);

    const press = (event) => {
      event.preventDefault();
      el.classList.add("pressed");
      if (el.setPointerCapture) {
        try {
          el.setPointerCapture(event.pointerId);
        } catch {
          // Ignorar si el navegador no soporta captura para este puntero.
        }
      }
      void ensureAudioStarted();
      if (emu && emu.is_initialized()) {
        emu.set_button(buttonId, true);
      }
    };

    const release = (event) => {
      event.preventDefault();
      el.classList.remove("pressed");
      if (emu && emu.is_initialized()) {
        emu.set_button(buttonId, false);
      }
    };

    el.addEventListener("pointerdown", press);
    el.addEventListener("pointerup", release);
    el.addEventListener("pointercancel", release);
    el.addEventListener("lostpointercapture", release);
  }
}

/** Configura carga de ROMs por selector de archivos y por arrastrar y soltar. */
function setupRomLoading() {
  romInput.addEventListener("change", (event) => {
    const file = event.target.files?.[0];
    void handleRomFile(file);
    romInput.value = "";
  });

  const preventDefaults = (event) => {
    event.preventDefault();
    event.stopPropagation();
  };

  for (const eventName of ["dragenter", "dragover", "dragleave", "drop"]) {
    window.addEventListener(eventName, preventDefaults);
  }

  window.addEventListener("dragover", () => dropZone.classList.add("drag-active"));
  window.addEventListener("dragleave", (event) => {
    if (event.relatedTarget === null) {
      dropZone.classList.remove("drag-active");
    }
  });
  window.addEventListener("drop", (event) => {
    dropZone.classList.remove("drag-active");
    const file = event.dataTransfer?.files?.[0];
    void handleRomFile(file);
  });
}

/** Configura botones de la barra superior, tamaño de pantalla y controles de depuración. */
function setupToolbarAndDebug() {
  btnPause.addEventListener("click", () => {
    if (!emu || !emu.is_initialized()) return;
    paused = !paused;
    if (paused && audioNode) {
      audioNode.port.postMessage({ type: "clear" });
    }
    updateUiControls();
    renderDebugPanels();
  });

  btnReset.addEventListener("click", async () => {
    if (!emu || !emu.is_initialized()) return;
    await persistBatterySave(false);
    try {
      emu.reset();
      if (emu.has_battery()) {
        const saved = await loadSaveFromDb(emu.save_key());
        if (saved) emu.load_save_data(saved);
      }
      paused = false;
      updateUiControls();
      renderScreen();
      renderDebugPanels();
    } catch (err) {
      romStatus.textContent = `Error al reiniciar: ${err}`;
    }
  });

  btnAudio.addEventListener("click", async () => {
    audioMuted = !audioMuted;
    updateUiControls();
    if (audioMuted && audioNode) {
      audioNode.port.postMessage({ type: "clear" });
    } else if (!audioMuted) {
      await ensureAudioStarted();
    }
  });

  btnPalette.addEventListener("click", () => {
    if (!emu) return;
    currentPalette = (currentPalette + 1) % PALETTE_NAMES.length;
    btnPalette.dataset.palette = String(currentPalette);
    btnPalette.title = `Paleta: ${PALETTE_NAMES[currentPalette]} (clic para cambiar)`;
    emu.set_palette(currentPalette);
    renderScreen();
    renderDebugPanels();
  });

  btnSize.addEventListener("click", () => {
    screenExpanded = !screenExpanded;
    dropZone.classList.toggle("expanded", screenExpanded);
    iconExpand.classList.toggle("hidden", screenExpanded);
    iconShrink.classList.toggle("hidden", !screenExpanded);
    btnSize.title = screenExpanded ? "Reducir pantalla" : "Agrandar pantalla";
  });

  btnFullscreen.addEventListener("click", async () => {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else if (screenWrap.requestFullscreen) {
        await screenWrap.requestFullscreen();
      }
    } catch (err) {
      console.warn("No se pudo activar pantalla completa:", err);
    }
  });

  btnExportSav.addEventListener("click", () => {
    if (!emu || !emu.has_battery()) return;
    const data = emu.export_save_data();
    if (!data) return;
    const blob = new Blob([data], { type: "application/octet-stream" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `${emu.rom_title() || "rustboy"}.sav`;
    a.click();
    URL.revokeObjectURL(url);
  });

  savInput.addEventListener("change", async (event) => {
    const file = event.target.files?.[0];
    if (!file || !emu || !emu.has_battery()) return;
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      emu.load_save_data(bytes);
      await persistBatterySave(true);
      setSaveStatus(`Guardado ${file.name} importado en IndexedDB`);
    } catch (err) {
      setSaveStatus(`Error al importar .sav: ${err}`);
    }
    savInput.value = "";
  });

  btnDebug.addEventListener("click", () => {
    debugVisible = !debugVisible;
    debugPanel.classList.toggle("hidden", !debugVisible);
    btnDebug.setAttribute("aria-expanded", String(debugVisible));
    updateUiControls();
    renderDebugPanels();
  });

  btnStep.addEventListener("click", () => {
    if (!emu || !emu.is_initialized()) return;
    paused = true;
    try {
      emu.step_instruction();
      emu.take_audio_samples();
      updateUiControls();
      renderScreen();
      renderDebugPanels();
    } catch (err) {
      romStatus.textContent = `Error en paso: ${err}`;
    }
  });

  btnFrame.addEventListener("click", () => {
    if (!emu || !emu.is_initialized()) return;
    paused = true;
    try {
      emu.run_frame();
      emu.take_audio_samples();
      updateUiControls();
      renderScreen();
      renderDebugPanels();
    } catch (err) {
      romStatus.textContent = `Error en frame: ${err}`;
    }
  });

  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
      void persistBatterySave(false);
    }
  });

  // Alterna el globo informativo de juegos precargados al hacer clic o tap.
  btnLibraryInfo.addEventListener("click", (event) => {
    event.stopPropagation();
    const isOpen = libraryInfoWrap.classList.toggle("open");
    btnLibraryInfo.setAttribute("aria-expanded", String(isOpen));
  });

  document.addEventListener("click", (event) => {
    if (!libraryInfoWrap.contains(event.target)) {
      libraryInfoWrap.classList.remove("open");
      btnLibraryInfo.setAttribute("aria-expanded", "false");
    }
  });
}

/** Punto de entrada: inicializa el módulo WASM, carga el catálogo y arranca la interfaz. */
async function bootstrap() {
  try {
    await init();
    emu = new WasmEmulator();
    renderScreen();
    updateUiControls();
    setupKeyboard();
    setupTouchControls();
    setupRomLoading();
    setupToolbarAndDebug();
    await loadCatalog();
    requestAnimationFrame(animationLoop);
  } catch (err) {
    romStatus.textContent = `Error iniciando WASM: ${err}`;
    console.error(err);
  }
}

void bootstrap();
