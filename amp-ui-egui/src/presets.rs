//! Presets in the window: one strip in the bottom bar (previous and next preset, the name that
//! opens the browser, Save, the eight scenes) and the settings dialog. The same in the app and
//! the plugin; the sound goes through [`Host`], the files through [`amp_ui::preset::Bank`].
//!
//! The preset in use is a working copy that follows the sound: knob moves are written into the
//! current scene every frame, so scenes keep their edits while you switch between them and one
//! Save stores the preset with all of them. The name turns amber when the copy differs from the
//! file.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use amp_ir::update::Updates;
use amp_ui::preset::{BANKS, Bank, Preset, SCENES, SLOTS, Snapshot, bank_name};
use amp_ui::{BlockKind, Host};
use egui::{Align2, Context, Key, Modifiers, Order, RichText, Sense, Ui, pos2, vec2};

use crate::bar::{BUTTON, Icon, icon_button};
use crate::theme::{ACCENT, BLACK, DIM, GREY, WHITE};

const NOTE_TIME: Duration = Duration::from_secs(4);
const UNDO_TIME: Duration = Duration::from_secs(6);
/// After a preset or scene is applied a host may still echo old values: the working copy waits
/// until the sound shows what was applied, or this long.
const SETTLE: Duration = Duration::from_secs(1);

/// What a slot's menu asks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Save,
    Paste,
    Clear,
    /// An empty slot, clicked once: it offers a new preset.
    New,
}

/// Edits thrown away by loading another preset, kept for [`UNDO_TIME`].
struct Undo {
    at: Instant,
    loc: Option<(usize, usize)>,
    work: Preset,
    scene: usize,
}

/// What the presets remember between frames.
pub struct PresetBar {
    dir: PathBuf,
    /// The bank the browser shows, and its presets.
    view: usize,
    slots: Bank,
    /// The slot the sound came from, the file as loaded, and the working copy.
    loaded: Option<(usize, usize)>,
    saved: Option<Preset>,
    work: Option<Preset>,
    /// The slot exactly as this window last read or wrote it: see [`PresetBar::stale`].
    on_disk: Option<Preset>,
    scene: usize,
    /// The sound when an empty scene was chosen: the scene exists once the sound differs.
    baseline: Option<Snapshot>,
    /// The sound just applied and how long to wait for the host to show it: a host may echo
    /// parameters late, and the working copy must not take the old values for edits.
    expect: Option<(Snapshot, Instant)>,
    /// Compare with the sound as it settled, not with the file: a file from an older version may
    /// lack values the sound has, and would show as edited right after it was loaded.
    rebase: bool,
    open: bool,
    /// Opened by Save with no slot: the next slot clicked gets the sound.
    choose: bool,
    confirm: Option<(usize, usize, Act)>,
    /// The slot a new preset waits for, until the edits in use are saved or discarded.
    new_at: Option<(usize, usize)>,
    rename_slot: Option<(usize, usize, String)>,
    rename_now: Option<String>,
    clip: Option<Preset>,
    scene_clip: Option<Snapshot>,
    undo: Option<Undo>,
    note: Option<(String, Instant)>,
    reveal: bool,
}

/// A sound without cabinet names, which a scene never recalls.
fn stripped(s: &Snapshot) -> Snapshot {
    let mut s = s.clone();
    s.blocks.iter_mut().for_each(|b| b.ir = None);
    s
}

/// A small framed line over the chain, beside one of the bars.
pub(crate) fn bubble(ui: &Ui, id: &str, pivot: Align2, at: egui::Pos2, add: impl FnOnce(&mut Ui)) {
    egui::Area::new(egui::Id::NULL.with(id))
        .order(Order::Foreground)
        .pivot(pivot)
        .fixed_pos(at)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style())
                .fill(BLACK)
                .stroke(egui::Stroke::new(1.0, GREY))
                .show(ui, |ui| ui.horizontal(add));
        });
}

fn label(bank: usize, slot: usize) -> String {
    format!("{}{}", bank_name(bank), slot + 1)
}

impl PresetBar {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            slots: Bank::load(&dir, 0),
            dir,
            view: 0,
            loaded: None,
            saved: None,
            work: None,
            on_disk: None,
            scene: 0,
            baseline: None,
            expect: None,
            rebase: false,
            open: false,
            choose: false,
            confirm: None,
            new_at: None,
            rename_slot: None,
            rename_now: None,
            clip: None,
            scene_clip: None,
            undo: None,
            note: None,
            reveal: false,
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now()));
    }

    fn expect(&mut self, sound: Option<Snapshot>) {
        self.expect = sound.map(|s| (s, Instant::now() + SETTLE));
    }

    fn dirty(&self) -> bool {
        match (&self.saved, &self.work) {
            (Some(saved), Some(work)) => !saved.same(work),
            _ => false,
        }
    }

    /// Follow the sound: write it into the current scene.
    fn sync(&mut self, host: &mut dyn Host) {
        let live = Snapshot::capture(host, true);
        let mut settled = true;
        if let Some((sound, until)) = &self.expect {
            settled = stripped(&live).same(sound);
            if !settled && Instant::now() < *until {
                return;
            }
            self.expect = None;
        }
        let grid = host.grid();
        let work = self.work.get_or_insert_with(|| Preset::capture(host, ""));
        if self.scene > 0 && !work.has_scene(self.scene) {
            // An empty scene starts as a copy of the sound it was chosen on.
            match &self.baseline {
                Some(b) if b.same(&live) => return,
                None => {
                    self.baseline = Some(live);
                    return;
                }
                _ => {}
            }
        }
        work.track(self.scene, &live, &grid);
        if std::mem::take(&mut self.rebase) && settled {
            self.saved = Some(work.clone());
        }
        self.baseline = None;
    }

    /// Put `work` on the sound, as the file `saved` says it was.
    fn enter(
        &mut self,
        loc: Option<(usize, usize)>,
        saved: Preset,
        work: Preset,
        scene: usize,
        host: &mut dyn Host,
    ) {
        work.apply(host);
        if scene > 0 {
            work.apply_scene(scene, host);
        }
        self.rebase = saved.same(&work);
        self.expect(work.scene_snapshot(scene));
        self.loaded = loc;
        self.on_disk = loc.map(|_| saved.clone());
        self.saved = loc.map(|_| saved);
        self.work = Some(work);
        self.scene = scene;
        self.baseline = None;
        if let Some((bank, _)) = loc.filter(|l| l.0 != self.view) {
            self.view = bank;
            self.slots = Bank::load(&self.dir, bank);
        }
    }

    /// Whether the sound in use is in no file.
    fn unsaved(&self) -> bool {
        self.dirty() || self.loaded.is_none()
    }

    /// Put a new preset, only In and Out, in an empty slot and load it.
    fn create(&mut self, bank: usize, slot: usize, host: &mut dyn Host) {
        self.close_browser();
        // Another instance, or saving the edits, may have taken the slot.
        if Bank::load(&self.dir, bank).slots[slot].is_some() {
            self.say(format!("{} is not empty any more", label(bank, slot)));
            return;
        }
        let new = Preset::empty(&format!("Preset {}", label(bank, slot)));
        if self.write(bank, slot, Some(new)) {
            self.load(bank, slot, host);
        }
    }

    /// Load the preset in a slot. Unsaved edits are kept for Undo.
    fn load(&mut self, bank: usize, slot: usize, host: &mut dyn Host) {
        let Some(p) = Bank::load(&self.dir, bank).slots[slot].clone() else {
            return;
        };
        if p.chain().is_none() {
            self.say(format!("{} needs a newer version", label(bank, slot)));
            return;
        }
        // A sound that was never saved is kept too.
        self.undo = match (self.unsaved(), &self.work) {
            (true, Some(work)) => Some(Undo {
                at: Instant::now(),
                loc: self.loaded,
                work: work.clone(),
                scene: self.scene,
            }),
            _ => None,
        };
        let files = p.files();
        self.enter(Some((bank, slot)), p.clone(), p, 0, host);
        // A file added since the last scan is not missing.
        let absent = |host: &dyn Host| {
            let gone = |(kind, name): &&(BlockKind, String)| !host.files(*kind).contains(name);
            files.iter().find(gone).cloned()
        };
        if let Some((kind, _)) = absent(host) {
            host.rescan_files(kind);
        }
        if let Some((kind, name)) = absent(host) {
            self.say(format!("{} missing: {name}", kind.display_name()));
        } else if host.grid().any_missing() {
            self.say("Some blocks need a newer version");
        }
    }

    fn undo(&mut self, host: &mut dyn Host) {
        let Some(u) = self.undo.take() else {
            return;
        };
        // A slot cleared or emptied meanwhile is not the sound's home any more.
        let file = u
            .loc
            .and_then(|(b, s)| Bank::load(&self.dir, b).slots[s].clone());
        let loc = u.loc.filter(|_| file.is_some());
        let saved = file.unwrap_or_else(|| u.work.clone());
        self.enter(loc, saved, u.work, u.scene, host);
    }

    /// The next (`1`) or previous (`-1`) preset that exists, across the banks.
    fn step(&mut self, direction: isize, host: &mut dyn Host) {
        let total = (BANKS * SLOTS) as isize;
        let (bank, slot) = self.loaded.unwrap_or((self.view, 0));
        let mut at = (bank * SLOTS + slot) as isize;
        if self.loaded.is_none() && direction > 0 {
            at -= 1;
        }
        for _ in 0..total {
            at = (at + direction).rem_euclid(total);
            let (b, s) = (at as usize / SLOTS, at as usize % SLOTS);
            if Bank::load(&self.dir, b).slots[s].is_some() {
                self.load(b, s, host);
                return;
            }
        }
    }

    fn write(&mut self, bank: usize, slot: usize, preset: Option<Preset>) -> bool {
        match Bank::set_slot(&self.dir, bank, slot, preset) {
            Ok(b) => {
                if bank == self.view {
                    self.slots = b;
                }
                true
            }
            Err(e) => {
                self.say(format!("Could not save: {e}"));
                false
            }
        }
    }

    /// Slots changed on disk by something else than this window (a sync). The sound stays; if its
    /// own slot changed it is a sound without a slot, so that SAVE does not undo the change.
    pub fn files_changed(&mut self, slots: &[(u8, u8)]) {
        if slots.is_empty() {
            return;
        }
        self.slots = Bank::load(&self.dir, self.view);
        if let Some((b, s)) = self
            .loaded
            .filter(|(b, s)| slots.contains(&(*b as u8, *s as u8)))
        {
            self.loaded = None;
            self.saved = None;
            self.say(format!("{} was changed elsewhere", label(b, s)));
        }
    }

    /// Store the working copy in a slot, which then is the one in use.
    fn save_to(&mut self, bank: usize, slot: usize, host: &mut dyn Host) {
        let mut p = self
            .work
            .clone()
            .unwrap_or_else(|| Preset::capture(host, ""));
        if p.name.trim().is_empty() {
            p.name = format!("Preset {}", label(bank, slot));
        }
        if self.write(bank, slot, Some(p.clone())) {
            self.loaded = Some((bank, slot));
            self.saved = Some(p.clone());
            self.on_disk = Some(p.clone());
            self.work = Some(p);
            self.undo = None;
        }
    }

    /// Whether the slot in use holds a preset this window has not seen: another window or a sync
    /// saved there since. An emptied slot does not count: an edit wins over a delete.
    fn stale(&self) -> bool {
        self.loaded.is_some_and(|(b, s)| {
            let now = Bank::load(&self.dir, b).slots[s].take();
            now.is_some() && now != self.on_disk
        })
    }

    fn save_clicked(&mut self, host: &mut dyn Host) {
        if let Some((b, s)) = self.loaded.filter(|_| self.stale()) {
            self.files_changed(&[(b as u8, s as u8)]);
        }
        match self.loaded {
            Some((b, s)) => self.save_to(b, s, host),
            None => {
                self.open = true;
                self.choose = true;
            }
        }
    }

    fn clear(&mut self, bank: usize, slot: usize) {
        if self.write(bank, slot, None) && self.loaded == Some((bank, slot)) {
            self.loaded = None;
            self.saved = None;
        }
    }

    fn rename(&mut self, loc: Option<(usize, usize)>, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some((b, s)) = loc {
            let mut p = Bank::load(&self.dir, b).slots[s].clone();
            if let Some(p) = p.as_mut() {
                p.name = name.clone();
            }
            if p.is_none() || !self.write(b, s, p) {
                return;
            }
        }
        if loc.is_none() || loc == self.loaded {
            for p in [&mut self.saved, &mut self.on_disk].into_iter().flatten() {
                p.name = name.clone();
            }
            if let Some(w) = self.work.as_mut() {
                w.name = name;
            }
        }
    }

    /// Choose scene `n`; a scene with a sound is recalled.
    fn recall_scene(&mut self, n: usize, host: &mut dyn Host) {
        let Some(work) = self.work.clone() else {
            return;
        };
        self.scene = n;
        if work.has_scene(n) {
            work.apply_scene(n, host);
            self.baseline = None;
            self.expect(work.scene_snapshot(n));
        } else {
            self.baseline = Some(Snapshot::capture(host, true));
            self.expect = None;
        }
        self.rebase = false;
    }

    fn scene_pads(&mut self, ui: &mut Ui, host: &mut dyn Host) {
        let mut act = None;
        for n in 0..SCENES {
            let has = self.work.as_ref().is_some_and(|w| w.has_scene(n));
            let color = if n == self.scene {
                ACCENT
            } else if has {
                WHITE
            } else {
                DIM
            };
            let pad = egui::Button::new(RichText::new((n + 1).to_string()).color(color))
                .min_size(vec2(BUTTON, BUTTON));
            let r = ui.add(pad);
            if r.clicked() {
                act = Some((n, 0));
            }
            r.context_menu(|ui| {
                if ui.button("Copy").clicked() {
                    act = Some((n, 1));
                    ui.close();
                }
                let paste = egui::Button::new("Paste");
                if ui.add_enabled(self.scene_clip.is_some(), paste).clicked() {
                    act = Some((n, 2));
                    ui.close();
                }
                if ui
                    .add_enabled(n > 0 && has, egui::Button::new("Reset"))
                    .clicked()
                {
                    act = Some((n, 3));
                    ui.close();
                }
            });
        }
        match act {
            Some((n, 0)) => self.recall_scene(n, host),
            Some((n, 1)) => {
                if n != self.scene {
                    self.recall_scene(n, host);
                }
                self.scene_clip = self.work.as_ref().and_then(|w| w.scene_snapshot(n));
            }
            Some((n, 2)) => {
                if let Some(clip) = self.scene_clip.clone() {
                    self.recall_scene(n, host);
                    clip.apply(host);
                    self.expect(Some(stripped(&clip)));
                }
            }
            Some((n, _)) => {
                if let Some(w) = self.work.as_mut() {
                    w.clear_scene(n);
                }
                if self.scene == n {
                    self.recall_scene(0, host);
                }
            }
            None => {}
        }
    }

    /// The strip at the right end of the bottom bar, in `ui`'s current (left to right) layout.
    /// Returns a folder the user asked to open.
    pub fn quick(&mut self, ui: &mut Ui, host: &mut dyn Host) -> Option<PathBuf> {
        self.sync(host);
        let was_open = self.open;
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save_clicked(host);
        }
        let dirty = self.dirty();
        // As wide as it was in the last frame, it ends at the window's margin.
        let id = ui.scope_id().with("preset strip");
        let room = ui.available_width();
        let last: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(room);
        ui.add_space((room - last).max(8.0));
        let left = ui.cursor().left();

        if icon_button(ui, Icon::Previous, "Previous preset", false).clicked() {
            self.step(-1, host);
        }
        let shown = match (self.loaded, self.work.as_ref()) {
            (Some((b, s)), Some(w)) => format!("{}  {}", label(b, s), w.name),
            _ => "Not saved".to_string(),
        };
        let name_rect = self.name_box(ui, &shown, dirty);
        if icon_button(ui, Icon::Next, "Next preset", false).clicked() {
            self.step(1, host);
        }
        let can_save = dirty || self.loaded.is_none();
        let save = ui.add_enabled_ui(can_save, |ui| {
            icon_button(ui, Icon::Save, "Save the preset (Ctrl/Cmd+S)", dirty)
        });
        if save.inner.clicked() {
            self.save_clicked(host);
        }
        ui.add_space(10.0);
        ui.label(RichText::new("SCENE").small().color(GREY));
        self.scene_pads(ui, host);
        let width = ui.min_rect().right() - left;
        ui.data_mut(|d| d.insert_temp(id, width));
        self.show_note(ui, name_rect);
        self.undo_note(ui, name_rect, host);
        self.browser(ui.ctx(), name_rect, was_open, host);
        if std::mem::take(&mut self.reveal) {
            return Some(self.dir.clone());
        }
        None
    }

    /// The name box: a button that opens the browser, a text field while it is renamed.
    fn name_box(&mut self, ui: &mut Ui, shown: &str, dirty: bool) -> egui::Rect {
        if let Some(text) = self.rename_now.as_mut() {
            let edit = ui.add(
                egui::TextEdit::singleline(text)
                    .desired_width(220.0)
                    .min_size(vec2(0.0, BUTTON))
                    .align(Align2::LEFT_CENTER)
                    .char_limit(24),
            );
            if !edit.has_focus() && !edit.lost_focus() {
                edit.request_focus();
            }
            if edit.lost_focus() {
                let cancel = ui.input(|i| i.key_pressed(Key::Escape));
                let text = std::mem::take(text);
                self.rename_now = None;
                if !cancel {
                    let loc = self.loaded;
                    self.rename(loc, &text);
                }
            }
            return edit.rect;
        }
        let color = if dirty { ACCENT } else { WHITE };
        let text = format!("{shown}{}", if dirty { "  \u{2022}" } else { "" });
        let r = ui
            .add(egui::Button::new(RichText::new(text).color(color)).min_size(vec2(220.0, BUTTON)));
        if r.double_clicked() {
            self.close_browser();
            self.rename_now = Some(
                self.work
                    .as_ref()
                    .map_or_else(String::new, |w| w.name.clone()),
            );
        } else if r.clicked() {
            if self.open {
                self.close_browser();
            } else {
                self.open = true;
                self.slots = Bank::load(&self.dir, self.view);
            }
        }
        r.rect
    }

    fn undo_note(&mut self, ui: &mut Ui, name_rect: egui::Rect, host: &mut dyn Host) {
        let Some(u) = &self.undo else {
            return;
        };
        if u.at.elapsed() > UNDO_TIME {
            self.undo = None;
            return;
        }
        let text = match u.loc {
            Some((b, s)) => format!("{} {}: changes discarded", label(b, s), u.work.name),
            None => "Unsaved sound discarded".to_string(),
        };
        let mut undo = false;
        let at = pos2(name_rect.right(), name_rect.top() - 6.0);
        bubble(ui, "undo", Align2::RIGHT_BOTTOM, at, |ui| {
            ui.label(RichText::new(text).small().color(WHITE));
            undo = ui.button(RichText::new("Undo").color(ACCENT)).clicked();
        });
        if undo {
            self.undo(host);
        }
        // The note disappears by itself: wake up to see it go.
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    /// Beside [`PresetBar::undo_note`], over the bar: the bar itself has no room left.
    fn show_note(&mut self, ui: &mut Ui, name_rect: egui::Rect) {
        let Some((text, since)) = &self.note else {
            return;
        };
        if since.elapsed() > NOTE_TIME {
            self.note = None;
            return;
        }
        let at = pos2(name_rect.right() + 8.0, name_rect.top() - 6.0);
        bubble(ui, "note", Align2::LEFT_BOTTOM, at, |ui| {
            ui.label(RichText::new(text).small().color(ACCENT));
        });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    /// The browser above the name box.
    fn browser(&mut self, ctx: &Context, anchor: egui::Rect, was_open: bool, host: &mut dyn Host) {
        if !self.open {
            return;
        }
        let editing = self.rename_slot.is_some();
        if !editing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close_browser();
            return;
        }
        let mut pick: Option<(usize, Slot)> = None;
        let mut bank_pick = None;
        let mut confirm_answer = None;
        let area = egui::Area::new(egui::Id::NULL.with("browser"))
            .order(Order::Foreground)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(pos2(anchor.right(), anchor.top() - 6.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(BLACK)
                    .stroke(egui::Stroke::new(1.5, WHITE))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(520.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("BANK").small().color(GREY));
                            for b in 0..BANKS {
                                let color = if b == self.view { ACCENT } else { WHITE };
                                if ui
                                    .button(RichText::new(bank_name(b)).color(color))
                                    .clicked()
                                {
                                    bank_pick = Some(b);
                                }
                            }
                            if self.choose {
                                ui.label(
                                    RichText::new("Choose a slot for this sound")
                                        .small()
                                        .color(ACCENT),
                                );
                            }
                        });
                        ui.add_space(8.0);
                        egui::Grid::new("browser-slots")
                            .spacing([8.0, 8.0])
                            .show(ui, |ui| {
                                for slot in 0..SLOTS {
                                    self.cell(ui, slot, &mut pick, &mut confirm_answer);
                                    if slot % 4 == 3 {
                                        ui.end_row();
                                    }
                                }
                            });
                        ui.add_space(8.0);
                        if let Some(at) = self.new_at.filter(|_| !self.choose) {
                            self.ask_first(ui, at, host);
                            return;
                        }
                        let folder = egui::Label::new(
                            RichText::new("Open presets folder").small().color(GREY),
                        )
                        .sense(Sense::click());
                        if ui.add(folder).clicked() {
                            self.reveal = true;
                        }
                    });
            });
        if let Some(b) = bank_pick {
            self.view = b;
            self.slots = Bank::load(&self.dir, b);
            self.confirm = None;
            self.rename_slot = None;
        }
        if let Some(yes) = confirm_answer {
            if let (true, Some((b, s, act))) = (yes, self.confirm) {
                self.do_act(b, s, act, host);
            }
            self.confirm = None;
        }
        if let Some((slot, what)) = pick {
            self.slot_action(slot, what, host);
        }
        // A click outside closes the browser (menus and the name box are not "outside"), but not
        // the quick click on SAVE that opened it in this same frame.
        let rect = area.response.rect;
        if let Some(p) = ctx
            .input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()))
            .flatten()
            && was_open
            && !rect.contains(p)
            && !anchor.contains(p)
            && ctx
                .layer_id_at(p)
                .is_none_or(|l| l.order != Order::Foreground)
        {
            self.close_browser();
        }
    }

    /// Before a new preset takes the place of unsaved edits: save them, discard them or stay.
    fn ask_first(&mut self, ui: &mut Ui, (bank, slot): (usize, usize), host: &mut dyn Host) {
        ui.horizontal(|ui| {
            let what = match (self.loaded, &self.work) {
                (Some((b, s)), Some(w)) => format!("Save changes to {} {}?", label(b, s), w.name),
                _ => "Save the current sound?".to_string(),
            };
            ui.label(RichText::new(what).small().color(ACCENT));
            if ui.small_button("Save").clicked() {
                // With no slot of its own, the sound gets the next one clicked.
                self.save_clicked(host);
                if !self.unsaved() {
                    self.create(bank, slot, host);
                }
            }
            if ui.small_button("Discard").clicked() {
                self.create(bank, slot, host);
            }
            if ui.small_button("Cancel").clicked() {
                self.new_at = None;
            }
        });
    }

    fn close_browser(&mut self) {
        self.new_at = None;
        self.open = false;
        self.confirm = None;
        self.rename_slot = None;
        self.choose = false;
    }

    /// One slot of the browser.
    fn cell(
        &mut self,
        ui: &mut Ui,
        slot: usize,
        pick: &mut Option<(usize, Slot)>,
        answer: &mut Option<bool>,
    ) {
        let size = vec2(122.0, 44.0);
        let tag = label(self.view, slot);
        let here = self.loaded == Some((self.view, slot));
        let preset = self.slots.slots[slot].clone();
        let offer_new = self.confirm == Some((self.view, slot, Act::New));
        if let Some((b, s, act)) = self.confirm
            && (b, s) == (self.view, slot)
            && !offer_new
        {
            ui.allocate_ui(size, |ui| {
                let verb = if act == Act::Clear {
                    "Clear"
                } else {
                    "Replace"
                };
                ui.label(
                    RichText::new(format!("{verb} {tag}?"))
                        .small()
                        .color(ACCENT),
                );
                ui.horizontal(|ui| {
                    if ui.small_button("Yes").clicked() {
                        *answer = Some(true);
                    }
                    if ui.small_button("No").clicked() {
                        *answer = Some(false);
                    }
                });
            });
            return;
        }
        if let Some((b, s, text)) = self.rename_slot.as_mut()
            && (*b, *s) == (self.view, slot)
        {
            let edit = ui.add_sized(size, egui::TextEdit::singleline(text).char_limit(24));
            if !edit.has_focus() && !edit.lost_focus() {
                edit.request_focus();
            }
            if edit.lost_focus() {
                let cancel = ui.input(|i| i.key_pressed(Key::Escape));
                let text = std::mem::take(text);
                self.rename_slot = None;
                if !cancel {
                    self.rename(Some((self.view, slot)), &text);
                }
            }
            return;
        }
        let (text, color) = match &preset {
            Some(p) => (
                format!("{tag}\n{}", p.name),
                if here { ACCENT } else { WHITE },
            ),
            None if offer_new || self.new_at == Some((self.view, slot)) => {
                (format!("{tag}\nNew"), ACCENT)
            }
            None => (tag.clone(), DIM),
        };
        let main = egui::Button::new(RichText::new(text).color(color)).min_size(size);
        let r = ui.add(main).on_hover_text(if preset.is_some() {
            "Right-click for more"
        } else if self.choose {
            "Save the sound here"
        } else {
            "New preset (right-click for more)"
        });
        if r.clicked() {
            if offer_new {
                *answer = Some(true);
            } else {
                let what = match (self.choose, &preset) {
                    (true, _) => Slot::Save,
                    (false, Some(_)) => Slot::Open,
                    (false, None) => Slot::New,
                };
                *pick = Some((slot, what));
            }
        }
        r.context_menu(|ui| {
            let filled = preset.is_some();
            let mut item = |ui: &mut Ui, text: &str, on: bool, what: Slot| {
                if ui.add_enabled(on, egui::Button::new(text)).clicked() {
                    *pick = Some((slot, what));
                    ui.close();
                }
            };
            item(ui, "Save current sound here", true, Slot::Save);
            item(ui, "Rename", filled, Slot::Rename);
            item(ui, "Copy", filled, Slot::Copy);
            item(ui, "Paste", self.clip.is_some(), Slot::Paste);
            item(ui, "Clear", filled, Slot::Clear);
        });
    }

    fn slot_action(&mut self, slot: usize, what: Slot, host: &mut dyn Host) {
        let bank = self.view;
        // Another instance may have written the bank since it was shown.
        self.slots = Bank::load(&self.dir, bank);
        let filled = self.slots.slots[slot].is_some();
        match what {
            Slot::Open => {
                self.load(bank, slot, host);
                self.close_browser();
            }
            Slot::New if filled => {}
            Slot::New => {
                self.new_at = None;
                self.confirm = Some((bank, slot, Act::New));
            }
            Slot::Save | Slot::Paste if filled => {
                let act = if what == Slot::Save {
                    Act::Save
                } else {
                    Act::Paste
                };
                self.confirm = Some((bank, slot, act));
            }
            Slot::Save => self.do_act(bank, slot, Act::Save, host),
            Slot::Paste => self.do_act(bank, slot, Act::Paste, host),
            Slot::Clear => self.confirm = Some((bank, slot, Act::Clear)),
            Slot::Rename => {
                let name = self.slots.slots[slot]
                    .as_ref()
                    .map_or_else(String::new, |p| p.name.clone());
                self.rename_slot = Some((bank, slot, name));
            }
            Slot::Copy => self.clip = self.slots.slots[slot].clone(),
        }
    }

    fn do_act(&mut self, bank: usize, slot: usize, act: Act, host: &mut dyn Host) {
        match act {
            Act::Save => {
                let new_at = self.new_at;
                self.save_to(bank, slot, host);
                self.close_browser();
                if let Some((b, s)) = new_at.filter(|_| !self.unsaved()) {
                    self.create(b, s, host);
                }
            }
            Act::Paste => {
                let clip = self.clip.clone();
                if self.write(bank, slot, clip) && self.loaded == Some((bank, slot)) {
                    // The file is another preset now: the sound in use is not saved anywhere.
                    self.loaded = None;
                    self.saved = None;
                }
            }
            Act::Clear => self.clear(bank, slot),
            Act::New if self.unsaved() => self.new_at = Some((bank, slot)),
            Act::New => self.create(bank, slot, host),
        }
        self.choose = false;
    }
}

/// What was asked of a slot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Open,
    New,
    Save,
    Rename,
    Copy,
    Paste,
    Clear,
}

/// What the Oversampling choice in the settings does, for the player.
pub const OVERSAMPLING_HINT: &str = "Lower: less CPU, but high notes with a lot of gain can sound \
     harsh. Higher: cleaner, about twice the CPU. Hybrid: near 192 kHz for less CPU.";

/// What the Speaker load switch in the settings is for.
pub const SPEAKER_LOAD_HINT: &str = "Leave it on: the power amp then reacts to the speaker. Off \
     only when a real cabinet follows the amp. Saved with the preset.";

/// The settings dialog: a modal with the audio options, which `content` draws, and the check for
/// updates.
#[derive(Default)]
pub struct Dialog {
    pub open: bool,
    updates: Updates,
}

impl Dialog {
    /// What the settings button says when a newer version is out.
    pub fn news(&self) -> Option<String> {
        let release = self.updates.available()?;
        Some(format!("Version {} is out", release.version()))
    }

    /// Call at every frame, open or not: it also keeps the daily check for updates going.
    pub fn show(&mut self, ctx: &Context, content: impl FnOnce(&mut Ui)) {
        self.updates.poll();
        if !self.open {
            return;
        }
        let frame = egui::Frame::popup(&ctx.global_style())
            .fill(BLACK)
            .stroke(egui::Stroke::new(1.5, WHITE))
            .inner_margin(16.0);
        let response = egui::Modal::new(egui::Id::NULL.with("settings"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(880.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Settings").color(ACCENT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.open = false;
                        }
                    });
                });
                ui.separator();
                ui.add_space(6.0);
                content(ui);
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(6.0);
                version(ui, &mut self.updates);
            });
        if response.should_close() {
            self.open = false;
        }
    }
}

/// The settings' last lines: this version, the daily check, and the newer version if it is out.
fn version(ui: &mut Ui, updates: &mut Updates) {
    let (mut check, mut betas) = updates.choices();
    ui.horizontal(|ui| {
        let version = format!("VERSION {}", amp_ir::update::VERSION);
        ui.label(RichText::new(version).small().color(GREY));
        ui.add_space(12.0);
        let mut changed = ui
            .checkbox(&mut check, "Check for updates once a day")
            .changed();
        ui.add_enabled_ui(check, |ui| {
            changed |= ui.checkbox(&mut betas, "Include test versions").changed();
        });
        if changed {
            updates.set_choices((check, betas));
        }
    });
    let Some(release) = updates.available() else {
        return;
    };
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(format!("Version {} is out", release.version()));
        let download = ui
            .button(RichText::new("Download").color(ACCENT))
            .on_hover_text("Opens the download page in your browser");
        if download.clicked() {
            amp_ir::reveal(amp_ir::update::DOWNLOADS);
        }
    });
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .max_height(120.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.label(RichText::new(release.notes()).small().color(GREY));
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use amp_core::Archetype;
    use amp_ui::{Binding, Grid};
    use std::collections::HashMap;

    #[derive(Default)]
    struct Mock {
        values: HashMap<Binding, f32>,
        grid: Grid,
    }

    impl Host for Mock {
        fn value(&self, b: Binding) -> f32 {
            let set = self.values.get(&b).copied();
            set.unwrap_or_else(|| b.default_travel())
        }
        fn default_value(&self, b: Binding) -> f32 {
            b.default_travel()
        }
        fn begin(&mut self, _: Binding) {}
        fn set(&mut self, b: Binding, value: f32) {
            self.values.insert(b, value);
        }
        fn end(&mut self, _: Binding) {}
        fn archetype(&self) -> Archetype {
            Archetype::default()
        }
        fn set_archetype(&mut self, _: Archetype) {}
        fn grid(&self) -> Grid {
            self.grid
        }
        fn set_grid(&mut self, grid: Grid) {
            self.grid = grid;
        }
        fn files(&self, _: BlockKind) -> &[String] {
            &[]
        }
        fn file(&self, _: BlockKind) -> String {
            String::new()
        }
        fn select_file(&mut self, _: BlockKind, _: &str) {}
        fn rescan_files(&mut self, _: BlockKind) {}
        fn open_folder(&self, _: BlockKind) {}
        fn file_status(&self, _: BlockKind) -> String {
            String::new()
        }
    }

    #[test]
    fn a_new_preset_never_loses_the_sound_in_use() {
        let dir = std::env::temp_dir().join(format!("oxidize-new-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut host = Mock::default();
        let mut bar = PresetBar::new(dir.clone());
        let bare = Preset::empty("").grid;
        bar.sync(&mut host);

        // A sound in no slot: it asks, and Save lets the player choose one first.
        bar.do_act(0, 1, Act::New, &mut host);
        assert_eq!(bar.new_at, Some((0, 1)));
        assert_ne!(host.grid.encode(), bare);
        bar.save_clicked(&mut host);
        assert!(bar.choose && bar.unsaved());
        bar.slot_action(0, Slot::Save, &mut host);
        assert_eq!(bar.loaded, Some((0, 1)));
        assert_eq!(host.grid.encode(), bare);
        let bank = Bank::load(&dir, 0);
        assert_ne!(bank.slots[0].as_ref().unwrap().grid, bare);
        assert_eq!(bank.slots[1].as_ref().unwrap().grid, bare);

        // Just loaded, it is not edited: the next one does not ask.
        bar.sync(&mut host);
        assert!(!bar.unsaved());
        bar.do_act(0, 2, Act::New, &mut host);
        assert_eq!((bar.loaded, bar.new_at), (Some((0, 2)), None));

        // Edited: it asks, and a discarded edit can be undone.
        bar.sync(&mut host);
        host.set(Binding::OutEqLevel, 1.0);
        bar.sync(&mut host);
        bar.do_act(0, 3, Act::New, &mut host);
        assert_eq!((bar.loaded, bar.new_at), (Some((0, 2)), Some((0, 3))));
        bar.create(0, 3, &mut host);
        assert_eq!(host.value(Binding::OutEqLevel), 0.5);
        bar.undo(&mut host);
        assert_eq!(host.value(Binding::OutEqLevel), 1.0);

        // A slot filled meanwhile is left alone.
        bar.create(0, 0, &mut host);
        assert_ne!(Bank::load(&dir, 0).slots[0].as_ref().unwrap().grid, bare);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_notices_a_slot_changed_elsewhere() {
        let dir = std::env::temp_dir().join(format!("oxidize-stale-{}", std::process::id()));
        let preset = |name: &str| -> Preset {
            serde_json::from_value(serde_json::json!({
                "version": 2, "name": name, "grid": "g1;1;io;-", "globals": {"gate_threshold": 0.7}
            }))
            .unwrap()
        };
        let mut bar = PresetBar::new(dir.clone());
        assert!(bar.write(0, 1, Some(preset("Mine"))));
        (bar.loaded, bar.on_disk) = (Some((0, 1)), Some(preset("Mine")));
        assert!(!bar.stale());
        bar.rename(Some((0, 1)), "Renamed here");
        assert!(!bar.stale());
        Bank::set_slot(&dir, 0, 2, Some(preset("Another slot"))).unwrap();
        assert!(!bar.stale());
        Bank::set_slot(&dir, 0, 1, Some(preset("Theirs"))).unwrap();
        assert!(bar.stale());
        Bank::set_slot(&dir, 0, 1, None).unwrap();
        assert!(!bar.stale(), "an edit wins over a delete");
        let _ = std::fs::remove_dir_all(dir);
    }
}
