//! When the licence notice is due: once a week per user, whatever the number of windows. The
//! plugin and the app share one file with the time it was last shown, next to the presets.

use std::path::Path;

const WEEK: u64 = 7 * 24 * 60 * 60;

/// Whether to show the notice in the window just opened. If so, the week starts now.
pub fn notice_due() -> bool {
    let file = crate::preset_dir().with_file_name("licence-notice.txt");
    due(&file, crate::update::now())
}

fn due(file: &Path, now: u64) -> bool {
    let shown = std::fs::read_to_string(file)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    // `abs_diff`: a date in the future (the clock was wrong) must not silence it for good.
    if shown.is_some_and(|at| now.abs_diff(at) < WEEK) {
        return false;
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, now.to_string());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_a_week_for_all_windows() {
        let dir = std::env::temp_dir().join(format!("oxidize-licence-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("licence-notice.txt");
        let start = 100 * WEEK;
        assert!(due(&file, start));
        assert!(!due(&file, start));
        assert!(!due(&file, start + WEEK - 1));
        assert!(due(&file, start + WEEK));
        assert!(!due(&file, start + WEEK + 1));
        // The clock goes back a long way, then the file is damaged.
        assert!(due(&file, start - 10 * WEEK));
        std::fs::write(&file, "?").unwrap();
        assert!(due(&file, start));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
