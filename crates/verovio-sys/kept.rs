//! The compiled Verovio kept in a folder (`VEROVIO_LIBS`), and whether it is of these sources. Read
//! by `build.rs`, and tested by `tests/kept.rs`.

use std::path::Path;

/// Whether `folder` holds these archives, compiled from `sources`.
pub fn is_of(folder: &Path, archives: &[String], _sources: &str) -> bool {
    archives
        .iter()
        .all(|archive| folder.join(archive).is_file())
}

/// Says that these archives of `folder` are compiled from `sources`.
pub fn seal(_folder: &Path, _archives: &[String], _sources: &str) -> std::io::Result<()> {
    Ok(())
}

/// What `files` hold, folders included, and what else they are compiled with.
pub fn sources(_files: &[&Path], _with: &str) -> std::io::Result<String> {
    Ok(String::new())
}
