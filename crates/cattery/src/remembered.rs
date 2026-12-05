//! The session last in front, kept in Cattery's cache so a Cattery started
//! later knows it. The daemon cannot tell it: Cattery's windows all
//! let go of their sessions at the same moment as it quits.

use std::path::{Path, PathBuf};

/// Where the session last in front is kept in the cache folder `cache`. A
/// session the daemon no longer keeps is passed over, so it needs no
/// daemon of its own.
pub fn path(cache: &Path) -> PathBuf {
    cache.join("last-session")
}

/// The session kept at `path`; none where nothing readable is kept there.
pub fn read(path: &Path) -> Option<u128> {
    let text = std::fs::read_to_string(path).ok()?;
    u128::from_str_radix(text.trim(), 16).ok()
}

/// Keep `id` at `path` as the session last in front.
pub fn write(path: &Path, id: u128) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{id:032x}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_kept_is_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last-session");
        write(&path, 0x1234_abcd).unwrap();
        assert_eq!(read(&path), Some(0x1234_abcd));
        write(&path, 7).unwrap();
        assert_eq!(read(&path), Some(7));
    }

    #[test]
    fn nothing_is_read_where_nothing_or_nonsense_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last-session");
        assert_eq!(read(&path), None);
        std::fs::write(&path, "not a session\n").unwrap();
        assert_eq!(read(&path), None);
    }

    #[test]
    fn a_cache_folder_not_made_yet_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = path(&dir.path().join("cache"));
        write(&path, 7).unwrap();
        assert_eq!(read(&path), Some(7));
    }
}
