//! The compiled Verovio kept in a folder (`VEROVIO_LIBS`), and whether it is of these sources. Read
//! by `build.rs`, and tested by `tests/kept.rs`.
//!
//! The folder says what its archives are in a file beside them: a sum of the sources they were
//! compiled from, and one of the archives themselves. It is against a mistake, not an attack.

use std::ffi::OsString;
use std::hash::{DefaultHasher, Hasher};
use std::path::Path;
use std::process::Command;

/// Where a folder says what its archives are.
const SEAL: &str = "made-of.txt";

/// Whether `folder` holds these archives, compiled from `sources`.
pub fn is_of(folder: &Path, archives: &[String], sources: &str) -> bool {
    let said = std::fs::read_to_string(folder.join(SEAL));
    let found = sealed(folder, archives, sources);
    matches!((said, found), (Ok(said), Ok(found)) if said == found)
}

/// Says that these archives of `folder` are compiled from `sources`.
pub fn seal(folder: &Path, archives: &[String], sources: &str) -> std::io::Result<()> {
    std::fs::write(folder.join(SEAL), sealed(folder, archives, sources)?)
}

fn sealed(folder: &Path, archives: &[String], sources: &str) -> std::io::Result<String> {
    let mut said = format!("sources {sources}\n");
    for archive in archives {
        let mut sum = DefaultHasher::new();
        add(&mut sum, &folder.join(archive), "")?;
        said += &format!("{archive} {:016x}\n", sum.finish());
    }
    Ok(said)
}

/// What a compiler says it is, and the flags it is given.
pub fn compiler(program: &Path, flags: &[OsString]) -> std::io::Result<String> {
    let said = Command::new(program).arg("--version").output()?;
    let said = String::from_utf8_lossy(&said.stdout);
    let version = said.lines().next().unwrap_or_default();
    Ok(format!("{version} {flags:?}"))
}

/// A sum of what `files` hold, folders included, and of what else they are compiled with.
pub fn sources(files: &[&Path], with: &str) -> std::io::Result<String> {
    let mut sum = DefaultHasher::new();
    add_bytes(&mut sum, with.as_bytes());
    for (place, file) in files.iter().enumerate() {
        add(&mut sum, file, &place.to_string())?;
    }
    Ok(format!("{:016x}", sum.finish()))
}

/// Adds a file, or all of a folder, called `name`: never by its path, which changes with the machine.
fn add(sum: &mut DefaultHasher, file: &Path, name: &str) -> std::io::Result<()> {
    if !file.is_dir() {
        add_bytes(sum, name.as_bytes());
        add_bytes(sum, &std::fs::read(file)?);
        return Ok(());
    }
    let mut names = std::fs::read_dir(file)?
        .map(|entry| Ok(entry?.file_name()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort();
    for one in names {
        add(
            sum,
            &file.join(&one),
            &format!("{name}/{}", one.to_string_lossy()),
        )?;
    }
    Ok(())
}

/// Adds bytes after their number, for two texts not to be taken for another two.
fn add_bytes(sum: &mut DefaultHasher, bytes: &[u8]) {
    sum.write(&(bytes.len() as u64).to_le_bytes());
    sum.write(bytes);
}
