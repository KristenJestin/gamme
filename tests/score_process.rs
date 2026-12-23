//! The hidden argument Gamme starts itself again with to engrave a score, on the program itself: the
//! tests of `src/score_process.rs` have their own program in its place. No window opens: there is no
//! display to open one on, and a program that tried would not answer.

use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

const ARGUMENT: &str = "--engrave-one-score";

/// `gamme` with the hidden argument, all its folders in `home`.
fn gamme(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gamme"));
    command
        .arg(ARGUMENT)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("HOME", home.join("home"));
    for (variable, folder) in [
        ("XDG_STATE_HOME", "state"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        command.env(variable, home.join(folder));
    }
    command
}

fn inside(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn a_score_is_engraved_and_nothing_else_is_touched() {
    let home = tempfile::tempdir().unwrap();
    let cache = home.path().join("cache/gamme");
    let (mut ours, its_own) = UnixStream::pair().unwrap();
    let mut command = gamme(home.path());
    command.stdin(OwnedFd::from(its_own));
    let mut process = command.spawn().unwrap();
    drop(command);
    let song = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/little-song.musicxml");
    let asked = format!("{{\"kind\":\"musicxml\",\"layout\":\"Pages\",\"cache\":{cache:?}}}\n");
    ours.write_all(asked.as_bytes()).unwrap();
    ours.write_all(&std::fs::read(song).unwrap()).unwrap();
    ours.shutdown(std::net::Shutdown::Write).unwrap();
    let mut answer = String::new();
    ours.read_to_string(&mut answer).unwrap();
    assert!(process.wait().unwrap().success());
    let start: String = answer.chars().take(80).collect();
    assert!(
        answer.starts_with("{\"Drawn\":{\"pages\":[\"<svg"),
        "{start}"
    );
    assert_eq!(inside(home.path()), ["cache"], "it wrote elsewhere");
    let kept = inside(&cache);
    let resources = kept.iter().all(|name| name.starts_with("verovio-"));
    assert!(kept.len() == 1 && resources, "{kept:?}");
}

/// Typed by a player, or run by a script: an argument as unknown as another.
#[test]
fn the_argument_alone_does_nothing() {
    let home = tempfile::tempdir().unwrap();
    let run = gamme(home.path()).stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(2), "{said}");
    assert!(said.contains("unknown argument"), "{said}");
    assert!(inside(home.path()).is_empty());
}
