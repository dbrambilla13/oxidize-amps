// latency.html's audio thread: plays a click every 0.4 s and counts the samples until it is heard.
const LOUD = 0.02;

registerProcessor(
  "click",
  class extends AudioWorkletProcessor {
    constructor() {
      super();
      this.frame = 0;
      this.heard = false;
      // Half a second first, for the input to settle.
      this.period = Math.round(0.4 * sampleRate);
      this.skip = Math.round(0.5 * sampleRate);
    }

    process([[guitar]], [output]) {
      for (let i = 0; i < output[0].length; i++, this.frame++) {
        const since = this.frame - this.skip;
        const at = since % this.period;
        if (since < 0) continue;
        if (at === 0) this.heard = false;
        for (const side of output) side[i] = at < 48 ? 0.5 : 0;
        if (guitar && !this.heard && Math.abs(guitar[i]) > LOUD) {
          this.heard = true;
          this.port.postMessage((1000 * at) / sampleRate);
        }
      }
      return true;
    }
  },
);
