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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

    /// A session of `piece` that began at `started`, with what was played in it, last written as it
    /// ended.
    fn session(&self, piece: &str, started: u64) -> PathBuf {
        self.session_by(77, piece, started)
    }

    /// The same, recorded by the process `by`.
    fn session_by(&self, by: u32, piece: &str, started: u64) -> PathBuf {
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
        let path = self.write(
            &format!("data/gamme/sessions/{piece}/{started}-{by}-0.jsonl"),
            lines,
        );
        written(&path, started + 13_000);
        path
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

/// Says that a file or a folder was last written at `ms` since the epoch.
fn written(path: &Path, ms: u64) {
    let at = UNIX_EPOCH + Duration::from_millis(ms);
    File::open(path).unwrap().set_modified(at).unwrap();
}

/// Now, in ms since the epoch.
fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    since.as_millis() as u64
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
const LISTS: [&[&str]; 7] = [
    &["history"],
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
    assert_eq!(home.json(&["sessions"])["sessions"], json!([]));
    assert_eq!(home.json(&["history"])["history"], json!([]));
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

/// `count` bars for two hands, each of 32 notes a hand: too many for four of them to be on a line.
fn dense_score(count: usize) -> String {
    let hand = |staff: usize| {
        let note = |at: usize| {
            let step = ["C", "D", "E", "F"][at % 4];
            format!(
                "<note><pitch><step>{step}</step><octave>{}</octave></pitch><duration>1</duration>\
                 <voice>{staff}</voice><type>32nd</type><staff>{staff}</staff></note>",
                6 - staff,
            )
        };
        (0..32).map(note).collect::<String>()
    };
    let bar = |number: usize| {
        let start = "<attributes><divisions>8</divisions><time><beats>4</beats>\
                     <beat-type>4</beat-type></time><staves>2</staves></attributes>";
        let start = if number == 1 { start } else { "" };
        format!(
            "<measure number=\"{number}\">{start}{}<backup><duration>32</duration></backup>{}\
             </measure>",
            hand(1),
            hand(2),
        )
    };
    let bars: String = (1..=count).map(bar).collect();
    format!(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name/>\
         </score-part></part-list><part id=\"P1\">{bars}</part></score-partwise>"
    )
}

/// `src/learning.rs` tests that the window names the bars it draws, on the same four bars.
#[test]
fn what_comes_next_names_only_the_bars_the_window_draws() {
    let home = Home::new();
    home.piece(SONG, json!({}));
    let score = format!("data/gamme/library/{SONG}/score.musicxml");
    home.write(&score, dense_score(4));
    home.engraved_once();
    let said = home.json(&["progress", "show", SONG]);
    let next = &said["progress"]["parts"]["next"];
    assert_eq!(next["hands"], "the right hand");
    assert_eq!(next["bars"], "bar 1", "the part has four");
}

#[test]
fn a_damaged_detail_of_a_piece_is_said_and_the_rest_is_given() {
    let home = Home::new();
    home.library();
    let damaged = "00000000000000000000000a";
    let details = json!({"title": "Torn Song", "composer": 7, "hands": ["feet"]});
    home.piece(damaged, details);
    let commands: [(&[&str], &str); 3] = [
        (&["pieces"], "pieces"),
        (&["pieces", "show", damaged], "piece"),
        (&["progress", "show", damaged], "progress"),
    ];
    for (command, key) in commands {
        let said = home.run(&[command, &["--json"]].concat(), 0);
        let line = said.err.lines().find(|line| line.contains("composer"));
        let line = line.unwrap_or_else(|| panic!("{command:?} says nothing: {}", said.err));
        assert!(line.contains(damaged) && line.contains("hands"), "{line}");
        assert!(!line.contains("last played"), "{line}");
        assert!(!said.err.contains(SONG), "{}", said.err);
        let told = read(&said.out);
        let told = match &told[key] {
            Value::Array(all) => all.iter().find(|it| it["piece"] == damaged).unwrap(),
            one => one,
        };
        assert_eq!(told["title"], "Torn Song");
        assert_eq!(told.get("composer").unwrap_or(&Value::Null), &Value::Null);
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
            "judged": true, "recording": false, "closed": null,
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
    let session = session_name(SONG, NEW_YEAR);
    let shown: [&[&str]; 3] = [
        &["pieces", "show", SONG],
        &["progress", "show", SONG],
        &["sessions", "show", &session],
    ];
    for command in LISTS.into_iter().chain(shown) {
        let since = Instant::now();
        home.run(command, 0);
        // A change waits for its turn for 5 s.
        let took = since.elapsed();
        assert!(took < Duration::from_secs(4), "gamme {command:?}: {took:?}");
    }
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
    // One value alone costs only itself.
    let kept = r#"{"touch": 7, "latency_ms": 25}"#;
    home.write("config/gamme/settings.json", kept);
    let settings = home.run(&["settings", "--json"], 0);
    assert!(settings.err.contains("touch"), "{}", settings.err);
    assert!(!settings.err.contains("latency"), "{}", settings.err);
    assert_eq!(read(&settings.out)["settings"]["latency_ms"], 25);
}

#[test]
fn a_library_that_cannot_be_read_is_said_where_its_titles_miss() {
    let home = Home::new();
    home.session(SONG, NEW_YEAR);
    home.write("data/gamme/library", "not a folder");
    let said = home.run(&["sessions", "--json"], 0);
    assert!(said.err.contains("library"), "{}", said.err);
    assert_eq!(read(&said.out)["sessions"][0]["title"], Value::Null);
}

/// What the window puts back and sweeps as it starts (`src/shelf.rs` tests that it does).
#[test]
fn what_a_crash_left_to_repair_is_left_as_it_is() {
    let home = Home::new();
    home.library();
    long_song(&home);
    home.engraved_once();
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    let ended = ended.id();
    let library = home.0.path().join("data/gamme/library");
    let progress = home.0.path().join("state/gamme/progress");
    let day = now() - 24 * HOUR;
    // A piece whose removal was cut, with its progress.
    let removing = library.join(format!(".removing-{STUDY}-{ended}-0"));
    fs::rename(library.join(STUDY), removing).unwrap();
    let forgotten = format!("{STUDY}.json.forgotten-{ended}-0");
    fs::write(progress.join(forgotten), begun()).unwrap();
    // What is left of a removal, of an import, and of Verovio's resources.
    let cache = home.0.path().join("cache/gamme");
    for folder in [
        library.join(format!(".removed-{SONG}-{ended}-0")),
        library.join(format!(".import-{SONG}-{ended}-1")),
        cache.join(format!(".verovio-1.0.{ended}")),
    ] {
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("half"), "x").unwrap();
        written(&folder, day);
    }
    // Each run looks whether anything changed.
    for command in LISTS {
        home.text(command);
    }
    let away = format!("{}/study-1", repository());
    home.text(&["pieces", "show", &away]);
    let said = home.run(&["progress", "show", SONG, "--json"], 0);
    assert_eq!(read(&said.out)["progress"]["stars"], 1);
    let pieces = &home.json(&["pieces"])["pieces"];
    let here = pieces.as_array().unwrap().iter();
    let here: Vec<_> = here.filter(|piece| piece["downloaded"] == true).collect();
    assert_eq!(here.len(), 1, "the piece is not put back");
}

/// What the library says of a file is not what decides whether it is engraved.
#[test]
fn a_score_kept_as_another_kind_writes_nothing_in_the_cache() {
    let home = Home::new();
    home.piece(SONG, json!({"kind": "midi"}));
    let said = home.run(&["progress", "show", SONG, "--json"], 0);
    assert!(said.err.contains("parts"), "{}", said.err);
    assert_eq!(read(&said.out)["progress"]["parts"], Value::Null);
}

/// A run that ended at `at`, in ms since the epoch, over the whole piece with both hands.
fn run_at(at: u64, score: u64) -> Value {
    json!({
        "at": at / 1_000, "speed": 50, "score": score, "accuracy": 87, "best_combo": 9,
        "stars": 1, "waited": false, "aided": true, "whole": true, "both": true,
    })
}

/// The progress those runs left, saved at `saved`.
fn runs_kept(home: &Home, piece: &str, runs: &[Value], saved: u64) {
    let best = runs.iter().map(|run| run["score"].as_u64().unwrap()).max();
    let progress = json!({
        "version": 1, "stars": 1, "best": {"50": best}, "history": runs,
        "ladder": {"1-4": [0, 1]},
    });
    let path = format!("state/gamme/progress/{piece}.json");
    written(&home.write(&path, progress.to_string()), saved);
}

/// The days kept, saved at `saved`.
fn days_kept(home: &Home, days: Value, saved: u64) {
    let daily = json!({"version": 1, "goal": 10, "refused": false, "recent": [], "days": days});
    let path = "state/gamme/progress/daily.json";
    written(&home.write(path, daily.to_string()), saved);
}

/// What each entry of a history is, in its order.
fn kinds(said: &Value) -> Vec<&str> {
    let entries = said["history"].as_array().unwrap().iter();
    entries.map(|it| it["kind"].as_str().unwrap()).collect()
}

fn ids(said: &Value) -> Vec<&str> {
    let entries = said["history"].as_array().unwrap().iter();
    entries.map(|it| it["id"].as_str().unwrap()).collect()
}

/// The one entry of this kind.
fn only<'a>(said: &'a Value, kind: &str) -> &'a Value {
    let entries = said["history"].as_array().unwrap().iter();
    let those: Vec<_> = entries.filter(|it| it["kind"] == kind).collect();
    assert_eq!(those.len(), 1, "{kind}: {said:#}");
    those[0]
}

#[test]
fn all_that_was_played_with_nobody_listening_is_in_the_history() {
    let home = Home::new();
    home.library();
    home.session(SONG, NEW_YEAR);
    home.session(STUDY, NEW_YEAR + 24 * HOUR);
    let saved = NEW_YEAR + 15_000;
    runs_kept(&home, SONG, &[run_at(NEW_YEAR + 14_000, 900)], saved);
    let days = json!({"2026-01-01": {"ms": 600_000, "goal": 10}});
    days_kept(&home, days, saved);

    let all = home.json(&["history"]);
    // The day ends at four in the morning of the next one.
    assert_eq!(
        kinds(&all),
        ["session", "run", "stars", "best", "session", "day"]
    );
    let mut each = ids(&all);
    each.sort_unstable();
    each.dedup();
    assert_eq!(each.len(), 6, "{each:?}");
    let session = session_name(SONG, NEW_YEAR);
    let first = &all["history"][0];
    assert_eq!(first["session"], session);
    assert_eq!(first["at"], NEW_YEAR);
    assert_eq!(first["ended"], NEW_YEAR + 13_000);
    assert_eq!(first["recording"], false);
    let mut run = only(&all, "run").clone();
    assert!(run.as_object_mut().unwrap().remove("id").is_some());
    assert_eq!(
        run,
        json!({
            "kind": "run", "at": NEW_YEAR + 14_000, "piece": SONG, "title": "Little Song",
            "session": session, "hands": "both", "bars": ["1", "2"],
            "ended": NEW_YEAR + 14_000, "speed": 50, "score": 900, "accuracy": 87,
            "best_combo": 9, "stars": 1, "waited": false, "falling_notes": true, "whole": true,
            "both_hands": true,
        })
    );
    let best = only(&all, "best");
    assert_eq!(
        (&best["speed"], &best["score"], &best["before"]),
        (&json!(50), &json!(900), &Value::Null)
    );
    assert_eq!(only(&all, "stars")["stars"], 1);
    let day = only(&all, "day");
    assert_eq!(day["at"], Value::Null, "no moment is made up");
    assert_eq!(day["date"], "2026-01-01");
    assert_eq!(day["played_ms"], 600_000);
    assert_eq!(day["minutes"], 10);
    assert_eq!(day["reached"], true);
    // What has no time is said here too, with the pieces to look at.
    assert_eq!(
        all["undated"],
        json!({
            "kinds": ["steps", "reading"], "command": "gamme progress show", "pieces": [SONG],
        })
    );

    let later = home.json(&["history", "--since", "2026-01-02"]);
    assert_eq!(kinds(&later), ["session", "day"]);
    assert_eq!(later["undated"]["pieces"], json!([]));
    let text = home.text(&["history"]);
    for word in ["2026-01-01 00:00", "Little Song", "87 %", "900", "10 min"] {
        assert!(text.contains(word), "{word}: {text}");
    }
}

/// Makes a session one that marks its end, with these lines after the rest, last written at `at`.
fn ending(path: &Path, more: &[Value], at: u64) {
    let text = fs::read_to_string(path).unwrap();
    let (first, rest) = text.split_once('\n').unwrap();
    let mut first: Value = serde_json::from_str(first).unwrap();
    first["session"]["ends"] = json!(true);
    let more: String = more.iter().map(|line| format!("{line}\n")).collect();
    fs::write(path, format!("{first}\n{rest}{more}")).unwrap();
    written(path, at);
}

#[test]
fn what_was_kept_with_its_moment_is_in_the_history_at_that_moment() {
    let home = Home::new();
    home.library();
    // Two windows on the same piece: only the session says that the run is its own.
    let path = home.session_by(77, SONG, NEW_YEAR);
    home.session_by(78, SONG, NEW_YEAR + 5_000);
    let ended = NEW_YEAR + 14_000;
    let lines = [
        json!({"run": {"at": 14_000, "run": 0, "ended": ended / 1_000}}),
        json!({"end": {"at": 90_000}}),
    ];
    ending(&path, &lines, NEW_YEAR + 90_000);
    let run = run_at(ended, 900);
    let progress = json!({
        "version": 1, "stars": 1, "best": {"50": 900}, "history": [run],
        "ladder": {"1-4": [0, 1]}, "reading": {"1-4": {"right": [7, 8]}},
        "times": {
            "steps": {"1-4": {"0": NEW_YEAR + 20_000, "1": NEW_YEAR + 30_000}},
            "reading": {"1-4": {"right": [7, 8, NEW_YEAR + 40_000]}},
        },
        "ways": [{
            "at": ended / 1_000, "speed": 50, "score": 900, "hands": "left",
            "bars": [[1, 3], "3a"],
        }],
    });
    let saved = NEW_YEAR + 50_000;
    let kept = format!("state/gamme/progress/{SONG}.json");
    written(&home.write(&kept, progress.to_string()), saved);
    let reached = NEW_YEAR + 45_000;
    let day = json!({"ms": 600_000, "goal": 10, "reached": {"10": reached}});
    days_kept(&home, json!({"2026-01-01": day}), saved);

    let all = home.json(&["history"]);
    let run = only(&all, "run");
    assert_eq!(run["session"], session_name(SONG, NEW_YEAR));
    assert_eq!(run["hands"], "left");
    assert_eq!(run["bars"], json!(["1", "2", "3", "3a"]));
    assert_eq!(run["id"], format!("run:{SONG}/{}", ended / 1_000));
    let entries = all["history"].as_array().unwrap().iter();
    let steps: Vec<_> = entries.filter(|it| it["kind"] == "step").collect();
    assert_eq!(
        steps,
        [(0, 20_000), (1, 30_000)]
            .map(|(step, at)| json!({
                "kind": "step", "id": format!("step:{SONG}/1-4/{step}"), "at": NEW_YEAR + at,
                "piece": SONG, "title": "Little Song", "passage": "1-4", "step": step,
            }))
            .iter()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        *only(&all, "reading"),
        json!({
            "kind": "reading", "id": format!("reading:{SONG}/1-4/right/{}", NEW_YEAR + 40_000),
            "at": NEW_YEAR + 40_000, "piece": SONG, "title": "Little Song", "passage": "1-4",
            "hand": "right", "right": 7, "of": 8,
        })
    );
    let day = only(&all, "day");
    assert_eq!((&day["at"], &day["reached"]), (&Value::Null, &json!(true)));
    assert_eq!(day["reached_at"], reached);
    assert_eq!(all["undated"]["pieces"], json!([]), "all of it has a time");
    let shown = home.json(&["sessions", "show", &session_name(SONG, NEW_YEAR)]);
    assert_eq!(shown["session"]["closed"], true);
    assert_eq!(shown["session"]["runs"][0]["score"], 900);
    let text = home.text(&["history"]);
    for words in [
        "step 2 of bars 1-4 passed",
        "7 of 8 right",
        "reached at 2026-01-01 00:00",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
}

#[test]
fn a_session_is_said_to_be_cut_only_when_its_gamme_marks_the_end_of_those_it_closes() {
    let home = Home::new();
    home.library();
    let closed = |home: &Home| {
        let said = home.json(&["history"]);
        let session = only(&said, "session");
        assert_eq!(session["ended"], NEW_YEAR + 13_000, "its last note");
        (session["recording"].clone(), session["closed"].clone())
    };
    let me = std::process::id();
    let path = home.session_by(me, SONG, NEW_YEAR);
    let over = json!(false);
    // Of an older Gamme.
    assert_eq!(closed(&home), (over.clone(), Value::Null));
    assert!(!home.text(&["sessions"]).contains("cut short"));
    ending(&path, &[], NEW_YEAR + 13_000);
    let file = File::options().append(true).open(&path).unwrap();
    file.try_lock().unwrap();
    assert_eq!(closed(&home), (json!(true), Value::Null), "it goes on");
    drop(file);
    assert_eq!(closed(&home), (over.clone(), json!(false)));
    assert!(home.text(&["sessions"]).contains("cut short"));
    ending(&path, &[json!({"end": {"at": 14_000}})], NEW_YEAR + 14_000);
    assert_eq!(closed(&home), (over, json!(true)));
}

#[test]
fn a_session_a_crash_cut_is_in_the_history_up_to_its_last_line() {
    let home = Home::new();
    home.library();
    let path = home.session(SONG, NEW_YEAR);
    let mut file = File::options().append(true).open(&path).unwrap();
    file.write_all(br#"{"note":{"at":15"#).unwrap();
    drop(file);
    written(&path, NEW_YEAR + 15_000);
    // It began before that moment and was cut after it.
    let since = (NEW_YEAR + 10_000).to_string();
    let said = home.run(&["history", "--since", &since, "--json"], 0);
    assert!(said.err.contains("1 line"), "{}", said.err);
    let said = read(&said.out);
    let session = only(&said, "session");
    assert_eq!(session["started"], NEW_YEAR);
    assert_eq!(session["ended"], NEW_YEAR + 13_000);
    assert_eq!(session["counts"]["missed"], 2);
    assert_eq!(session["recording"], false);
}

#[test]
fn two_calls_in_a_row_around_a_session_being_recorded_miss_nothing() {
    let home = Home::new();
    home.library();
    // Long ago, so that only when it was written tells that there is more.
    let started = now() - 2 * HOUR;
    let me = std::process::id();
    let path = home.session_by(me, SONG, started);
    let mut file = File::options().append(true).open(&path).unwrap();
    file.try_lock().unwrap();

    let before = now();
    let first = home.json(&["history"]);
    let session = only(&first, "session").clone();
    assert_eq!(session["recording"], true);
    assert_eq!(session["counts"]["missed"], 2);
    let next = first["next"].as_u64().unwrap();
    // It is told again until it has ended, whether or not anything more is written.
    assert!(next <= started + 13_000 && next < before, "{next}");
    let listed = home.json(&["sessions"]);
    assert_eq!(listed["sessions"][0]["recording"], true);

    // What was played before that answer is written after it.
    let more = json!({"note": {
        "at": 13_500, "key": 52, "measure": 3, "ms": 7_000, "hand": "left", "grade": "missed",
    }});
    file.write_all(format!("{more}\n").as_bytes()).unwrap();
    runs_kept(&home, SONG, &[run_at(started + 14_000, 900)], now());
    file.unlock().unwrap();
    drop(file);

    for since in [next, before] {
        let since = since.to_string();
        let second = home.json(&["history", "--since", &since]);
        let again = only(&second, "session");
        assert_eq!(again["id"], session["id"]);
        assert_eq!(again["recording"], false);
        assert_eq!(again["counts"]["missed"], 3);
        assert_eq!(only(&second, "run")["session"], again["session"]);
        let listed = home.json(&["sessions", "--since", &since]);
        assert_eq!(listed["sessions"][0]["counts"]["missed"], 3);
        assert!(listed["next"].as_u64().unwrap() > next);
        // The same again, with the same names.
        let third = home.json(&["history", "--since", &since]);
        assert_eq!(ids(&third), ids(&second));
    }
    let after = (now() + HOUR).to_string();
    assert_eq!(kinds(&home.json(&["history", "--since", &after])), [""; 0]);
}

/// A file is written, then put in place: an answer in between sees nothing of it.
#[test]
fn what_was_put_in_place_just_after_an_answer_is_in_the_next_one() {
    let home = Home::new();
    home.library();
    let next = |command: &str| {
        let said = home.json(&[command]);
        said["next"].as_u64().unwrap().to_string()
    };
    let (history, sessions) = (next("history"), next("sessions"));
    let answered = now();
    let path = home.session(SONG, answered - 2 * HOUR);
    written(&path, answered - 30_000);
    let said = home.json(&["history", "--since", &history]);
    assert_eq!(kinds(&said), ["session"], "it is missed");
    let said = home.json(&["sessions", "--since", &sessions]);
    assert_eq!(said["sessions"].as_array().unwrap().len(), 1);
}

/// The window puts it back at its next start, and the file is as old as before.
#[test]
fn the_runs_of_a_progress_put_back_after_a_crash_are_in_the_next_answer() {
    let home = Home::new();
    home.library();
    let saved = NEW_YEAR + 15_000;
    runs_kept(&home, SONG, &[run_at(NEW_YEAR + 14_000, 900)], saved);
    let progress = home.0.path().join("state/gamme/progress");
    let path = progress.join(format!("{SONG}.json"));
    let aside = progress.join(format!("{SONG}.json.forgotten-77-0"));
    fs::rename(&path, &aside).unwrap();
    let first = home.json(&["history"]);
    assert_eq!(kinds(&first), [""; 0]);
    fs::rename(&aside, &path).unwrap();
    let next = first["next"].to_string();
    let second = home.json(&["history", "--since", &next]);
    assert_eq!(only(&second, "run")["score"], 900);
    let after = second["next"].as_u64().unwrap();
    assert!(after > saved, "it is no longer waited for");
}

/// A session's times leave out those the computer slept: what its notes say of a moment is of another.
#[test]
fn a_run_of_a_session_the_computer_slept_in_has_no_hands_nor_bars() {
    let home = Home::new();
    home.library();
    let path = home.session(SONG, NEW_YEAR);
    written(&path, NEW_YEAR + 13_000 + 600_000);
    let run = run_at(NEW_YEAR + 14_000, 900);
    runs_kept(&home, SONG, &[run], NEW_YEAR + 15_000);
    let said = home.json(&["history"]);
    let run = only(&said, "run");
    assert_eq!(run["session"], session_name(SONG, NEW_YEAR));
    assert_eq!((&run["hands"], &run["bars"]), (&Value::Null, &Value::Null));
}

/// The first run kept that earned them may not be the first that did.
#[test]
fn the_stars_are_not_dated_once_runs_may_be_gone() {
    let home = Home::new();
    home.library();
    let runs: Vec<Value> = (0..200)
        .map(|n| run_at(NEW_YEAR + n * 60_000, 500))
        .collect();
    runs_kept(&home, SONG, &runs, NEW_YEAR + 10 * HOUR);
    let said = home.json(&["history"]);
    let stars = kinds(&said).into_iter().filter(|kind| *kind == "stars");
    assert_eq!(stars.count(), 0, "a run is said to have won them");
}

#[test]
fn a_run_that_two_sessions_may_have_is_given_to_none() {
    let home = Home::new();
    home.library();
    // Two windows on the same piece.
    home.session_by(77, SONG, NEW_YEAR);
    home.session_by(78, SONG, NEW_YEAR + 5_000);
    let run = run_at(NEW_YEAR + 14_000, 900);
    runs_kept(&home, SONG, &[run], NEW_YEAR + 15_000);
    let said = home.json(&["history"]);
    let run = only(&said, "run");
    for unknown in ["session", "hands", "bars"] {
        assert_eq!(run[unknown], Value::Null, "{unknown}");
    }
    assert_eq!(run["accuracy"], 87);
    let shown = home.json(&["sessions", "show", &session_name(SONG, NEW_YEAR)]);
    assert_eq!(shown["session"]["runs"], json!([]));
}

#[test]
fn a_best_score_is_dated_only_by_the_runs_that_tell() {
    let home = Home::new();
    home.library();
    let run = |n: u64, score: u64| run_at(NEW_YEAR + n * 60_000, score);
    let bests = |home: &Home| -> Vec<(Value, Value)> {
        let said = home.json(&["history"]);
        let entries = said["history"].as_array().unwrap().iter();
        let bests = entries.filter(|it| it["kind"] == "best");
        bests
            .map(|it| (it["score"].clone(), it["before"].clone()))
            .collect()
    };
    let few = [run(0, 500), run(1, 700), run(2, 600), run(3, 900)];
    runs_kept(&home, SONG, &few, NEW_YEAR + HOUR);
    let told = |score: u64, before: Value| (json!(score), before);
    assert_eq!(
        bests(&home),
        [
            told(500, Value::Null),
            told(700, json!(500)),
            told(900, json!(700)),
        ]
    );
    // Of 200, some may be gone: which run beat what is only known of the best there is.
    let mut most: Vec<Value> = (0..199).map(|n| run(n, 500 + n % 2)).collect();
    most.push(run(199, 900));
    runs_kept(&home, SONG, &most, NEW_YEAR + 10 * HOUR);
    assert_eq!(bests(&home), [told(900, Value::Null)]);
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
        "piano": "salamander-grand", "midi_out": "Digital Piano MIDI 1", "touch": "heavy", "latency_ms": 25,
        "effects": {"strength": "strong", "without": ["wave"]}, "note_names": "syllables",
        "key_names": false, "hands": false, "check_updates": false, "of_a_later_version": 1,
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
    assert_eq!(told("hands"), false);
    // A build made by hand follows none, CI's own follow theirs.
    let channel = settings.get("channel").expect("it is told");
    assert!(channel.is_null() || channel.is_string(), "{channel}");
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
        &["history", "--notes"],
        &["history", "--since", "today"],
        &["history", "show"],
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
