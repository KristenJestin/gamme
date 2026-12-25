//! The commands that change what Gamme keeps (`docs/cli.md`), on the program itself and on invented data:
//! what each leaves on the disk and says as JSON, and what it refuses. What downloads is tested in
//! `src/manage.rs`, on a network that is not one.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// A piece the player added, and one downloaded.
const SONG: &str = "0123456789abcdef01234567";
const STUDY: &str = "89abcdef0123456789abcdef";

/// Nobody ever answers there: the name is kept for that.
const ADDRESS: &str = "https://music.invalid/etudes/";

const SCORE: &[u8] = include_bytes!("fixtures/little-song.musicxml");

fn sum(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The id of the repository added at [`ADDRESS`].
fn repository() -> String {
    sum(ADDRESS.as_bytes())[..24].to_owned()
}

/// Every file under a folder, and what it holds.
type Files = BTreeMap<PathBuf, Vec<u8>>;

fn look(folder: &Path, files: &mut Files) {
    for entry in fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        match path.is_dir() {
            true => look(&path, files),
            false => {
                files.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
}

struct Said {
    code: Option<i32>,
    out: String,
    err: String,
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn write(&self, path: &str, holds: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, holds).unwrap();
        path
    }

    fn read(&self, path: &str) -> Value {
        serde_json::from_slice(&fs::read(self.path(path)).unwrap()).unwrap()
    }

    fn files(&self) -> Files {
        let mut files = Files::new();
        look(self.0.path(), &mut files);
        files
    }

    /// Runs `gamme` with no terminal, and no other program to run.
    fn run(&self, args: &[&str]) -> Said {
        let output = Command::new(env!("CARGO_BIN_EXE_gamme"))
            .env_clear()
            .env("PATH", "")
            .env("TZ", "UTC")
            .env("HOME", self.path("home"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_CACHE_HOME", self.path("cache"))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        }
    }

    /// The JSON of a command that ends with `code`.
    #[track_caller]
    fn json(&self, args: &[&str], code: i32) -> Value {
        let said = self.run(&[args, &["--json"]].concat());
        assert_eq!(said.code, Some(code), "gamme {args:?}: {}", said.err);
        let told: Value = serde_json::from_str(&said.out).expect("it is JSON");
        assert_eq!(told["version"], 1);
        told
    }

    /// A command that ends with `code`, says each of `words` on the error output, and changes nothing.
    #[track_caller]
    fn refuses(&self, args: &[&str], code: i32, words: &[&str]) {
        let before = self.files();
        let said = self.run(args);
        assert_eq!(said.code, Some(code), "gamme {args:?}: {}", said.err);
        assert!(self.files() == before, "gamme {args:?} changed a file");
        for word in words {
            assert!(said.err.contains(word), "{word}: {}", said.err);
        }
    }

    fn piece(&self, id: &str, title: &str, source: Value) {
        let piece = json!({
            "id": id, "title": title, "composer": "A. Writer", "kind": "musicxml",
            "file": "score.musicxml", "imported_at": 1_767_225_600, "last_played": null,
            "source": source,
        });
        let folder = format!("data/gamme/library/{id}");
        self.write(&format!("{folder}/piece.json"), piece.to_string());
        self.write(&format!("{folder}/score.musicxml"), SCORE);
    }

    /// A piece added, and a repository of two whose first is here; both pieces have a progress and a
    /// session.
    fn library(&self) {
        self.piece(SONG, "Little Song", Value::Null);
        let from = json!({
            "repository": repository(), "repository_name": "Example Études", "key": "study-1",
            "level": 2, "origin": "Written for this list", "licence": "CC0 1.0", "credit": null,
            "sha256": sum(b"study-1"),
        });
        self.piece(STUDY, "Study No. 1", from);
        let entry = |key: &str| {
            json!({
                "id": key, "title": key, "level": 2, "source": "Written for this list",
                "licence": "CC0 1.0", "file": format!("scores/{key}.musicxml"), "bytes": 100,
                "sha256": sum(key.as_bytes()),
            })
        };
        let folder = format!("data/gamme/repositories/{}", repository());
        let about =
            json!({"address": ADDRESS, "added_at": 1_767_225_600, "read_at": 1_767_225_605});
        self.write(&format!("{folder}/about.json"), about.to_string());
        let list = json!({
            "format": 1, "name": "Example Études", "pieces": [entry("study-1"), entry("study-2")],
        });
        self.write(&format!("{folder}/list.json"), list.to_string());
        for id in [SONG, STUDY] {
            let progress = r#"{"version": 1, "stars": 2, "history": []}"#;
            self.write(&format!("state/gamme/progress/{id}.json"), progress);
            self.write(
                &format!("data/gamme/sessions/{id}/1767225600000-1-0.jsonl"),
                "{}\n",
            );
        }
    }

    /// Whether a piece is here, and what was learned and recorded of it.
    fn has(&self, id: &str) -> (bool, bool, bool) {
        let is = |path: String| self.path(&path).exists();
        (
            is(format!("data/gamme/library/{id}/piece.json")),
            is(format!("state/gamme/progress/{id}.json")),
            is(format!("data/gamme/sessions/{id}/1767225600000-1-0.jsonl")),
        )
    }
}

#[test]
fn files_are_added_and_one_refused_stops_no_other() {
    let home = Home::new();
    let song = home.write("song.musicxml", SCORE);
    let broken = home.write("broken.musicxml", "<score");
    let (song, broken) = (song.to_str().unwrap(), broken.to_str().unwrap());
    let told = home.json(&["pieces", "add", broken, song], 1);
    assert_eq!(told["failed"][0]["file"], broken);
    assert_eq!(told["added"].as_array().unwrap().len(), 1, "{told}");
    let id = told["added"][0]["piece"].as_str().unwrap();
    assert_eq!(home.json(&["pieces"], 0)["pieces"][0]["piece"], id);
    // The window's own check.
    home.refuses(&["pieces", "add", song], 1, &["already in the library"]);
}

#[test]
fn a_piece_is_removed_once_yes_is_said_and_what_was_learned_stays() {
    let home = Home::new();
    home.library();
    let stays = ["Remove “Little Song”?", "progress", "sessions", "--yes"];
    home.refuses(&["pieces", "remove", SONG], 2, &stays);
    home.refuses(&["pieces", "remove", SONG, "--json"], 2, &stays);
    let told = home.json(&["pieces", "remove", SONG, "--yes"], 0);
    assert_eq!(
        told["removed"],
        json!({"piece": SONG, "title": "Little Song"})
    );
    assert_eq!(home.has(SONG), (false, true, true));
    assert_eq!(home.has(STUDY), (true, true, true));
    home.refuses(
        &["pieces", "remove", SONG, "--yes"],
        1,
        &["there is no piece"],
    );
}

#[test]
fn a_repository_is_removed_with_what_is_asked_of_its_pieces_alone() {
    let id = repository();
    for (option, study) in [
        (None, (true, true, true)),
        (Some("--with-pieces"), (false, true, true)),
        (Some("--with-progress"), (false, false, false)),
    ] {
        let home = Home::new();
        home.library();
        let mut args = vec!["repositories", "remove", &id];
        args.extend(option);
        home.refuses(&args, 2, &["This list leaves Gamme.", "sessions", "--yes"]);
        args.push("--yes");
        let told = home.json(&args, 0);
        assert_eq!(told["removed"]["pieces_kept"], study.0);
        assert_eq!(told["removed"]["progress_kept"], study.1);
        assert_eq!(home.has(STUDY), study, "{option:?}");
        assert_eq!(home.has(SONG), (true, true, true), "{option:?}");
        let left = home.json(&["repositories"], 0);
        assert_eq!(left["repositories"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn gammes_own_repository_stays() {
    let home = Home::new();
    let own = home.json(&["repositories"], 0);
    let own = own["repositories"][0]["repository"].as_str().unwrap();
    let args = ["repositories", "remove", own, "--yes"];
    home.refuses(&args, 1, &["always stays"]);
}

#[test]
fn what_cannot_be_downloaded_leaves_everything_as_it_was() {
    let home = Home::new();
    home.library();
    let (id, before) = (repository(), home.files());
    let told = home.json(&["pieces", "download", "--repository", &id], 1);
    assert_eq!(told["downloaded"], json!([]));
    assert_eq!(told["failed"][0]["key"], "study-2");
    assert!(home.files() == before, "something was changed");
    // An address of a private network is refused before anything is asked, as in the window.
    let args = ["repositories", "add", "https://192.168.1.4/scores/"];
    home.refuses(&args, 1, &["private network"]);
}

#[test]
fn each_setting_is_changed_alone() {
    let home = Home::new();
    let kept = json!({"touch": "normal", "midi_out": "Old Piano", "of_a_later_version": 1});
    home.write("config/gamme/settings.json", kept.to_string());
    for (name, value, now) in [
        ("piano", "salamander-grand", json!("salamander-grand")),
        ("midi_out", "none", Value::Null),
        ("midi_in", "any", Value::Null),
        ("touch", "heavy", json!("heavy")),
        ("latency_ms", "-15", json!(-15)),
        ("effects", "off", json!({"strength": "off", "without": []})),
        ("note_names", "syllables", json!("syllables")),
        ("key_names", "off", json!(false)),
        ("hands", "off", json!(false)),
        ("check_updates", "off", json!(false)),
        ("colours", "omarchy", json!("omarchy")),
        ("shade", "light", json!("light")),
    ] {
        let mut wanted = home.json(&["settings"], 0)["settings"].clone();
        let told = home.json(&["settings", "set", name, value], 0);
        assert_eq!(told["setting"]["name"], name);
        assert_eq!(told["setting"]["value"], now, "{name}");
        wanted[name] = now;
        assert_eq!(home.json(&["settings"], 0)["settings"], wanted, "{name}");
    }
    let file = home.read("config/gamme/settings.json");
    assert_eq!(file["of_a_later_version"], 1, "a newer Gamme's is kept");
}

/// A window may have chosen otherwise just before, and not have written it yet: the moment is what tells it
/// that this choice is the last (`src/config.rs`).
#[test]
fn a_setting_chosen_as_it_already_is_keeps_when_it_was_chosen() {
    let home = Home::new();
    home.write("config/gamme/settings.json", r#"{"hands": true}"#);
    home.json(&["settings", "set", "hands", "on"], 0);
    let file = home.read("config/gamme/settings.json");
    assert_eq!(file["hands"], true);
    assert!(
        file["chosen_at"]["hands"].is_u64(),
        "nothing says that it was chosen: {file}"
    );
}

#[test]
fn a_setting_or_a_value_that_is_not_one_says_those_there_are() {
    let home = Home::new();
    home.write("config/gamme/settings.json", r#"{"touch": "normal"}"#);
    for (name, value, words) in [
        ("volume", "3", ["midi_out", "shade"]),
        ("touch", "soft", ["light, normal, heavy or fixed", "soft"]),
        ("latency_ms", "900", ["-250", "250"]),
        ("latency_ms", "late", ["-250", "250"]),
        (
            "piano",
            "organ",
            ["upright-piano-small", "salamander-grand"],
        ),
        ("effects", "strong", ["on or off", "strong"]),
        ("midi_in", "Not Plugged In", ["any", "Not Plugged In"]),
        ("channel", "nightly", ["stable or beta", "nightly"]),
        ("shade", "grey", ["light or dark", "grey"]),
    ] {
        home.refuses(&["settings", "set", name, value], 2, &words);
    }
}

#[test]
fn the_name_of_a_port_does_nothing_to_the_terminal() {
    let home = Home::new();
    let kept = json!({"midi_in": "Stage\u{1b}[2J Keys"});
    home.write("config/gamme/settings.json", kept.to_string());
    let said = home.run(&["settings", "set", "midi_in", "none"]);
    assert_eq!(said.code, Some(2), "{}", said.err);
    assert!(said.err.contains("Keys"), "{}", said.err);
    assert!(!said.err.contains('\u{1b}'), "{:?}", said.err);
}

#[test]
fn settings_that_cannot_be_read_are_left_as_they_are() {
    let home = Home::new();
    home.write("config/gamme/settings.json", "{ not json");
    home.refuses(&["settings", "set", "touch", "heavy"], 1, &["not kept"]);
}

#[test]
fn the_daily_goal_is_set_then_turned_off() {
    let home = Home::new();
    let told = home.json(&["goal", "set", "15"], 0);
    assert_eq!(told["goal"]["minutes"], 15);
    assert_eq!(home.json(&["goal"], 0)["goal"]["minutes"], 15);
    home.refuses(&["goal", "set", "7"], 2, &["5, 10, 15, 20 or 30"]);
    let told = home.json(&["goal", "off"], 0);
    assert_eq!(told["goal"]["minutes"], Value::Null);
    assert_eq!(home.json(&["goal"], 0)["goal"]["minutes"], Value::Null);
}

#[test]
fn the_sessions_of_a_piece_or_all_are_erased_once_yes_is_said() {
    let home = Home::new();
    home.library();
    for of in [SONG, "--all"] {
        let words = ["do not come back", "progress stay", "--yes"];
        home.refuses(&["sessions", "erase", of], 2, &words);
    }
    let told = home.json(&["sessions", "erase", SONG, "--yes"], 0);
    assert_eq!(told["erased"]["pieces"], json!([SONG]));
    assert_eq!(home.has(SONG), (true, true, false));
    assert_eq!(home.has(STUDY), (true, true, true));
    let told = home.json(&["sessions", "erase", "--all", "--yes"], 0);
    assert_eq!(told["erased"]["pieces"], json!([STUDY]));
    assert_eq!(home.has(STUDY), (true, true, false));
}

#[test]
fn a_folder_that_cannot_be_written_is_said() {
    let home = Home::new();
    let song = home.write("song.musicxml", SCORE);
    // A file where each folder should be: nobody can write in it, whoever runs the tests.
    for folder in ["data/gamme", "config/gamme", "state/gamme"] {
        home.write(folder, "");
    }
    let song = song.to_str().unwrap();
    home.refuses(&["pieces", "add", song], 1, &["not added"]);
    home.refuses(&["settings", "set", "touch", "heavy"], 1, &["not kept"]);
    home.refuses(&["settings", "set", "shade", "light"], 1, &["not kept"]);
    home.refuses(&["goal", "set", "15"], 1, &["not kept"]);
    home.refuses(&["sessions", "erase", "--all", "--yes"], 1, &["sessions"]);
}

#[test]
fn a_wrong_use_changes_nothing() {
    let home = Home::new();
    home.library();
    for args in [
        &["pieces", "add"][..],
        &["pieces", "download"],
        &["pieces", "download", "--level", "6"],
        &["pieces", "download", SONG, "--level", "1"],
        &["pieces", "add", "song.mid", "--yes"],
        &["pieces", "remove", "a song", "--yes"],
        &["repositories", "remove", "a list", "--yes"],
        &["settings", "set", "touch"],
        &["goal", "set"],
        &["sessions", "erase", "--yes"],
        &["sessions", "erase", SONG, "--all", "--yes"],
    ] {
        home.refuses(args, 2, &["--help"]);
    }
    let help = home.run(&["pieces", "add", "--help"]);
    assert_eq!(help.code, Some(0));
    assert!(help.out.contains("gamme sessions erase"), "{}", help.out);
}
