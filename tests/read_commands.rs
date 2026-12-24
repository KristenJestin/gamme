//! The commands that read (`docs/cli.md`), on the program itself and on invented data: what each says
//! as text and as JSON, and that none changes a file, waits for another Gamme or needs a program.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// A piece the player imported, and one downloaded.
const SONG: &str = "0123456789abcdef01234567";
const STUDY: &str = "89abcdef0123456789abcdef";

const ADDRESS: &str = "https://example.org/etudes/";

/// 2026-01-01T00:00:00Z, in ms.
const NEW_YEAR: u64 = 1_767_225_600_000;
const HOUR: u64 = 3_600_000;

fn sum(text: &str) -> String {
    let sum = Sha256::digest(text.as_bytes());
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The id of a repository added at [`ADDRESS`].
fn repository() -> String {
    sum(ADDRESS)[..24].to_owned()
}

/// Every file and folder under `folder`: its mode, when it was last written, what it holds.
type Seen = BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)>;

fn look(folder: &Path, seen: &mut Seen) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let about = fs::symlink_metadata(&path).unwrap();
        let holds = match about.is_file() {
            true => fs::read(&path).unwrap(),
            false => Vec::new(),
        };
        let of = (about.mode(), about.mtime(), about.mtime_nsec(), holds);
        seen.insert(path.clone(), of);
        if about.is_dir() {
            look(&path, seen);
        }
    }
}

/// What a command said.
struct Said {
    /// None when it did not end by itself.
    code: Option<i32>,
    out: String,
    err: String,
}

impl Said {
    /// Fails when something was said on the error output. The system's MIDI library speaks there by
    /// itself on a machine that has none.
    fn is_quiet(&self, args: &[&str]) {
        if args[0] != "midi" {
            assert_eq!(self.err, "", "gamme {args:?}");
        }
    }
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn write(&self, path: &str, holds: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, holds).unwrap();
        path
    }

    fn seen(&self) -> Seen {
        let mut seen = Seen::new();
        look(self.0.path(), &mut seen);
        seen
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_gamme"));
        command
            .env_clear()
            // No other program is found: none that would reach the network either.
            .env("PATH", "")
            .env("TZ", "UTC")
            .env("HOME", self.0.path().join("home"))
            .env("XDG_STATE_HOME", self.0.path().join("state"))
            .env("XDG_CONFIG_HOME", self.0.path().join("config"))
            .env("XDG_DATA_HOME", self.0.path().join("data"))
            .env("XDG_CACHE_HOME", self.0.path().join("cache"));
        command
    }

    /// Runs `gamme` with these arguments, which must end with `code` and leave every file as it was.
    fn run(&self, args: &[&str], code: i32) -> Said {
        let before = self.seen();
        let mut command = self.command();
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let process = command.spawn().unwrap();
        let id = process.id() as i32;
        let (over, ended) = mpsc::channel();
        std::thread::spawn(move || over.send(process.wait_with_output().unwrap()));
        let output = ended
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|_| {
                // SAFETY: it is a child nobody waited for yet.
                unsafe { libc::kill(id, libc::SIGKILL) };
                ended.recv().unwrap()
            });
        let said = Said {
            code: output.status.code(),
            out: String::from_utf8(output.stdout).unwrap(),
            err: String::from_utf8(output.stderr).unwrap(),
        };
        assert_eq!(
            said.code,
            Some(code),
            "gamme {args:?} did not end as it should\n{}\n{}",
            said.out,
            said.err
        );
        assert!(before == self.seen(), "gamme {args:?} changed a file");
        said
    }

    /// The text of a command that says nothing on the error output.
    fn text(&self, args: &[&str]) -> String {
        let said = self.run(args, 0);
        said.is_quiet(args);
        said.out
    }

    /// Its JSON, whose format is checked and taken out.
    fn json(&self, args: &[&str]) -> Value {
        let said = self.run(&[args, &["--json"]].concat(), 0);
        said.is_quiet(args);
        read(&said.out)
    }

    /// A piece in the library.
    fn piece(&self, id: &str, about: Value) {
        let mut piece = json!({
            "id": id, "title": "Little Song", "composer": "A. Writer", "kind": "musicxml",
            "file": "score.musicxml", "imported_at": NEW_YEAR / 1_000, "last_played": null,
        });
        let more = about.as_object().unwrap().clone();
        piece.as_object_mut().unwrap().extend(more);
        let folder = format!("data/gamme/library/{id}");
        self.write(&format!("{folder}/piece.json"), piece.to_string());
        self.write(
            &format!("{folder}/score.musicxml"),
            include_bytes!("fixtures/little-song.musicxml"),
        );
    }

    /// The library of most tests: a piece imported, one downloaded, and one its list alone has.
    fn library(&self) {
        self.piece(SONG, json!({"last_played": NEW_YEAR / 1_000 + 60}));
        let entry = |key: &str, title: &str, level: u8| {
            json!({
                "id": key, "title": title, "composer": "A. Writer", "level": level,
                "source": "Written for this list", "licence": "CC0 1.0",
                "file": format!("scores/{key}.musicxml"), "bytes": 100, "sha256": sum(key),
            })
        };
        let from = json!({
            "repository": repository(), "repository_name": "Example Études", "key": "study-1",
            "level": 2, "origin": "Written for this list", "licence": "CC0 1.0", "credit": null,
            "sha256": sum("study-1"),
        });
        self.piece(STUDY, json!({"title": "Study No. 1", "source": from}));
        let folder = format!("data/gamme/repositories/{}", repository());
        let about = json!({
            "address": ADDRESS, "added_at": NEW_YEAR / 1_000, "read_at": NEW_YEAR / 1_000 + 5,
        });
        self.write(&format!("{folder}/about.json"), about.to_string());
        let list = json!({
            "format": 1, "name": "Example Études",
            "pieces": [entry("study-1", "Study No. 1", 2), entry("study-2", "Study No. 2", 3)],
        });
        self.write(&format!("{folder}/list.json"), list.to_string());
    }

    fn progress(&self, id: &str, holds: impl AsRef<[u8]>) {
        self.write(&format!("state/gamme/progress/{id}.json"), holds);
    }

    /// A session of `piece` that began at `started`, with what was played in it.
    fn session(&self, piece: &str, started: u64) -> PathBuf {
        let lines = [
            json!({"session": {
                "version": 1, "app": "0.5.0", "piece": piece, "file": sum("a file"),
                "started": started, "bars": ["1", "2", "1", "2", "3"], "written": [0, 1, 0, 1, 2],
            }}),
            json!({"setting": {
                "at": 0, "hands": "both", "speed": 50, "wait": false, "piano": true,
            }}),
            json!({"bar": {"at": 0, "measure": 0}}),
            json!({"note": {
                "at": 1_000, "key": 72, "velocity": 80, "measure": 0, "ms": 500, "hand": "right",
                "grade": "perfect", "offset": 12,
            }}),
            json!({"note": {
                "at": 1_700, "key": 49, "velocity": 64, "measure": 0, "ms": 850, "grade": "wrong",
            }}),
            json!({"note": {
                "at": 2_000, "key": 48, "measure": 0, "ms": 1_000, "hand": "left",
                "grade": "missed",
            }}),
            json!({"bar": {"at": 4_000, "measure": 1}}),
            json!({"note": {
                "at": 5_000, "key": 74, "velocity": 70, "measure": 1, "ms": 2_600, "hand": "right",
                "grade": "wrong", "offset": -180,
            }}),
            json!({"note": {
                "at": 6_000, "key": 50, "measure": 1, "ms": 2_800, "hand": "left",
                "grade": "missed",
            }}),
            json!({"bar": {"at": 12_000, "measure": 3}}),
            json!({"note": {
                "at": 13_000, "key": 76, "velocity": 75, "measure": 3, "ms": 6_500,
                "hand": "right", "grade": "late", "offset": 200,
            }}),
        ];
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.write(
            &format!("data/gamme/sessions/{piece}/{started}-77-0.jsonl"),
            lines,
        )
    }

    /// Verovio's resources in the cache, as the first piece opened leaves them there.
    fn engraved_once(&self) {
        let (mut ours, its_own) = UnixStream::pair().unwrap();
        let mut command = self.command();
        command
            .arg("--engrave-one-score")
            .stdin(OwnedFd::from(its_own))
            .stdout(Stdio::null());
        let mut process = command.spawn().unwrap();
        drop(command);
        let cache = self.0.path().join("cache/gamme");
        let asked = format!("{{\"kind\":\"musicxml\",\"layout\":\"Pages\",\"cache\":{cache:?}}}\n");
        ours.write_all(asked.as_bytes()).unwrap();
        ours.write_all(include_bytes!("fixtures/little-song.musicxml"))
            .unwrap();
        ours.shutdown(std::net::Shutdown::Write).unwrap();
        ours.read_to_end(&mut Vec::new()).unwrap();
        assert!(process.wait().unwrap().success());
        assert!(cache.is_dir());
    }
}

fn read(out: &str) -> Value {
    let mut said: Value = serde_json::from_str(out).expect("it is JSON");
    let version = said.as_object_mut().unwrap().remove("version");
    assert_eq!(version, Some(json!(1)));
    said
}

fn session_name(piece: &str, started: u64) -> String {
    format!("{piece}/{started}-77-0")
}

/// Every command that needs no name.
const LISTS: [&[&str]; 6] = [
    &["pieces"],
    &["sessions"],
    &["goal"],
    &["settings"],
    &["repositories"],
    &["midi"],
];

#[test]
fn an_empty_library_is_said_so_and_nothing_is_made() {
    let home = Home::new();
    for command in LISTS {
        home.text(command);
        home.json(command);
    }
    assert_eq!(home.text(&["pieces"]), "No piece yet.\n");
    assert_eq!(home.json(&["pieces"]), json!({"pieces": []}));
    assert_eq!(home.text(&["sessions"]), "No session.\n");
    assert_eq!(home.json(&["sessions"]), json!({"sessions": []}));
    assert!(home.seen().is_empty());
}

#[test]
fn the_pieces_are_listed_with_their_level_and_their_list() {
    let home = Home::new();
    home.library();
    home.progress(SONG, r#"{"version": 1, "stars": 2, "history": []}"#);
    let list = |key: &str| {
        json!([{
            "repository": repository(), "name": "Example Études", "key": key, "newer_file": false,
        }])
    };
    let away = format!("{}/study-2", repository());
    assert_eq!(
        home.json(&["pieces"]),
        json!({"pieces": [
            {
                "piece": SONG, "title": "Little Song", "composer": "A. Writer", "kind": "musicxml",
                "level": null, "downloaded": true, "lists": [], "stars": 2, "begun": true,
                "added": NEW_YEAR, "last_played": NEW_YEAR + 60_000,
            },
            {
                "piece": STUDY, "title": "Study No. 1", "composer": "A. Writer",
                "kind": "musicxml", "level": 2, "downloaded": true, "lists": list("study-1"),
                "stars": 0, "begun": false, "added": NEW_YEAR, "last_played": null,
            },
            {
                "piece": away, "title": "Study No. 2", "composer": "A. Writer", "kind": null,
                "level": 3, "downloaded": false, "lists": list("study-2"), "stars": 0,
                "begun": false, "added": null, "last_played": null,
            },
        ]})
    );
    let text = home.text(&["pieces"]);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    for (line, words) in lines.iter().zip([
        [SONG, "Little Song", "2 stars"],
        [STUDY, "level 2", "Example Études"],
        [away.as_str(), "level 3", "not downloaded"],
    ]) {
        assert!(words.iter().all(|word| line.contains(word)), "{line}");
    }
}

#[test]
fn a_piece_is_told_in_detail() {
    let home = Home::new();
    home.library();
    let study = &home.json(&["pieces", "show", STUDY])["piece"];
    assert_eq!(study["title"], "Study No. 1");
    let file = home.0.path().join("data/gamme/library").join(STUDY);
    assert_eq!(study["file"], file.join("score.musicxml").to_str().unwrap());
    assert_eq!(
        study["source"],
        json!({
            "repository": repository(), "name": "Example Études", "key": "study-1",
            "origin": "Written for this list", "licence": "CC0 1.0", "credit": null,
        })
    );
    let away = format!("{}/study-2", repository());
    let away = &home.json(&["pieces", "show", &away])["piece"];
    assert_eq!(away["downloaded"], false);
    assert_eq!(away["file"], Value::Null);
    assert_eq!(away["source"]["licence"], "CC0 1.0");
    let text = home.text(&["pieces", "show", STUDY]);
    for word in ["Study No. 1", "Level 2", "Example Études", "CC0 1.0"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

/// The progress of a piece two of whose parts are learned, and the third begun.
fn begun() -> String {
    let all = [0, 1, 2, 3, 4, 5, 6, 7];
    let run = json!({
        "at": NEW_YEAR / 1_000 + 20, "speed": 50, "score": 2_300, "accuracy": 93,
        "best_combo": 41, "stars": 1, "waited": false, "aided": true, "whole": true, "both": true,
    });
    json!({
        "version": 1, "stars": 1, "best": {"50": 2_300, "75": 4_100}, "history": [run],
        "ladder": {"1-4": all, "5-8": all, "9-12": [0]}, "reading": {"1-4": {"right": [7, 8]}},
    })
    .to_string()
}

/// [`SONG`], of twelve bars and more.
fn long_song(home: &Home) {
    home.piece(SONG, json!({"title": "Recreation", "file": "score.mxl"}));
    home.write(
        &format!("data/gamme/library/{SONG}/score.mxl"),
        include_bytes!("../pieces/scores/czerny-recreation-1.mxl"),
    );
    home.progress(SONG, begun());
}

#[test]
fn the_progress_of_a_piece_is_what_the_window_shows() {
    let home = Home::new();
    long_song(&home);
    home.engraved_once();
    let all = json!([0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(
        home.json(&["progress", "show", SONG]),
        json!({"progress": {
            "piece": SONG, "title": "Recreation", "stars": 1,
            "best": [{"speed": 50, "score": 2_300}, {"speed": 75, "score": 4_100}],
            "parts": {
                "learned": 2, "count": 6,
                "next": {
                    "hands": "the left hand", "bars": "bars 9 to 12", "how": "slowly",
                },
            },
            "steps": [
                {"passage": "1-4", "passed": all},
                {"passage": "5-8", "passed": all},
                {"passage": "9-12", "passed": [0]},
            ],
            "reading": [{"passage": "1-4", "hand": "right", "right": 7, "of": 8}],
            "runs": [{
                "ended": NEW_YEAR + 20_000, "speed": 50, "score": 2_300, "accuracy": 93,
                "best_combo": 41, "stars": 1, "waited": false, "falling_notes": true,
                "whole": true, "both_hands": true,
            }],
        }})
    );
    let text = home.text(&["progress", "show", SONG]);
    for word in [
        "1 star",
        "2 of 6 parts learned",
        "the left hand of bars 9 to 12, slowly",
        "4100 at 75 %",
        "93 %",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

#[test]
fn the_parts_are_not_told_when_that_would_write_in_the_cache() {
    let home = Home::new();
    long_song(&home);
    let said = home.run(&["progress", "show", SONG, "--json"], 0);
    assert!(said.err.contains("parts"), "{}", said.err);
    let progress = &read(&said.out)["progress"];
    assert_eq!(progress["parts"], Value::Null);
    assert_eq!(progress["stars"], 1);
}

#[test]
fn the_sessions_are_listed_by_piece_and_since_a_moment() {
    let home = Home::new();
    home.library();
    home.session(SONG, NEW_YEAR);
    home.session(STUDY, NEW_YEAR + 24 * HOUR);
    home.session(SONG, NEW_YEAR + 48 * HOUR);
    let listed = |args: &[&str]| -> Vec<String> {
        let said = home.json(&[&["sessions"][..], args].concat());
        let sessions = said["sessions"].as_array().unwrap().iter();
        let names = sessions.map(|it| it["session"].as_str().unwrap().to_owned());
        names.collect()
    };
    let first = session_name(SONG, NEW_YEAR);
    let second = session_name(STUDY, NEW_YEAR + 24 * HOUR);
    let third = session_name(SONG, NEW_YEAR + 48 * HOUR);
    let all = [first.clone(), second.clone(), third.clone()];
    assert_eq!(listed(&[]), all);
    assert_eq!(listed(&["--piece", SONG]), [first, third.clone()]);
    let later = [second, third.clone()];
    assert_eq!(listed(&["--since", "2026-01-02"]), later);
    // It ended 13 s after it began: what a program saw last is given again.
    assert_eq!(listed(&["--since", "2026-01-02T00:00:13Z"]), later);
    assert_eq!(listed(&["--since", "2026-01-02T01:00:13+01:00"]), later);
    let ended = (NEW_YEAR + 24 * HOUR + 13_000).to_string();
    assert_eq!(listed(&["--since", &ended]), later);
    let after = std::slice::from_ref(&third);
    assert_eq!(listed(&["--since", "2026-01-02T00:00:14Z"]), after);
    assert_eq!(
        home.json(&["sessions", "--since", "2026-01-03"])["sessions"][0],
        json!({
            "session": third, "piece": SONG, "title": "Little Song",
            "started": NEW_YEAR + 48 * HOUR, "ended": NEW_YEAR + 48 * HOUR + 13_000,
            "played_ms": 13_000, "hands": ["both"], "speeds": [50], "bars": ["1", "2"],
            "judged": true,
            "counts": {"right": 1, "late": 1, "missed": 2, "wrong": 1, "early": 1},
        })
    );
    let text = home.text(&["sessions", "--since", "2026-01-03"]);
    for word in [
        third.as_str(),
        "2026-01-03 00:00",
        "Little Song",
        "2 missed",
    ] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

#[test]
fn a_session_is_summed_up_by_bar_and_by_hand() {
    let home = Home::new();
    home.library();
    home.session(SONG, NEW_YEAR);
    let run = |at: u64, accuracy: u32| {
        json!({
            "at": at, "speed": 50, "score": 900, "accuracy": accuracy, "best_combo": 9, "stars": 0,
        })
    };
    // The accuracy is the one kept as the run ended, whatever the notes would make of it.
    let from = NEW_YEAR / 1_000;
    let runs = [
        run(from - 100, 11),
        run(from + 14, 87),
        run(from + 7_200, 22),
    ];
    let progress = json!({"version": 1, "stars": 0, "best": {}, "history": runs});
    home.progress(SONG, progress.to_string());
    let name = session_name(SONG, NEW_YEAR);
    let session = &home.json(&["sessions", "show", &name])["session"];
    assert_eq!(session["session"], name);
    assert_eq!(session["counts"]["missed"], 2);
    assert_eq!(session["runs"].as_array().unwrap().len(), 1);
    assert_eq!(session["runs"][0]["accuracy"], 87);
    let counts = |right: u32, late: u32, missed: u32, wrong: u32, early: u32| json!({"right": right, "late": late, "missed": missed, "wrong": wrong, "early": early});
    assert_eq!(
        session["by_bar"],
        json!([
            {
                "bar": "1", "measure": 0,
                "right_hand": counts(1, 0, 0, 0, 0), "left_hand": counts(0, 0, 1, 0, 0),
                "either_hand": counts(0, 0, 0, 1, 0),
            },
            {
                "bar": "2", "measure": 1,
                "right_hand": counts(0, 1, 0, 0, 1), "left_hand": counts(0, 0, 1, 0, 0),
                "either_hand": counts(0, 0, 0, 0, 0),
            },
        ])
    );
    // As the end of a run says them, a key struck too early being a wrong one.
    assert_eq!(
        session["most_missed"],
        json!([
            {"bar": "2", "measure": 1, "missed": 1, "wrong": 1, "late": 1},
            {"bar": "1", "measure": 0, "missed": 1, "wrong": 1, "late": 0},
        ])
    );
    assert!(session.get("notes").is_none(), "they were not asked for");
    let text = home.text(&["sessions", "show", &name]);
    for word in ["Little Song", "87 %", "2 missed", "bar 2", "left hand"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

#[test]
fn a_session_is_told_note_by_note_when_asked() {
    let home = Home::new();
    home.library();
    home.session(SONG, NEW_YEAR);
    let name = session_name(SONG, NEW_YEAR);
    let said = home.json(&["sessions", "show", &name, "--notes"]);
    let notes = said["session"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 6);
    assert_eq!(
        notes[0],
        json!({
            "at": 1_000, "key": 72, "velocity": 80, "bar": "1", "measure": 0, "run": 0, "pass": 0,
            "ms": 500, "hand": "right", "grade": "perfect", "offset": 12,
        })
    );
    assert_eq!(notes[1]["hand"], Value::Null);
    assert_eq!(notes[2]["velocity"], Value::Null);
    assert_eq!(notes[5]["bar"], "2");
    let short = home.text(&["sessions", "show", &name]);
    let long = home.text(&["sessions", "show", &name, "--notes"]);
    assert!(long.starts_with(&short), "{long}");
    assert!(long.lines().count() >= short.lines().count() + 6, "{long}");
}

#[test]
fn a_session_being_recorded_is_read_as_far_as_it_goes() {
    let home = Home::new();
    home.library();
    let path = home.session(SONG, NEW_YEAR);
    let mut file = File::options().append(true).open(path).unwrap();
    // As the window that writes it holds it.
    file.try_lock().unwrap();
    let name = session_name(SONG, NEW_YEAR);
    let missed = |home: &Home| {
        let said = home.json(&["sessions", "show", &name]);
        said["session"]["counts"]["missed"].as_u64().unwrap()
    };
    assert_eq!(missed(&home), 2);
    let more = json!({"note": {
        "at": 14_000, "key": 52, "measure": 3, "ms": 7_000, "hand": "left", "grade": "missed",
    }});
    file.write_all(format!("{more}\n").as_bytes()).unwrap();
    assert_eq!(missed(&home), 3);
    // Cut in the middle of a line, all that comes before it is given, and the rest is said.
    file.write_all(br#"{"note":{"at":15"#).unwrap();
    let said = home.run(&["sessions", "show", &name, "--json"], 0);
    assert_eq!(read(&said.out)["session"]["counts"]["missed"], 3);
    assert!(said.err.contains("1 line"), "{}", said.err);
}

#[test]
fn another_gamme_that_holds_its_folders_is_not_waited_for() {
    let home = Home::new();
    home.library();
    home.session(SONG, NEW_YEAR);
    home.progress(SONG, begun());
    let folders = [
        "data/gamme/library",
        "data/gamme/repositories",
        "data/gamme/sessions",
        "state/gamme/progress",
    ];
    let held = folders.map(|folder| {
        let folder = File::open(home.0.path().join(folder)).unwrap();
        folder.try_lock().unwrap();
        folder
    });
    let since = SystemTime::now();
    for command in LISTS {
        home.text(command);
    }
    home.text(&["pieces", "show", SONG]);
    home.text(&["sessions", "show", &session_name(SONG, NEW_YEAR)]);
    assert!(since.elapsed().unwrap() < Duration::from_secs(20));
    drop(held);
}

#[test]
fn a_damaged_or_newer_file_is_said_and_the_rest_is_given() {
    let home = Home::new();
    home.library();
    let other = "00000000000000000000000a";
    home.write(&format!("data/gamme/library/{other}/piece.json"), "{\"id");
    let lost = "00000000000000000000000b";
    home.write(&format!("data/gamme/repositories/{lost}/about.json"), "no");
    home.session(SONG, NEW_YEAR);
    let sessions = format!("data/gamme/sessions/{SONG}");
    home.write(&format!("{sessions}/5-77-0.jsonl"), "no session\n");
    let newer = r#"{"session":{"version":2,"piece":"a","started":6}}"#;
    home.write(&format!("{sessions}/6-77-0.jsonl"), newer);
    home.progress(SONG, r#"{"version": 1, "stars": 2, "best": 7}"#);
    home.progress(STUDY, r#"{"version": 9, "stars": 3}"#);
    home.write("state/gamme/progress/daily.json", "[]");
    home.write("config/gamme/settings.json", "{\"piano\": 5}");

    let pieces = home.run(&["pieces", "--json"], 0);
    assert!(pieces.err.contains(other), "{}", pieces.err);
    let listed = &read(&pieces.out)["pieces"];
    assert_eq!(listed.as_array().unwrap().len(), 3);
    assert_eq!(listed[0]["stars"], 2);

    let repositories = home.run(&["repositories", "--json"], 0);
    assert!(repositories.err.contains(lost), "{}", repositories.err);
    let listed = &read(&repositories.out)["repositories"];
    assert_eq!(listed.as_array().unwrap().len(), 2);

    let sessions = home.run(&["sessions", "--json"], 0);
    let [damaged, newer] = ["5-77-0", "6-77-0"].map(|name| {
        let said = sessions.err.lines().find(|line| line.contains(name));
        said.unwrap_or_else(|| panic!("{name}: {}", sessions.err))
    });
    assert!(damaged.contains("cannot be read"), "{damaged}");
    assert!(newer.contains("newer"), "{newer}");
    let listed = &read(&sessions.out)["sessions"];
    assert_eq!(listed.as_array().unwrap().len(), 1);
    // Asked for by its name, there is nothing else to give.
    home.run(&["sessions", "show", &format!("{SONG}/5-77-0")], 1);

    let progress = home.run(&["progress", "show", SONG], 0);
    assert!(progress.err.contains("damaged"), "{}", progress.err);
    assert!(progress.out.contains("2 stars"), "{}", progress.out);
    let progress = home.run(&["progress", "show", STUDY], 0);
    assert!(progress.err.contains("newer"), "{}", progress.err);
    assert!(progress.out.contains("3 stars"), "{}", progress.out);

    let goal = home.run(&["goal"], 0);
    assert!(goal.err.contains("daily.json"), "{}", goal.err);
    let settings = home.run(&["settings", "--json"], 0);
    assert!(settings.err.contains("settings.json"), "{}", settings.err);
    assert_eq!(read(&settings.out)["settings"]["touch"], "light");
}

/// `2026-12-31`, `days` after 1970-01-01.
fn date(mut days: i64) -> String {
    let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let mut year = 1970;
    while days >= 365 + i64::from(leap(year)) {
        days -= 365 + i64::from(leap(year));
        year += 1;
    }
    let february = 28 + i64::from(leap(year));
    let months = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 0;
    while days >= months[month] {
        days -= months[month];
        month += 1;
    }
    format!("{year:04}-{:02}-{:02}", month + 1, days + 1)
}

#[test]
fn the_goal_and_the_week_are_told() {
    let home = Home::new();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    // A day ends at four in the morning.
    let today = date((now.as_secs() as i64 - 4 * 3_600).div_euclid(24 * 3_600));
    let daily = json!({
        "version": 1, "goal": 10, "refused": false, "recent": [],
        "days": {today.as_str(): {"ms": 370_000, "goal": 10}, "2020-02-01": {"ms": 61_000}},
    });
    home.write("state/gamme/progress/daily.json", daily.to_string());
    let goal = &home.json(&["goal"])["goal"];
    assert_eq!(goal["minutes"], 10);
    assert_eq!(
        goal["today"],
        json!({"date": today, "played_ms": 370_000, "reached": false})
    );
    assert_eq!(goal["streak"], 1);
    assert_eq!(goal["best_streak"], 1);
    let week = goal["week"].as_array().unwrap();
    assert_eq!(week.len(), 7);
    assert_eq!(week[0]["day"], "Mon");
    let marked: Vec<_> = week.iter().filter(|day| day["mark"] == "today").collect();
    assert_eq!(marked.len(), 1);
    assert_eq!(marked[0]["date"], today);
    assert_eq!(marked[0]["played_ms"], 370_000);
    let text = home.text(&["goal"]);
    assert!(text.contains("6 of 10 minutes today"), "{text}");
    assert!(text.contains("Mon"), "{text}");
    let none = Home::new();
    assert_eq!(none.text(&["goal"]), "No daily goal.\n");
    assert_eq!(none.json(&["goal"])["goal"]["minutes"], Value::Null);
}

#[test]
fn the_settings_are_told() {
    let home = Home::new();
    let kept = json!({
        "piano": "grand", "midi_out": "Digital Piano MIDI 1", "touch": "heavy", "latency_ms": 25,
        "effects": {"strength": "strong", "without": ["wave"]}, "note_names": "syllables",
        "key_names": false, "check_updates": false, "of_a_later_version": 1,
    });
    home.write("config/gamme/settings.json", kept.to_string());
    let colours = r#"{"colours": "gamme", "shade": "light"}"#;
    home.write("state/gamme/appearance.json", colours);
    let settings = &home.json(&["settings"])["settings"];
    let told = |key: &str| settings[key].clone();
    assert_eq!(told("midi_out"), "Digital Piano MIDI 1");
    assert_eq!(told("midi_in"), Value::Null);
    assert_eq!(told("touch"), "heavy");
    assert_eq!(told("latency_ms"), 25);
    let effects = json!({"strength": "strong", "without": ["wave"]});
    assert_eq!(told("effects"), effects);
    assert_eq!(told("note_names"), "syllables");
    assert_eq!(told("key_names"), false);
    assert_eq!(told("check_updates"), false);
    assert_eq!(told("colours"), "gamme");
    assert_eq!(told("shade"), "light");
    let text = home.text(&["settings"]);
    for word in ["Digital Piano MIDI 1", "Heavy", "do ré mi", "25 ms"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

#[test]
fn the_repositories_are_told_gammes_own_first() {
    let home = Home::new();
    home.library();
    let repositories = &home.json(&["repositories"])["repositories"];
    assert_eq!(repositories[0]["own"], true);
    assert_eq!(repositories[0]["pieces"], Value::Null, "never read");
    assert_eq!(
        repositories[1],
        json!({
            "repository": repository(), "name": "Example Études", "address": ADDRESS,
            "own": false, "added": NEW_YEAR, "read": NEW_YEAR + 5_000, "pieces": 2,
            "downloaded": 1,
        })
    );
    let text = home.text(&["repositories"]);
    let line = text.lines().nth(1).unwrap();
    for word in ["Example Études", "example.org/etudes", "1 of 2 pieces"] {
        assert!(line.contains(word), "{word}: {line}");
    }
}

/// The ports themselves are the machine's: `src/cli.rs` tests how they are told.
#[test]
fn the_midi_ports_are_told_whatever_the_machine_has() {
    let home = Home::new();
    let midi = &home.json(&["midi"])["midi"];
    for side in ["inputs", "outputs"] {
        let told = midi.get(side).expect("both sides are there");
        assert!(told.is_null() || told.is_array(), "{midi}");
    }
    assert!(home.text(&["midi"]).contains("MIDI"));
}

#[test]
fn a_wrong_use_is_2_and_what_is_not_there_is_1() {
    let home = Home::new();
    home.library();
    for wrong in [
        &["pieces", "all"][..],
        &["pieces", "--since", "2026-01-01"],
        &["pieces", "show"],
        &["pieces", "show", "../../etc"],
        &["progress"],
        &["sessions", "--since", "yesterday"],
        &["sessions", "--since", "2026-02-30"],
        &["sessions", "--since"],
        &["sessions", "show", SONG],
        &["sessions", "--notes"],
        &["goal", "--jsn"],
    ] {
        let said = home.run(wrong, 2);
        assert!(said.err.starts_with("gamme: "), "{wrong:?}: {}", said.err);
        assert_eq!(said.out, "", "{wrong:?}");
    }
    let nobody = "ffffffffffffffffffffffff";
    for missing in [
        &["pieces", "show", nobody][..],
        &["progress", "show", nobody],
        &["sessions", "--piece", nobody],
        &["sessions", "show", &session_name(SONG, 1)],
    ] {
        let said = home.run(missing, 1);
        assert!(said.err.starts_with("gamme: "), "{missing:?}: {}", said.err);
        assert_eq!(said.out, "", "{missing:?}");
    }
    let help = home.text(&["--help"]);
    for command in LISTS {
        assert!(help.contains(&format!("gamme {}", command[0])), "{help}");
        assert!(home.text(&[command[0], "--help"]).contains("--json"));
    }
}
