// The page before the app: signs the player in, asks for the guitar's input, then loads the app.
import { signedIn, signIn, signOut } from "./login.js";

const $ = (id) => document.getElementById(id);

const WHY = {
  NotAllowedError: "The browser did not let this page use the microphone: allow it, then press Play.",
  NotFoundError: "No audio input found: plug in your interface, then press Play.",
};

const show = (err) => {
  console.error(err);
  $("error").textContent = WHY[err.name] ?? String(err.message ?? err);
  $("error").hidden = false;
};

async function play() {
  if (!globalThis.crossOriginIsolated || !globalThis.AudioWorkletNode)
    throw new Error("This browser is too old for the app: update it, or try Chrome.");
  // Before the app, so that a refusal is explained here; the app then opens the chosen input.
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  stream.getTracks().forEach((t) => t.stop());
  // The page may have been open for longer than the sign-in lasts.
  if (!(await signedIn())) return update();
  const wasm = await fetch("amp_bg.wasm");
  if (wasm.status === 401) {
    signOut();
    return update();
  }
  if (wasm.status === 403) {
    signOut();
    update();
    throw new Error("This account cannot play here yet.");
  }
  if (!wasm.ok) throw new Error(`The app did not load (${wasm.status}): try again.`);
  const app = await import("./amp.js");
  await app.default({ module_or_path: wasm });
  $("app").hidden = false;
  await app.launch($("app"));
  $("start").hidden = true;
}

$("play").addEventListener("click", async () => {
  $("play").disabled = true;
  $("play").textContent = "Loading…";
  $("error").hidden = true;
  try {
    await play();
  } catch (err) {
    $("app").hidden = true;
    show(err);
  }
  $("play").disabled = false;
  $("play").textContent = "Play";
});
$("sign-in").addEventListener("click", () => signIn().catch(show));

/// Show the button for what comes next.
async function update() {
  const ready = await signedIn().catch((err) => void show(err));
  $("play").hidden = !ready;
  $("sign-in").hidden = ready;
}
update();
