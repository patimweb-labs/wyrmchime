// Runs in the audio thread: collects 20 ms of the microphone, and mixes the
// voices of the others behind a small buffer that evens out late packets.
const FRAME = 960, START = 2880, MOST = 14400;
class Mic extends AudioWorkletProcessor {
  constructor() { super(); this.at = 0; this.pcm = [null, null]; }
  // The first input is the microphone, the second the own sounds.
  process(inputs) {
    const n = (inputs[0][0] || inputs[1][0])?.length;
    if (!n) return true;
    for (let k = 0; k < 2; k++) if (inputs[k][0]) (this.pcm[k] ||= new Float32Array(FRAME)).set(inputs[k][0].subarray(0, FRAME - this.at), this.at);
    this.at += n;
    if (this.at < FRAME) return true;
    this.port.postMessage(this.pcm, this.pcm.filter(p => p).map(p => p.buffer));
    this.pcm = [null, null];
    // Blocks of 128 do not fit into 960 evenly.
    this.at -= FRAME;
    for (let k = 0; k < 2 && this.at; k++) if (inputs[k][0]) (this.pcm[k] = new Float32Array(FRAME)).set(inputs[k][0].subarray(n - this.at));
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
