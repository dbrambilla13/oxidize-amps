// The browser's audio thread: runs the app's own module over the window's memory.
import "./polyfill.js";
import { initSync, player_buffer, player_run } from "./amp.js";

// Worklets may have only the millisecond clock: the load is averaged over many blocks.
const now = () => globalThis.performance?.now() ?? Date.now();
const LOAD_SECONDS = 0.25;

registerProcessor(
  "amp",
  class extends AudioWorkletProcessor {
    constructor({ processorOptions: { module, memory, player, channel } }) {
      super();
      initSync({ module, memory, thread_stack_size: 1 << 20 });
      // Shared memory never moves, so the views last even when it grows.
      const view = (right) => new Float32Array(memory.buffer, player_buffer(player, right), 1024);
      Object.assign(this, { player, channel, left: view(false), right: view(true) });
      Object.assign(this, { busy: 0, frames: 0, load: 0 });
    }

    process([input], [output]) {
      const start = now();
      const frames = output[0].length;
      const guitar = input[this.channel] ?? input[0];
      if (guitar) this.left.set(guitar);
      else this.left.fill(0, 0, frames);
      player_run(this.player, frames, this.load);
      output[0].set(this.left.subarray(0, frames));
      output[1]?.set(this.right.subarray(0, frames));
      this.busy += now() - start;
      this.frames += frames;
      if (this.frames >= LOAD_SECONDS * sampleRate) {
        this.load = (this.busy / 1000) * (sampleRate / this.frames);
        this.busy = this.frames = 0;
      }
      return true;
    }
  },
);
