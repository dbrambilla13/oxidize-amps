//! How many people play, and when: one anonymous request per hour of use, only after a yes.
//!
//! No identifier exists. The request says how many days have passed since this computer was last
//! counted, and that is enough to count distinct computers over any period (`docs/DESIGN.md`,
//! "Usage count"). The answer and the last counted hour stay in one file, shared by the plugin
//! and the app.

use std::path::PathBuf;
use std::process::Child;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::update::{RETRY, curl, now};

/// Leads to the database through `site/vercel.json`, so that it can move.
const URL: &str = "https://oxidizeamps.app/usage";
/// Public by design: it only lets a request reach the one function open to everyone.
const KEY: &str = "apikey: sb_publishable_HxuEYsZseYBZpQ9kHKNegg_rhTYRXcp";
/// What is sent and to whom.
pub const PRIVACY: &str = "https://oxidizeamps.app/privacy.html";

/// What the file keeps.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
struct Saved {
    /// The player's answer, `None` until they give one.
    share: Option<bool>,
    /// The last hour counted, in hours since 1970.
    last: Option<u64>,
}

impl Saved {
    fn file() -> PathBuf {
        crate::preset_dir().with_file_name("usage.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> std::io::Result<()> {
        let file = Self::file();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, serde_json::to_string_pretty(self)?)
    }

    fn due(&self, hour: u64) -> bool {
        self.share == Some(true) && self.last != Some(hour)
    }

    /// What is sent at `hour`: the days since the last time, `null` the first time.
    fn body(&self, hour: u64) -> String {
        let gap = self.last.map(|last| (hour / 24).saturating_sub(last / 24));
        serde_json::json!({ "gap_days": gap }).to_string()
    }
}

struct Request {
    child: Child,
    hour: u64,
    /// The last hour counted before this one, to put back if the request fails.
    before: Option<u64>,
}

/// The hourly count. Nothing is read or sent before the first [`Self::poll`].
#[derive(Default)]
pub struct Usage {
    saved: Option<Saved>,
    request: Option<Request>,
    asked: Option<Instant>,
}

impl Usage {
    /// Call at every frame of the window: counts this hour if it is due.
    pub fn poll(&mut self) {
        if let Some(request) = &mut self.request {
            let sent = match request.child.try_wait() {
                Ok(None) => return,
                Ok(Some(status)) => status.success(),
                Err(_) => false,
            };
            let (hour, before) = (request.hour, request.before);
            self.request = None;
            if !sent {
                self.put_back(hour, before);
            }
            return;
        }
        let hour = now() / 3600;
        if !self.due(hour) {
            return;
        }
        // Another window may have counted this hour, or changed the answer.
        let mut saved = Saved::load();
        self.saved = Some(saved.clone());
        if !self.due(hour) {
            return;
        }
        self.asked = Some(Instant::now());
        let body = saved.body(hour);
        // Written first, so that two windows, or one closed at once, never count twice. If it
        // cannot be written nothing is sent: every window would count as a new player.
        let before = saved.last.replace(hour);
        if saved.save().is_err() {
            return;
        }
        self.saved = Some(saved);
        match curl()
            .args(["-H", KEY, "-H", "Content-Type: application/json", "-d"])
            .args([&body, URL])
            .spawn()
        {
            Ok(child) => {
                self.request = Some(Request {
                    child,
                    hour,
                    before,
                });
            }
            Err(_) => self.put_back(hour, before),
        }
    }

    fn due(&self, hour: u64) -> bool {
        self.saved.as_ref().is_none_or(|s| s.due(hour))
            && self.asked.is_none_or(|at| at.elapsed() >= RETRY)
    }

    fn put_back(&mut self, hour: u64, before: Option<u64>) {
        self.edit(|saved| {
            if saved.last == Some(hour) {
                saved.last = before;
            }
        });
    }

    /// Whether the player still has to be asked.
    pub fn unanswered(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| s.share.is_none())
    }

    pub fn share(&self) -> bool {
        self.saved.as_ref().is_some_and(|s| s.share == Some(true))
    }

    pub fn set_share(&mut self, share: bool) {
        self.edit(|saved| saved.share = Some(share));
    }

    /// Change the file as it is now: another window may have written it.
    fn edit(&mut self, change: impl FnOnce(&mut Saved)) {
        let mut saved = Saved::load();
        change(&mut saved);
        let _ = saved.save();
        self.saved = Some(saved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_only_after_a_yes_and_once_an_hour() {
        let mut saved = Saved::default();
        assert!(!saved.due(100));
        saved.share = Some(false);
        assert!(!saved.due(100));
        saved.share = Some(true);
        assert!(saved.due(100));
        saved.last = Some(100);
        assert!(!saved.due(100));
        assert!(saved.due(101));
    }

    #[test]
    fn says_only_the_days_since_the_last_time() {
        let mut saved = Saved::default();
        assert_eq!(saved.body(240), r#"{"gap_days":null}"#);
        saved.last = Some(239);
        assert_eq!(saved.body(240), r#"{"gap_days":1}"#);
        assert_eq!(saved.body(239), r#"{"gap_days":0}"#);
        assert_eq!(saved.body(24 * 40), r#"{"gap_days":31}"#);
        // The computer's clock went back.
        assert_eq!(saved.body(1), r#"{"gap_days":0}"#);
    }
}
