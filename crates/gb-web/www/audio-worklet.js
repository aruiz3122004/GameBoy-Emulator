// AudioWorkletProcessor para reproducir el flujo estéreo generado por la APU de rustboy.
// Mantiene un buffer circular en coma flotante para absorber variaciones de frame sin cortes.

const RING_CAPACITY_FRAMES = 8192;

class RustboyAudioProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.leftRing = new Float32Array(RING_CAPACITY_FRAMES);
    this.rightRing = new Float32Array(RING_CAPACITY_FRAMES);
    this.readIndex = 0;
    this.writeIndex = 0;
    this.available = 0;

    this.port.onmessage = (event) => {
      const msg = event.data;
      if (msg && msg.type === "clear") {
        this.readIndex = 0;
        this.writeIndex = 0;
        this.available = 0;
        return;
      }
      if (msg instanceof Float32Array) {
        this.pushInterleaved(msg);
      }
    };
  }

  /** Inserta muestras estéreo intercaladas [L0, R0, L1, R1, ...] en el buffer circular. */
  pushInterleaved(samples) {
    const frameCount = Math.floor(samples.length / 2);
    for (let i = 0; i < frameCount; i++) {
      // Si el buffer se llena, descartamos la muestra más antigua para limitar la latencia.
      if (this.available >= RING_CAPACITY_FRAMES) {
        this.readIndex = (this.readIndex + 1) % RING_CAPACITY_FRAMES;
        this.available -= 1;
      }
      this.leftRing[this.writeIndex] = samples[i * 2];
      this.rightRing[this.writeIndex] = samples[i * 2 + 1];
      this.writeIndex = (this.writeIndex + 1) % RING_CAPACITY_FRAMES;
      this.available += 1;
    }
  }

  process(_inputs, outputs) {
    const output = outputs[0];
    if (!output || output.length === 0) return true;

    const outLeft = output[0];
    const outRight = output.length > 1 ? output[1] : output[0];

    for (let i = 0; i < outLeft.length; i++) {
      if (this.available > 0) {
        const l = this.leftRing[this.readIndex];
        const r = this.rightRing[this.readIndex];
        this.readIndex = (this.readIndex + 1) % RING_CAPACITY_FRAMES;
        this.available -= 1;
        outLeft[i] = l;
        if (outRight !== outLeft) {
          outRight[i] = r;
        }
      } else {
        outLeft[i] = 0;
        if (outRight !== outLeft) {
          outRight[i] = 0;
        }
      }
    }
    return true;
  }
}

registerProcessor("rustboy-audio-processor", RustboyAudioProcessor);
