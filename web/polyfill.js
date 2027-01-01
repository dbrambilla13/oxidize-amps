// wasm-bindgen's code makes these on import, and an audio worklet has neither. It uses them only
// for strings, which never cross to the audio thread.
globalThis.TextDecoder ??= class {
  decode() {
    return "";
  }
};
globalThis.TextEncoder ??= class {
  encode() {
    return new Uint8Array();
  }
};
