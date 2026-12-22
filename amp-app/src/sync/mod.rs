//! Preset sync: the player's banks, the same on every computer where they sign in. Only in the
//! app: the plugin reads the same folder. See "Preset sync" in `docs/DESIGN.md`.
//!
//! The window's thread owns the files and decides what to do ([`plan`]); a thread of its own
//! talks to the cloud ([`cloud`]), so a slow connection never holds the window.

mod cloud;
mod plan;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use amp_ui::preset::{BANKS, Bank, Preset, SLOTS, bank_file};
use amp_ui_egui::theme::{ACCENT, GREY, WHITE};
use eframe::egui::{Button, ColorImage, Image, RichText, Sense, TextureHandle, Ui, vec2};
use serde::{Deserialize, Serialize};

use cloud::{Cloud, Error};
use plan::{Link, Place, Plan, Push, Row, plan};

/// Between two looks at the cloud.
const EVERY: Duration = Duration::from_secs(180);
/// Between two looks at the folder; a save is sent at the next one.
const LOOK: Duration = Duration::from_secs(3);
/// What the last sync left, next to the banks.
const STATE_FILE: &str = "sync.json";
/// Across the account's picture in the top bar.
const AVATAR: f32 = 26.0;

#[derive(Default, Serialize, Deserialize)]
struct State {
    /// The account these presets belong to.
    user: String,
    links: Vec<Link>,
}

enum Order {
    SignIn,
    SignOut,
    Fetch,
    Send(Vec<Push>),
}

enum News {
    /// Signed in, as this user and email.
    In(String, String),
    Out,
    Rows(Vec<Row>),
    /// The changes that went through, and whether all of them did.
    Sent(Vec<Push>, bool),
    Failed(Error),
    /// The account's picture, on its own after an answer.
    Picture(ColorImage),
}

pub struct Sync {
    dir: PathBuf,
    state: State,
    account: Option<(String, String)>,
    /// The account's picture as it came, and then on the graphics card.
    image: Option<ColorImage>,
    picture: Option<TextureHandle>,
    orders: Sender<Order>,
    news: Receiver<News>,
    cancel: Arc<AtomicBool>,
    signing_in: bool,
    busy: bool,
    line: String,
    next: Instant,
    looked: Instant,
    seen: Vec<Option<SystemTime>>,
}

impl Sync {
    /// `dir` holds the banks, `session` is the file for the sign-in.
    pub fn new(dir: PathBuf, session: PathBuf) -> Self {
        let (orders, inbox) = channel();
        let (outbox, news) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cloud = Cloud::new(session);
        let account = account(&cloud);
        let stop = cancel.clone();
        std::thread::spawn(move || work(cloud, &inbox, &outbox, &stop));
        let state = std::fs::read_to_string(dir.join(STATE_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let now = Instant::now();
        Self {
            seen: times(&dir),
            dir,
            state,
            account,
            image: None,
            picture: None,
            orders,
            news,
            cancel,
            signing_in: false,
            busy: false,
            line: String::new(),
            next: now,
            looked: now,
        }
    }

    /// Called every frame. Returns the slots a sync has just changed on this computer.
    pub fn tick(&mut self) -> Vec<Place> {
        let mut changed = Vec::new();
        while let Ok(news) = self.news.try_recv() {
            self.busy &= matches!(news, News::Picture(_));
            match news {
                News::Picture(image) => self.image = Some(image),
                News::In(user, email) => {
                    self.signing_in = false;
                    self.account = Some((user, email));
                    self.picture = None;
                    self.next = Instant::now();
                }
                News::Out => {
                    self.account = None;
                    self.line.clear();
                }
                News::Rows(rows) => match self.receive(rows) {
                    Ok(places) => changed.extend(places),
                    Err(why) => self.line = why,
                },
                News::Sent(sent, all) => {
                    for push in sent {
                        Plan::sent(&mut self.state.links, push);
                    }
                    self.save_state();
                    if !all {
                        // Another computer was faster: look again.
                        self.next = Instant::now();
                    }
                }
                News::Failed(error) => {
                    self.signing_in = false;
                    self.line = match error {
                        Error::Offline => "Sync is not available now. Your presets stay on this \
                                           computer and sync when it is back."
                            .into(),
                        Error::SignedOut => {
                            self.account = None;
                            "Sign in again to sync.".into()
                        }
                        Error::Cancelled => String::new(),
                        Error::Other(why) => format!("Could not sync: {why}"),
                    };
                }
            }
        }
        let now = Instant::now();
        if self.account.is_some() && !self.busy {
            if now >= self.looked + LOOK {
                self.looked = now;
                let times = times(&self.dir);
                if times != self.seen {
                    self.seen = times;
                    self.next = now;
                }
            }
            if now >= self.next {
                self.next = now + EVERY;
                self.order(Order::Fetch);
            }
        }
        changed
    }

    fn order(&mut self, order: Order) {
        self.busy = self.orders.send(order).is_ok();
    }

    /// Bring this computer in line with the cloud's `rows`, then send what the cloud lacks.
    fn receive(&mut self, rows: Vec<Row>) -> Result<Vec<Place>, String> {
        let Some((user, _)) = &self.account else {
            return Ok(Vec::new());
        };
        if self.state.user.is_empty() {
            back_up(&self.dir).map_err(|e| format!("Could not back up your presets: {e}"))?;
            self.state.user = user.clone();
        } else if self.state.user != *user {
            return Err("The presets on this computer belong to another account.".into());
        }
        let (local, gone) = read_banks(&self.dir)?;
        // A bank whose file is gone was not cleared by the player: take it back from the cloud.
        self.state.links.retain(|l| !gone.contains(&l.place.0));
        let new = plan(&local, &self.state.links, rows, || {
            uuid::Uuid::new_v4().to_string()
        });
        let mut changed = Vec::new();
        for bank in 0..BANKS as u8 {
            for slot in 0..SLOTS as u8 {
                let p = (bank, slot);
                if local.get(&p) != new.local.get(&p) {
                    let preset = new.local.get(&p).cloned();
                    Bank::set_slot(&self.dir, bank.into(), slot.into(), preset)
                        .map_err(|e| format!("Could not save: {e}"))?;
                    changed.push(p);
                }
            }
        }
        self.state.links = new.links;
        self.save_state();
        self.seen = times(&self.dir);
        self.line = match new.unresolved {
            0 => "Synced".into(),
            n => format!("{n} not synced: free a slot, or update Oxidize Amps."),
        };
        if !new.pushes.is_empty() {
            self.order(Order::Send(new.pushes));
        }
        Ok(changed)
    }

    fn save_state(&self) {
        // Lost, the next sync matches equal presets again: nothing is overwritten.
        if let Ok(text) = serde_json::to_string(&self.state) {
            let tmp = self.dir.join("sync.json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, self.dir.join(STATE_FILE));
            }
        }
    }

    /// Who is signed in, for the top bar: the picture, or the initial until there is one. Nothing
    /// when signed out. Returns whether it was clicked.
    pub fn avatar(&mut self, ui: &mut Ui) -> bool {
        let Some((_, email)) = &self.account else {
            return false;
        };
        if let Some(image) = self.image.take() {
            let texture = ui.ctx().load_texture("account", image, Default::default());
            self.picture = Some(texture);
        }
        let size = vec2(AVATAR, AVATAR);
        let round = AVATAR as u8 / 2;
        let response = match &self.picture {
            Some(texture) => ui.add(
                Image::new(texture)
                    .fit_to_exact_size(size)
                    .corner_radius(round)
                    .alt_text(email)
                    .sense(Sense::click()),
            ),
            None => {
                let initial: String = email.chars().take(1).flat_map(char::to_uppercase).collect();
                ui.add(Button::new(initial).min_size(size).corner_radius(round))
            }
        };
        response.on_hover_text(email).clicked()
    }

    /// The settings dialog's section.
    pub fn show(&mut self, ui: &mut Ui) {
        ui.label(RichText::new("Sync presets").color(ACCENT));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let note = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).small().color(GREY));
            if self.signing_in {
                note(ui, "Finish signing in in your browser.");
                if ui.button("Cancel").clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            } else if let Some((_, email)) = &self.account {
                ui.label(RichText::new(email).color(WHITE));
                let out = ui.button("Sign out").clicked();
                note(ui, if self.busy { "Syncing…" } else { &self.line });
                if out {
                    self.order(Order::SignOut);
                }
            } else {
                if ui.button("Sign in with Google").clicked() {
                    self.cancel.store(false, Ordering::Relaxed);
                    self.signing_in = true;
                    self.line.clear();
                    self.order(Order::SignIn);
                }
                note(
                    ui,
                    if self.line.is_empty() {
                        "The same presets on all your computers. Without it, everything works as usual."
                    } else {
                        &self.line
                    },
                );
            }
        });
    }
}

fn account(cloud: &Cloud) -> Option<(String, String)> {
    let s = cloud.session.as_ref()?;
    Some((s.user.clone(), s.email.clone()))
}

/// The sync's thread: one order at a time, until the window closes.
fn work(mut cloud: Cloud, orders: &Receiver<Order>, news: &Sender<News>, cancel: &AtomicBool) {
    for order in orders {
        let answer = match order {
            Order::SignIn => cloud
                .sign_in(|url| open::that_detached(url), cancel)
                .map(|()| account(&cloud).map_or(News::Out, |(u, e)| News::In(u, e))),
            Order::SignOut => {
                cloud.sign_out();
                Ok(News::Out)
            }
            Order::Fetch => cloud.rows().map(News::Rows),
            Order::Send(pushes) => send(&mut cloud, pushes, news),
        };
        if news.send(answer.unwrap_or_else(News::Failed)).is_err() {
            return;
        }
        if let Some(image) = cloud.picture() {
            let _ = news.send(News::Picture(image));
        }
    }
}

fn send(cloud: &mut Cloud, pushes: Vec<Push>, news: &Sender<News>) -> Result<News, Error> {
    let (mut sent, mut all) = (Vec::new(), true);
    for push in pushes {
        match cloud.push(&push) {
            Ok(true) => sent.push(push),
            Ok(false) => all = false,
            Err(e) => {
                let _ = news.send(News::Sent(sent, true));
                return Err(e);
            }
        }
    }
    Ok(News::Sent(sent, all))
}

/// The presets in `dir`, and the banks that have no file. A bank that does not read stops the
/// sync: taken for empty, it would be deleted everywhere.
fn read_banks(dir: &Path) -> Result<(BTreeMap<Place, Preset>, Vec<u8>), String> {
    let (mut all, mut gone) = (BTreeMap::new(), Vec::new());
    for b in 0..BANKS as u8 {
        let bank = Bank::read(dir, b.into())
            .map_err(|e| format!("Could not read {}: {e}", bank_file(b.into())))?;
        let Some(bank) = bank else {
            gone.push(b);
            continue;
        };
        let slots = bank.slots.into_iter().take(SLOTS).enumerate();
        all.extend(slots.filter_map(|(s, p)| Some(((b, s as u8), p?))));
    }
    Ok((all, gone))
}

/// Before the first sync: the banks as they were, in a folder of their own.
fn back_up(dir: &Path) -> std::io::Result<()> {
    let to = dir.join("Before sync");
    for b in 0..BANKS {
        let from = dir.join(bank_file(b));
        if from.exists() {
            std::fs::create_dir_all(&to)?;
            std::fs::copy(&from, to.join(bank_file(b)))?;
        }
    }
    Ok(())
}

fn times(dir: &Path) -> Vec<Option<SystemTime>> {
    let time = |b| {
        std::fs::metadata(dir.join(bank_file(b)))
            .ok()?
            .modified()
            .ok()
    };
    (0..BANKS).map(time).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(name: &str) -> Preset {
        serde_json::from_value(serde_json::json!({
            "version": 1, "name": name, "grid": "g1;1;io;-"
        }))
        .unwrap()
    }

    #[test]
    fn files_follow_the_cloud_and_a_lost_or_broken_bank_deletes_nothing() {
        let root = std::env::temp_dir().join(format!("oxidize-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("Presets");
        Bank::set_slot(&dir, 0, 0, Some(preset("Mine"))).unwrap();
        let mut sync = Sync::new(dir.clone(), root.join("session.json"));
        sync.account = Some(("u1".into(), "player@example.com".into()));
        let row = |rev| Row {
            id: "p1".into(),
            bank: 1,
            slot: 2,
            content: serde_json::to_value(preset("Theirs")).unwrap(),
            deleted: false,
            rev,
        };
        assert_eq!(sync.receive(vec![row(1)]), Ok(vec![(1, 2)]));
        let name = |b: usize, s: usize| Some(Bank::load(&dir, b).slots[s].clone()?.name);
        assert_eq!(name(1, 2).as_deref(), Some("Theirs"));
        assert_eq!(name(0, 0).as_deref(), Some("Mine"));
        assert!(dir.join("Before sync/bank-a.json").exists());

        std::fs::remove_file(dir.join("bank-b.json")).unwrap();
        assert_eq!(sync.receive(vec![row(1)]), Ok(vec![(1, 2)]));
        assert_eq!(name(1, 2).as_deref(), Some("Theirs"), "back from the cloud");

        std::fs::write(dir.join("bank-b.json"), "{broken").unwrap();
        assert!(sync.receive(vec![row(1)]).is_err());
        assert!(dir.join("bank-b.json").exists());

        sync.account = Some(("u2".into(), "other@example.com".into()));
        assert!(
            sync.receive(vec![])
                .unwrap_err()
                .contains("another account")
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
