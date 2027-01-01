//! The small text files the window keeps (presets, settings, the tuner's tuning). In a browser,
//! which has no files, they are entries of the page's local storage under the same paths.

use std::io::Result;
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
pub use disk::{read, set_aside, write};
#[cfg(target_arch = "wasm32")]
pub use storage::{read, set_aside, write};

#[cfg(not(target_arch = "wasm32"))]
mod disk {
    use super::{Path, Result};
    use std::fs;

    pub fn read(path: &Path) -> Result<String> {
        fs::read_to_string(path)
    }

    /// Creates the folder if it is missing, and goes through a temporary file, so a crash never
    /// leaves half a file.
    pub fn write(path: &Path, text: &str) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        fs::write(&tmp, text)?;
        fs::rename(tmp, path)
    }

    /// Renames a damaged file to `….bad`, so that the next write does not lose it.
    pub fn set_aside(path: &Path) -> Result<()> {
        let mut bad = path.as_os_str().to_owned();
        bad.push(".bad");
        fs::rename(path, bad)
    }
}

#[cfg(target_arch = "wasm32")]
mod storage {
    use super::{Path, Result};
    use std::io::{Error, ErrorKind};

    fn storage() -> Result<web_sys::Storage> {
        web_sys::window()
            .and_then(|w| w.local_storage().ok().flatten())
            .ok_or_else(|| Error::other("this browser does not let the page save"))
    }

    pub fn read(path: &Path) -> Result<String> {
        let text = storage()?.get_item(&path.to_string_lossy()).ok().flatten();
        text.ok_or_else(|| ErrorKind::NotFound.into())
    }

    pub fn write(path: &Path, text: &str) -> Result<()> {
        storage()?
            .set_item(&path.to_string_lossy(), text)
            .map_err(|_| Error::other("the browser's storage for this page is full"))
    }

    pub fn set_aside(path: &Path) -> Result<()> {
        write(
            Path::new(&format!("{}.bad", path.to_string_lossy())),
            &read(path)?,
        )
    }
}
