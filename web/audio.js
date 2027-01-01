// What the app needs of the browser's audio that only JavaScript can do (amp-app/src/web.rs).
// The worklet loads this file too, through amp.js: nothing here may run on import.

const RAW = { echoCancellation: false, noiseSuppression: false, autoGainControl: false };

async function list(kind) {
  const all = await navigator.mediaDevices.enumerateDevices();
  // "default" and "communications" repeat a device that is in the list under its own name.
  return all.filter(
    (d) => d.kind === kind && d.label && !["default", "communications"].includes(d.deviceId),
  );
}

export async function devices() {
  const inputs = (await list("audioinput")).map((d) => [
    d.label,
    d.getCapabilities?.().channelCount?.max ?? 2,
  ]);
  // A browser without setSinkId plays only on the system's output.
  const choose = "setSinkId" in AudioContext.prototype;
  const outputs = choose ? (await list("audiooutput")).map((d) => [d.label, 2]) : [];
  return [inputs, outputs];
}

export function open(rate, latency) {
  const context = new AudioContext({ sampleRate: rate, latencyHint: latency });
  // A browser may hold the sound back until the next click or key.
  const resume = () => {
    if (context.state === "closed") {
      for (const e of ["pointerdown", "keydown"]) removeEventListener(e, resume, true);
    } else if (context.state !== "running") context.resume();
  };
  for (const e of ["pointerdown", "keydown"]) addEventListener(e, resume, true);
  resume();
  return context;
}

export async function connect(context, module, memory, player, input, output, channel) {
  const audio = { ...RAW, channelCount: { ideal: Math.max(2, channel + 1) } };
  const wanted = input && (await list("audioinput")).find((d) => d.label === input);
  if (wanted) audio.deviceId = { exact: wanted.deviceId };
  const stream = await navigator.mediaDevices.getUserMedia({ audio });
  const stop = () => stream.getTracks().forEach((t) => t.stop());
  context.addEventListener("statechange", () => context.state === "closed" && stop());
  try {
    const sink = output && (await list("audiooutput")).find((d) => d.label === output);
    if (sink && context.setSinkId) await context.setSinkId(sink.deviceId);
    await context.audioWorklet.addModule(new URL("worklet.js", document.baseURI));
    // Closed meanwhile: the player is about to be freed, so the worklet must not get it.
    if (context.state === "closed") throw new Error("Closed while opening");
    const node = new AudioWorkletNode(context, "amp", {
      outputChannelCount: [2],
      channelInterpretation: "discrete",
      processorOptions: { module, memory, player, channel },
    });
    node.onprocessorerror = () => console.error("The audio thread stopped");
    context.createMediaStreamSource(stream).connect(node).connect(context.destination);
  } catch (err) {
    stop();
    throw err;
  }
  const track = stream.getAudioTracks()[0];
  return [track.label, track.getSettings().channelCount ?? 2];
}

export async function close(context) {
  if (context.state !== "closed") await context.close();
}
