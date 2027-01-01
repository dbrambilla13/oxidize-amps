//! The app's audio engine in a browser, in place of `audio.rs`: one AudioWorklet whose input is
//! the guitar and whose output is the sound, so the two share a clock and need no ring.
//!
//! The worklet runs this same WebAssembly module on the browser's audio thread, over the window's
//! memory: [`Shared`] works there as it does between two native threads. What only JavaScript can
//! do (devices, permissions, the AudioContext) is in `web/audio.js`; `web/worklet.js` calls
//! [`player_run`] for every block.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use js_sys::{Array, Promise};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::player::{BLOCK, DeviceInfo, Player, RATES, Running, Shared};
use crate::settings::Audio;

#[wasm_bindgen(module = "/../web/audio.js")]
extern "C" {
    /// An AudioContext.
    #[derive(Clone)]
    type Context;
    #[wasm_bindgen(method, getter, js_name = sampleRate)]
    fn sample_rate(this: &Context) -> f32;
    #[wasm_bindgen(method, getter, js_name = baseLatency)]
    fn base_latency(this: &Context) -> Option<f32>;
    #[wasm_bindgen(method, getter, js_name = outputLatency)]
    fn output_latency(this: &Context) -> Option<f32>;

    #[wasm_bindgen(catch)]
    fn open(rate: Option<u32>, latency: f64) -> Result<Context, JsValue>;
    /// Resolves to the input's name and its number of channels.
    fn connect(
        context: &Context,
        module: JsValue,
        memory: JsValue,
        player: usize,
        input: Option<String>,
        output: Option<String>,
        channel: usize,
    ) -> Promise;
    fn close(context: &Context) -> Promise;
    /// Resolves to `[name, channels]` pairs: the inputs, then the outputs.
    fn devices() -> Promise;
}

thread_local! {
    /// The inputs and the outputs, as of the last look.
    static DEVICES: RefCell<[Vec<DeviceInfo>; 2]> = RefCell::default();
}

pub fn inputs() -> Vec<DeviceInfo> {
    DEVICES.with_borrow(|d| d[0].clone())
}

pub fn outputs() -> Vec<DeviceInfo> {
    DEVICES.with_borrow(|d| d[1].clone())
}

/// Look at the devices again; [`inputs`] and [`outputs`] have them when it is done.
async fn rescan() {
    let Ok(lists) = JsFuture::from(devices()).await else {
        return;
    };
    let list = |i| -> Vec<DeviceInfo> {
        let devices = Array::from(&Array::from(&lists).get(i));
        let device = |d: JsValue| {
            let d = Array::from(&d);
            DeviceInfo {
                name: d.get(0).as_string().unwrap_or_default(),
                channels: d.get(1).as_f64().unwrap_or(2.0) as u16,
                // The browser resamples to the page's rate.
                rates: RATES.to_vec(),
            }
        };
        devices.iter().map(device).collect()
    };
    DEVICES.set([list(0), list(1)]);
}

/// [`Player`] with the buffers it shares with the worklet.
struct WebPlayer {
    player: Player,
    left: [f32; BLOCK],
    right: [f32; BLOCK],
    shared: Arc<Shared>,
}

/// Where the worklet writes the guitar and reads the left side (`right`: the right one).
#[wasm_bindgen]
pub fn player_buffer(player: usize, right: bool) -> usize {
    let player = player as *const WebPlayer;
    // SAFETY: `player` comes from `Engine::start` and lives until its context has closed; no
    // reference is made, only an address.
    unsafe {
        if right {
            (&raw const (*player).right) as usize
        } else {
            (&raw const (*player).left) as usize
        }
    }
}

/// One block, in the audio thread. `load` is the worklet's last measure of its own CPU load.
#[wasm_bindgen]
pub fn player_run(player: usize, frames: usize, load: f32) {
    // SAFETY: as for `player_buffer`; after `Engine::start` hands it over, only the worklet's one
    // thread makes a reference to it, here.
    let p = unsafe { &mut *(player as *mut WebPlayer) };
    let frames = frames.min(BLOCK);
    let (left, right) = (&mut p.left[..frames], &mut p.right[..frames]);
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs())).to_bits();
    p.shared.in_peak.fetch_max(peak(left), Ordering::Relaxed);
    p.shared.load.fetch_max(load.to_bits(), Ordering::Relaxed);
    p.player.update();
    p.player.process(left, right, true);
    for (shared, side) in p.shared.out_peak.iter().zip([left, right]) {
        shared.fetch_max(peak(side), Ordering::Relaxed);
    }
}

pub struct Engine {
    context: Context,
    player: *mut WebPlayer,
    /// What the player asked for, and once it is open the input's name and channels.
    input: std::rc::Rc<RefCell<(String, u16)>>,
    output: String,
}

impl Engine {
    /// The sound starts when the browser has given the guitar's input; a failure by then goes to
    /// [`Shared::error`].
    pub fn start(audio: &Audio, shared: Arc<Shared>) -> Result<Engine, String> {
        let rate = audio.sample_rate.unwrap_or(48_000);
        let latency = f64::from(audio.buffer) / f64::from(rate);
        let context = open(audio.sample_rate, latency).map_err(|e| message(&e))?;
        let rate = context.sample_rate();
        shared.set_sample_rate(rate as u32);
        let player = Box::into_raw(Box::new(WebPlayer {
            player: Player::new(rate, shared.clone()),
            left: [0.0; BLOCK],
            right: [0.0; BLOCK],
            shared: shared.clone(),
        }));
        let input = std::rc::Rc::new(RefCell::new((String::new(), 2)));
        let connected = connect(
            &context,
            wasm_bindgen::module(),
            wasm_bindgen::memory(),
            player as usize,
            audio.input.clone(),
            audio.output.clone(),
            audio.input_channel,
        );
        let opened = input.clone();
        spawn_local(async move {
            match JsFuture::from(connected).await {
                Ok(device) => {
                    let d = Array::from(&device);
                    let channels = d.get(1).as_f64().unwrap_or(2.0) as u16;
                    *opened.borrow_mut() = (d.get(0).as_string().unwrap_or_default(), channels);
                }
                Err(err) => shared.report(message(&err)),
            }
            rescan().await;
        });
        Ok(Engine {
            context,
            player,
            input,
            output: audio.output.clone().unwrap_or("default".to_string()),
        })
    }

    pub fn running(&self) -> Running {
        let (input, input_channels) = self.input.borrow().clone();
        let seconds = self.context.base_latency().unwrap_or(0.0)
            + self.context.output_latency().unwrap_or(0.0);
        Running {
            input,
            output: self.output.clone(),
            input_channels,
            // shortcut: the first two outputs only, until someone needs others of an interface.
            output_channels: 2,
            sample_rate: self.context.sample_rate() as u32,
            buffer: None,
            latency_ms: 1000.0 * seconds,
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let closed = close(&self.context);
        let player = self.player;
        // shortcut: the closed worklet's 1 MB stack is not given back, until restarts are common.
        spawn_local(async move {
            if JsFuture::from(closed).await.is_ok() {
                // SAFETY: made by `Box::into_raw` in `start` and dropped once; the context has
                // closed, so its audio thread runs no more.
                drop(unsafe { Box::from_raw(player) });
            }
        });
    }
}

fn message(err: &JsValue) -> String {
    match err.dyn_ref::<js_sys::Error>() {
        Some(e) => String::from(e.message()),
        None => format!("{err:?}"),
    }
}

/// Start the app on the page's canvas.
#[wasm_bindgen]
pub async fn launch(canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
    eframe::WebRunner::new()
        .start(
            canvas,
            eframe::WebOptions::default(),
            Box::new(|cc| {
                amp_ui_egui::theme::apply(&cc.egui_ctx);
                Ok(Box::new(crate::App::new()))
            }),
        )
        .await
}
