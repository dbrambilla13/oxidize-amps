// Times a click from the browser's output back to its input (see latency.html), with the same
// audio settings as the app's audio.js.
const $ = (id) => document.getElementById(id);
const CLICKS = 12;

async function measure(buffer) {
  const audio = { echoCancellation: false, noiseSuppression: false, autoGainControl: false };
  const stream = await navigator.mediaDevices.getUserMedia({ audio });
  const context = new AudioContext({ latencyHint: buffer / 48000 });
  try {
    await context.resume();
    await context.audioWorklet.addModule("click.js");
    const node = new AudioWorkletNode(context, "click", { outputChannelCount: [2] });
    const times = new Promise((resolve, reject) => {
      const ms = [];
      node.port.onmessage = ({ data }) => ms.push(data) === CLICKS && resolve(ms);
      const silent = "No click came back: check the cable and the levels.";
      setTimeout(() => reject(new Error(silent)), 10000);
    });
    context.createMediaStreamSource(stream).connect(node).connect(context.destination);
    const ms = (await times).sort((a, b) => a - b);
    const output = 1000 * ((context.baseLatency ?? 0) + (context.outputLatency ?? 0));
    return { label: stream.getAudioTracks()[0].label, rate: context.sampleRate, ms, output };
  } finally {
    stream.getTracks().forEach((t) => t.stop());
    await context.close();
  }
}

$("measure").addEventListener("click", async () => {
  $("measure").disabled = true;
  $("results").replaceChildren();
  try {
    for (const buffer of [64, 128, 256, 512]) {
      $("status").textContent = `Measuring ${buffer} samples…`;
      const { label, rate, ms, output } = await measure(buffer);
      const row = $("results").insertRow();
      for (const text of [
        buffer,
        rate,
        `${ms[CLICKS / 2].toFixed(1)} ms`,
        `${ms[0].toFixed(1)}–${ms.at(-1).toFixed(1)}`,
        `${output.toFixed(1)} ms`,
      ])
        row.insertCell().textContent = text;
      $("status").textContent = `Done, with ${label}.`;
    }
  } catch (err) {
    $("status").textContent = String(err.message ?? err);
  }
  $("measure").disabled = false;
});
