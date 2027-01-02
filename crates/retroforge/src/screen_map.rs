//! The map of a game that flips from screen to screen, kept between sessions
//! (ticket W44-03): `maps/<sha256>.bin` under the app's own folder.
//!
//! [`rf_enhance::screen_walk`] learns it; this module reads and writes the
//! file. Writing happens on a thread of its own: a slow disk must not cost a
//! frame.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rf_enhance::screen_walk::{Look, ScreenWalk};

/// New screens are written at most this often, and when the game closes.
const SAVE_EVERY: Duration = Duration::from_secs(10);

/// Where the map of a game is kept.
#[must_use]
pub fn path(config_root: &Path, sha256: &str) -> PathBuf {
    config_root.join("maps").join(format!("{sha256}.bin"))
}

/// A map and the file it lives in.
pub struct ScreenMap {
    walk: ScreenWalk,
    path: Option<PathBuf>,
    saved: u32,
    last_save: Instant,
    writer: Option<JoinHandle<()>>,
}

impl ScreenMap {
    /// The map at `path`, or an empty one; `field` as in [`ScreenWalk::new`].
    #[must_use]
    pub fn open(path: Option<PathBuf>, field: Range<usize>) -> Self {
        let walk = path
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| ScreenWalk::from_bytes(&bytes, field.clone()))
            .unwrap_or_else(|| ScreenWalk::new(field));
        Self {
            saved: walk.screens_added(),
            walk,
            path,
            last_save: Instant::now(),
            writer: None,
        }
    }

    /// Learn from a frame and return the wide picture.
    pub fn frame(&mut self, look: &Look<'_>, out_w: usize) -> Vec<u8> {
        self.walk.observe(look);
        if self.last_save.elapsed() >= SAVE_EVERY {
            self.save();
        }
        self.walk.compose(look.rgba, look.h, out_w)
    }

    /// Screens known where the player is.
    #[must_use]
    pub fn known_here(&self) -> usize {
        self.walk.known_here()
    }

    fn save(&mut self) {
        let Some(path) = &self.path else { return };
        let busy = self.writer.as_ref().is_some_and(|w| !w.is_finished());
        if busy || self.walk.screens_added() == self.saved {
            return;
        }
        self.saved = self.walk.screens_added();
        self.last_save = Instant::now();
        let (path, walk) = (path.clone(), self.walk.clone());
        self.writer = Some(std::thread::spawn(move || {
            if let Err(e) = write(&path, &walk.to_bytes()) {
                eprintln!("retroforge: map {}: {e}", path.display());
            }
        }));
    }
}

impl Drop for ScreenMap {
    fn drop(&mut self) {
        // The write under way, then what came after it.
        for _ in 0..2 {
            if let Some(writer) = self.writer.take() {
                let _ = writer.join();
            }
            self.save();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

/// Whole or not at all: a crash leaves the map as it was.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_is_there_again_in_the_next_session() {
        let root = std::env::temp_dir().join(format!("rf-w44-03-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let file = path(&root, "abc");
        let mut map = ScreenMap::open(Some(file.clone()), 0..240);
        assert_eq!(map.known_here(), 0);
        let rgba = [9, 9, 9, 255].repeat(256 * 240);
        for _ in 0..60 {
            let look = Look {
                rgba: &rgba,
                h: 240,
                sprite: &[],
                index: 5,
            };
            assert_eq!(map.frame(&look, 560).len(), 560 * 240 * 4);
        }
        assert_eq!(map.known_here(), 1);
        drop(map);
        let bytes = std::fs::read(&file).expect("written when the game closed");
        assert!(ScreenWalk::from_bytes(&bytes, 0..240).is_some());
        // A damaged file is an empty map, not an error.
        std::fs::write(&file, &bytes[..bytes.len() - 3]).unwrap();
        assert_eq!(ScreenMap::open(Some(file), 0..240).known_here(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }
}
