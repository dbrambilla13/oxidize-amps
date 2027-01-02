//! Whether a newer version is out: the plugin and the app ask the website once a day.
//!
//! The system's own `curl` does the request, as a child process the window polls while it
//! draws. No thread of ours is left running when a host unloads the plugin, and no HTTP or TLS
//! crate enters the build. The answer and the player's two choices are in one file, shared by
//! the plugin and the app. Any failure (no network, no `curl`) is silent.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// This build's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Redirects to the list of releases (`site/vercel.json`), so that the list can move without
/// leaving behind the versions already installed.
const URL: &str = "https://oxidizeamps.app/releases.json";
/// Where to download any version, test versions included.
pub const DOWNLOADS: &str = "https://oxidizeamps.app/releases.html";
const DAY: u64 = 24 * 60 * 60;
/// How long to wait after a failed request.
pub(crate) const RETRY: Duration = Duration::from_secs(60 * 60);

/// A published version, with the names of GitHub's releases API.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Release {
    tag_name: String,
    prerelease: bool,
    /// Unused, but 0.5.0 shares the file and forgets the player's choices without it.
    html_url: String,
    body: Option<String>,
}

impl Release {
    pub fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }

    /// The notes as plain text, one line per paragraph or bullet.
    pub fn notes(&self) -> String {
        let mut out = String::new();
        for line in self.body.as_deref().unwrap_or_default().lines() {
            let line = line.trim().replace("**", "").replace('`', "");
            // The changelog wraps its lines: put them back together.
            let (gap, bullet, text) = match line.strip_prefix("- ") {
                Some(item) => ("\n", "• ", item),
                None if line.is_empty() || out.ends_with('\n') => ("\n", "", line.as_str()),
                None => (" ", "", line.as_str()),
            };
            out.extend([gap, bullet, text]);
        }
        out.trim().to_string()
    }
}

/// `0.5.0-beta.2` in an order that compares: a stable version comes after its pre-releases.
fn order(version: &str) -> Option<([u32; 3], bool, &str, u32)> {
    let (numbers, pre) = match version.split_once('-') {
        Some((numbers, pre)) => (numbers, Some(pre)),
        None => (version, None),
    };
    let numbers: Vec<u32> = numbers
        .split('.')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    let (name, n) = pre.map_or(("", "0"), |p| p.split_once('.').unwrap_or((p, "0")));
    Some((
        numbers.try_into().ok()?,
        pre.is_none(),
        name,
        n.parse().ok()?,
    ))
}

/// What the file keeps.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
struct Saved {
    check: bool,
    /// Also tell about test versions.
    betas: bool,
    /// When the website last answered, in seconds since 1970.
    checked: u64,
    stable: Option<Release>,
    beta: Option<Release>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            check: true,
            betas: false,
            checked: 0,
            stable: None,
            beta: None,
        }
    }
}

impl Saved {
    /// Next to the presets, like the tuner's custom tuning.
    fn file() -> PathBuf {
        crate::preset_dir().with_file_name("updates.json")
    }

    fn load() -> Self {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let file = Self::file();
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(file, json);
        }
    }

    /// Keep the newest version of each kind from the website's answer. False if it is not a
    /// list of releases.
    fn take(&mut self, answer: &str) -> bool {
        let Ok(list) = serde_json::from_str::<Vec<Release>>(answer) else {
            return false;
        };
        let newest = |prerelease| {
            list.iter()
                .filter(|r| r.prerelease == prerelease)
                .filter(|r| order(r.version()).is_some())
                .max_by_key(|r| order(r.version()))
                .cloned()
        };
        self.stable = newest(false);
        self.beta = newest(true);
        true
    }

    /// The version to offer to someone who has `current`.
    fn newer_than(&self, current: &str) -> Option<&Release> {
        let beta = self.beta.as_ref().filter(|_| self.betas);
        self.stable
            .iter()
            .chain(beta)
            .filter(|r| self.check && order(r.version()) > order(current))
            .max_by_key(|r| order(r.version()))
    }
}

/// The daily check. Nothing is read or asked before the first [`Self::poll`].
#[derive(Default)]
pub struct Updates {
    saved: Option<Saved>,
    request: Option<Child>,
    asked: Option<Instant>,
}

impl Updates {
    /// Call at every frame of the window: starts the check when it is due and takes its answer.
    pub fn poll(&mut self) {
        if let Some(child) = &mut self.request {
            let Ok(status) = child.try_wait() else {
                self.request = None;
                return;
            };
            let Some(status) = status else { return };
            self.request = None;
            let answer = std::fs::read_to_string(answer_file());
            let _ = std::fs::remove_file(answer_file());
            if let (true, Ok(answer)) = (status.success(), answer) {
                self.edit(|saved| {
                    if saved.take(&answer) {
                        saved.checked = now();
                    }
                });
            }
            return;
        }
        if !self.due() {
            return;
        }
        // Another window may have asked, or changed the choices, since this one read the file.
        self.saved = Some(Saved::load());
        if self.due() {
            self.asked = Some(Instant::now());
            self.request = curl()
                .args(["--max-filesize", "5000000", "-o"])
                .arg(answer_file())
                .arg(URL)
                .spawn()
                .ok();
        }
    }

    fn due(&self) -> bool {
        let Some(saved) = &self.saved else {
            return true;
        };
        saved.check
            && now().abs_diff(saved.checked) >= DAY
            && self.asked.is_none_or(|at| at.elapsed() >= RETRY)
    }

    /// The newer version to tell the player about, if there is one.
    pub fn available(&self) -> Option<&Release> {
        self.saved.as_ref()?.newer_than(VERSION)
    }

    /// Whether to check at all, and whether to tell about test versions too.
    pub fn choices(&self) -> (bool, bool) {
        self.saved
            .as_ref()
            .map_or((false, false), |s| (s.check, s.betas))
    }

    pub fn set_choices(&mut self, (check, betas): (bool, bool)) {
        self.edit(|saved| (saved.check, saved.betas) = (check, betas));
    }

    /// Change the file as it is now: another window may have written it.
    fn edit(&mut self, change: impl FnOnce(&mut Saved)) {
        let mut saved = Saved::load();
        change(&mut saved);
        saved.save();
        self.saved = Some(saved);
    }
}

impl Drop for Updates {
    fn drop(&mut self) {
        if let Some(child) = &mut self.request {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

/// `curl` writes here: a pipe would fill up and stop it while nobody reads.
fn answer_file() -> PathBuf {
    std::env::temp_dir().join(format!("oxidize-amps-releases-{}.json", std::process::id()))
}

/// The system's `curl`, silent, with what every request of ours shares.
pub(crate) fn curl() -> Command {
    // Full paths where the system has a fixed one, so nothing else called curl is run.
    let curl = if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from)
            .join("System32")
            .join("curl.exe")
    } else if cfg!(target_os = "macos") {
        PathBuf::from("/usr/bin/curl")
    } else {
        PathBuf::from("curl")
    };
    let mut command = Command::new(curl);
    command
        .args(["-q", "-sfL", "--proto", "=https", "--max-time", "20"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"[
        {"tag_name": "v0.6.0-beta.10", "prerelease": true, "html_url": "https://x/b10", "body": null},
        {"tag_name": "v0.6.0-beta.9", "prerelease": true, "html_url": "https://x/b9", "body": ""},
        {"tag_name": "v0.5.0", "prerelease": false, "html_url": "https://x/5",
         "body": "Intro,\r\nlong.\r\n\r\n- **New** `amp`,\r\n  loud\r\n- Fixes", "draft": false},
        {"tag_name": "nightly", "prerelease": false, "html_url": "https://x/n", "body": ""}
    ]"#;

    #[test]
    fn offers_the_newest_version_the_player_wants() {
        let mut saved = Saved::default();
        assert!(!saved.take("{\"message\": \"rate limit\"}"));
        assert!(saved.take(ANSWER));
        let offered = |s: &Saved, current| s.newer_than(current).map(|r| r.version().to_string());

        assert_eq!(offered(&saved, "0.4.0").as_deref(), Some("0.5.0"));
        assert_eq!(offered(&saved, "0.5.0-beta.2").as_deref(), Some("0.5.0"));
        assert_eq!(offered(&saved, "0.5.0"), None);
        assert_eq!(offered(&saved, "0.10.0"), None);

        saved.betas = true;
        let beta = Some("0.6.0-beta.10");
        assert_eq!(offered(&saved, "0.5.0").as_deref(), beta);
        assert_eq!(offered(&saved, "0.6.0-beta.9").as_deref(), beta);
        assert_eq!(offered(&saved, "0.6.0-beta.10"), None);
        assert_eq!(offered(&saved, "0.6.0"), None);

        saved.check = false;
        assert_eq!(offered(&saved, "0.4.0"), None);
    }

    #[test]
    fn notes_are_plain_text() {
        let mut saved = Saved::default();
        saved.take(ANSWER);
        let notes = saved.stable.map(|r| r.notes());
        assert_eq!(
            notes.as_deref(),
            Some("Intro, long.\n\n• New amp, loud\n• Fixes")
        );
    }

    #[test]
    fn this_builds_version_compares() {
        assert!(order(VERSION).is_some());
    }
}
