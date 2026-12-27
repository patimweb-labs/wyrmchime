// Runs in the audio thread: collects 20 ms of the microphone, and mixes the
// voices of the others behind a small buffer that evens out late packets.
const FRAME = 960, START = 2880, MOST = 14400;
class Mic extends AudioWorkletProcessor {
  constructor() { super(); this.pcm = new Float32Array(FRAME); this.at = 0; }
  process([input]) {
    const c = input[0];
    if (c) for (let i = 0; i < c.length; i++) {
      this.pcm[this.at++] = c[i];
      if (this.at === FRAME) {
        this.port.postMessage(this.pcm, [this.pcm.buffer]);
        this.pcm = new Float32Array(FRAME);
        this.at = 0;
      }
    }
    return true;
  }
}
class Mix extends AudioWorkletProcessor {
  constructor() {
    super();
    this.voices = new Map();
    this.port.onmessage = ({ data }) => {
      if (data.forget !== undefined) {
        if (data.forget) this.voices.delete(data.forget); else this.voices.clear();
        return;
      }
      let v = this.voices.get(data.id);
      if (!v) this.voices.set(data.id, v = { parts: [], at: 0, size: 0, playing: false, gain: 1 });
      if (data.gain !== undefined) { v.gain = data.gain; return; }
      v.parts.push(data.pcm);
      v.size += data.pcm.length;
      // Too much waiting means delay: catch up.
      while (v.size > MOST && v.parts.length > 1) {
        v.size -= v.parts.shift().length - v.at;
        v.at = 0;
      }
    };
  }
  process(_, [output]) {
    const out = output[0];
    for (const v of this.voices.values()) {
      if (!v.playing) {
        if (v.size < START) continue;
        v.playing = true;
      }
      for (let i = 0; i < out.length; i++) {
        const p = v.parts[0];
        if (!p) { v.playing = false; v.size = 0; break; }
        out[i] += p[v.at++] * v.gain;
        v.size--;
        if (v.at === p.length) { v.parts.shift(); v.at = 0; }
      }
    }
    for (let i = 0; i < out.length; i++) out[i] = Math.tanh(out[i]);
    for (let c = 1; c < output.length; c++) output[c].set(out);
    return true;
  }
}
registerProcessor('mic', Mic);
registerProcessor('mix', Mix);
