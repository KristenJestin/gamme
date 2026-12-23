//! The process a score is engraved in: Gamme started again with [`ARGUMENT`], one for each score. A
//! fault of the engraver, work that never ends or memory that fills up ends that process, and the
//! window says that the score cannot be drawn.
//!
//! - **It is this very build**: `/proc/self/exe` is the file this process runs from, even once an
//!   update has put another in its place or when `gamme` is a link.
//! - **It speaks through its standard input**, a socket: the score goes in, the answer comes back.
//!   What Verovio prints is never taken for a part of the answer.
//! - **It is held** to some memory by the system, to some time by who waits for it, and killed in
//!   every case once it has answered. It dies with Gamme too, however Gamme ends.
//! - **Its answer is not trusted**: bounded as it comes, whole or refused, and [`checked`].
//!
//! It opens no window, and neither reads nor writes anything of the player's: only Verovio's resources
//! in the cache folder.

use std::collections::HashMap;
use std::io::{self, BufRead as _, BufReader, BufWriter, ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::curl::die_with_parent;
use crate::engraver::{self, Engraved, Event, Layout};
use crate::piece_file::Kind;

/// What Gamme starts itself again with. Not for a player: `--help` does not name it, and it is an
/// unknown argument to who types it.
pub const ARGUMENT: &str = "--engrave-one-score";

/// The stack a score is engraved on: Verovio goes down a score one call inside another, and its
/// regular expressions down a text one character inside another (`piece_file.rs` bounds both).
const STACK: usize = 32 * 1024 * 1024;

/// How much goes through the socket at once.
const CHUNK: usize = 64 * 1024;

/// What the process of a score may take.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The addresses it may map, in bytes: its memory, and Gamme's own code.
    pub memory: u64,
    /// From its start to the end of its answer.
    pub time: Duration,
    /// The longest answer read, in bytes.
    pub answer: u64,
}

/// Measured on a release build: the largest piece Gamme publishes takes less than 256 MiB and half a
/// second; a piano piece of 64 000 notes over 2 000 measures, less than 2 GiB and 31 s; an orchestra's
/// 72 000 notes, less than 2 GiB and 17 s. 1 GiB refused both. The time leaves room for a slower
/// computer, and the longest answer of the three is 67 MB.
impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 2 << 30,
            #[cfg(not(test))]
            time: Duration::from_secs(120),
            #[cfg(test)]
            time: tests::time(),
            answer: 256 << 20,
        }
    }
}

/// Why a score has no answer from its process.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// It ended without a whole answer, or gave one that makes no sense. Rust ends a process whose
    /// memory is full as a crash does: it may be that too.
    Stopped,
    Late,
    Full,
    TooLarge,
    NotStarted(String),
    /// Nobody waits for it any more ([`Left`]).
    Left,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This score cannot be drawn: ")?;
        match self {
            Self::Stopped => f.write_str("Gamme failed on it, or it needs too much memory."),
            Self::Late => f.write_str("it takes too long."),
            Self::Full => f.write_str("it needs too much memory."),
            Self::TooLarge => f.write_str("it is too large."),
            Self::NotStarted(why) => write!(f, "the program that draws it did not start ({why})."),
            Self::Left => f.write_str("it was left."),
        }
    }
}

/// Says that a score is no longer waited for: its process ends at once, or never starts.
#[derive(Clone, Debug, Default)]
pub struct Left(Arc<Mutex<Waiting>>);

#[derive(Debug, Default)]
struct Waiting {
    left: bool,
    /// Our end of the socket of the process under way.
    on: Option<UnixStream>,
}

impl Left {
    pub fn leave(&self) {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.left = true;
        if let Some(socket) = waiting.on.take() {
            // Who waits for the answer sees its end, and kills the process.
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }

    fn wait_on(&self, socket: Option<UnixStream>) -> Result<(), Fault> {
        let mut waiting = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.on = socket.filter(|_| !waiting.left);
        match waiting.left {
            true => Err(Fault::Left),
            false => Ok(()),
        }
    }
}

/// What the process is asked, on the first line; the score is the rest.
#[derive(Debug, Serialize, Deserialize)]
struct Asked {
    kind: Kind,
    layout: Layout,
    cache: Option<PathBuf>,
}

#[derive(Serialize, Deserialize)]
enum Answer {
    Drawn(Box<Engraved>),
    /// The score is refused, and why.
    Refused(String),
    /// The memory it may take was not enough.
    Full,
}

/// A process that is over once this goes, whatever it was doing.
struct Held(Child);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Engraves `score` in a process of its own, `command` ([`again`]), held to `limits`; the refusal of
/// a score is an answer as another. Blocking.
pub fn engrave(
    mut command: Command,
    limits: Limits,
    cache: Option<&Path>,
    (kind, score, layout): (Kind, &str, Layout),
    left: &Left,
) -> Result<engraver::Result<Engraved>, Fault> {
    if cache.is_some_and(|cache| cache.to_str().is_none()) {
        return Ok(Err("the cache folder's path is not UTF-8".into()));
    }
    let until = Instant::now() + limits.time;
    let not_started = |error: io::Error| Fault::NotStarted(error.to_string());
    let (ours, its_own) = UnixStream::pair().map_err(not_started)?;
    let asked = Asked {
        kind,
        layout,
        cache: cache.map(Path::to_owned),
    };
    let mut asked = serde_json::to_vec(&asked).map_err(|error| not_started(error.into()))?;
    asked.push(b'\n');
    command.stdin(OwnedFd::from(its_own)).stdout(Stdio::null());
    // The thread that starts it is the one that waits for it, as this asks.
    die_with_parent(&mut command);
    hold(&mut command, limits.memory);
    left.wait_on(Some(ours.try_clone().map_err(not_started)?))?;
    let process = Held(command.spawn().map_err(not_started)?);
    // It holds the other end of the socket, whose closing is the end of the answer.
    drop(command);
    let answer = tell(&ours, &asked, until)
        .and_then(|()| tell(&ours, score.as_bytes(), until))
        .and_then(|()| {
            ours.shutdown(std::net::Shutdown::Write)
                .map_err(|_| Fault::Stopped)
        })
        .and_then(|()| hear(&ours, limits.answer, until));
    drop(process);
    // Left, it was cut short: that is no fault of the score's.
    left.wait_on(None)?;
    match serde_json::from_slice(&answer?).map_err(|_| Fault::Stopped)? {
        Answer::Drawn(engraved) => checked(*engraved).map(Ok).ok_or(Fault::Stopped),
        Answer::Refused(why) => Ok(Err(why)),
        Answer::Full => Err(Fault::Full),
    }
}

/// Gamme, to be started again as the process of a score.
#[cfg(not(test))]
pub fn again() -> Command {
    let mut command = Command::new("/proc/self/exe");
    command.arg0("gamme").arg(ARGUMENT);
    command
}

/// In the tests, their own program again, as the one of them that is that process.
#[cfg(test)]
pub fn again() -> Command {
    let mut command = Command::new("/proc/self/exe");
    command
        .arg0("gamme")
        .args(["--exact", "score_process::tests::the_process_of_a_score"])
        .env(tests::PROCESS, "1");
    command
}

/// Holds `command`'s process to `most` bytes of addresses: past them it is given no more, and ends.
fn hold(command: &mut Command, most: u64) {
    // SAFETY: these are system calls, async-signal-safe; `limit` is the child's own.
    unsafe {
        command.pre_exec(move || {
            let mut limit = libc::rlimit {
                rlim_cur: 0,
                rlim_max: 0,
            };
            if libc::getrlimit(libc::RLIMIT_AS, &mut limit) == -1 {
                return Err(io::Error::last_os_error());
            }
            limit.rlim_max = limit.rlim_max.min(most);
            limit.rlim_cur = limit.rlim_max;
            if libc::setrlimit(libc::RLIMIT_AS, &limit) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

fn left_until(until: Instant) -> Result<Duration, Fault> {
    until
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or(Fault::Late)
}

/// What an error of the socket says of the process; nothing when it is to be tried again.
fn said_by(error: io::Error) -> Result<(), Fault> {
    match error.kind() {
        ErrorKind::Interrupted => Ok(()),
        ErrorKind::WouldBlock | ErrorKind::TimedOut => Err(Fault::Late),
        _ => Err(Fault::Stopped),
    }
}

/// A chunk at a time, for the time left to be read again: the process may read none of it.
fn tell(mut socket: &UnixStream, bytes: &[u8], until: Instant) -> Result<(), Fault> {
    for mut chunk in bytes.chunks(CHUNK) {
        while !chunk.is_empty() {
            socket
                .set_write_timeout(Some(left_until(until)?))
                .map_err(|_| Fault::Stopped)?;
            match socket.write(chunk) {
                Ok(0) => return Err(Fault::Stopped),
                Ok(told) => chunk = &chunk[told..],
                Err(error) => said_by(error)?,
            }
        }
    }
    Ok(())
}

/// All the process says until it closes its end, `most` bytes at most.
fn hear(mut socket: &UnixStream, most: u64, until: Instant) -> Result<Vec<u8>, Fault> {
    let mut heard = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        socket
            .set_read_timeout(Some(left_until(until)?))
            .map_err(|_| Fault::Stopped)?;
        match socket.read(&mut chunk) {
            Ok(0) => return Ok(heard),
            Ok(read) if (heard.len() + read) as u64 > most => return Err(Fault::TooLarge),
            Ok(read) => heard.extend_from_slice(&chunk[..read]),
            Err(error) => said_by(error)?,
        }
    }
}

/// What was engraved, when it is what the rest of Gamme takes for granted.
fn checked(engraved: Engraved) -> Option<Engraved> {
    // Far more than any piece lasts, in milliseconds as in quarter notes.
    let timed = |at: f64| at.is_finite() && at.abs() < 1e12;
    let events = &engraved.events;
    let sound = !engraved.pages.is_empty()
        && events.is_sorted_by(|a, b| a.qstamp <= b.qstamp)
        && sounds_bounded(events)
        && events.iter().all(|it| timed(it.tstamp) && timed(it.qstamp))
        && engraved.fingers.values().all(|it| (1..=5).contains(it))
        && engraved
            .spelled
            .values()
            .all(|it| it.letter < 7 && (-2..=2).contains(&it.alter))
        && engraved
            .written
            .values()
            .all(|it| it.key.is_none_or(|key| key < 128));
    sound.then_some(engraved)
}

/// Whether the notes that sound, counted again at each event, are as few as a piece's: the score keeps
/// them all (`score.rs`), and notes that never stop would fill the memory of the window.
fn sounds_bounded(events: &[Event]) -> bool {
    /// Many times those of the largest score that is opened, and some hundreds of MB.
    const MOST: usize = 1 << 24;
    let mut sounding: HashMap<&str, usize> = HashMap::new();
    let (mut now, mut all) = (0, 0_usize);
    for event in events {
        for id in &event.off {
            now -= sounding.remove(id.as_str()).unwrap_or(0);
        }
        for id in &event.on {
            *sounding.entry(id).or_default() += 1;
        }
        now += event.on.len();
        all = all.saturating_add(now);
    }
    all <= MOST
}

/// The process itself, from [`ARGUMENT`] to its end.
pub fn run() -> ExitCode {
    let Some(socket) = socket() else {
        eprintln!("gamme: unknown argument {ARGUMENT} (see gamme --help)");
        return ExitCode::from(2);
    };
    let answered = asked(&socket)
        .map(|(asked, score)| answer(asked, score))
        .and_then(|answer| give(&socket, &answer));
    match answered {
        // At once: what the engraver holds goes with the process.
        // SAFETY: it ends the process, and nothing is left to be written.
        Ok(()) => unsafe { libc::_exit(0) },
        Err(_) => ExitCode::FAILURE,
    }
}

/// The socket on the standard input; none when that is something else: a player typed the argument.
fn socket() -> Option<UnixStream> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().ok()?);
    socket.peer_addr().ok()?;
    // When the computer itself runs out of memory, the system ends this process before any other:
    // never the window, nor another program. Before the call below, which gives the file to root.
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    // Ended on a fault, it leaves no copy of its memory, 2 GiB at most, for the system to keep.
    // SAFETY: a system call on this process alone.
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) };
    Some(socket)
}

fn asked(socket: &UnixStream) -> io::Result<(Asked, String)> {
    let mut socket = BufReader::new(socket);
    let mut asked = String::new();
    socket.read_line(&mut asked)?;
    let mut score = String::new();
    socket.read_to_string(&mut score)?;
    Ok((serde_json::from_str(&asked)?, score))
}

fn answer(asked: Asked, score: String) -> Answer {
    let engraved = std::thread::Builder::new()
        .name("engraver".into())
        .stack_size(STACK)
        .spawn(move || {
            engraver::engrave_here(asked.cache.as_deref(), asked.kind, &score, &asked.layout)
        })
        .map(std::thread::JoinHandle::join);
    match engraved {
        Ok(Ok(Ok(engraved))) => Answer::Drawn(engraved.into()),
        Ok(Ok(Err(why))) => refusal(why),
        // It panicked, and said so: as a crash.
        Ok(Err(_)) => std::process::abort(),
        Err(_) => Answer::Full,
    }
}

fn refusal(why: String) -> Answer {
    // C++'s word for a memory that is full, from an exception Verovio let through.
    match why.contains("bad_alloc") {
        true => Answer::Full,
        false => Answer::Refused(why),
    }
}

fn give(socket: &UnixStream, answer: &Answer) -> io::Result<()> {
    let mut socket = BufWriter::with_capacity(CHUNK, socket);
    serde_json::to_writer(&mut socket, answer)?;
    socket.flush()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, VisualTestContext, Window, div, px, size,
    };

    use super::{
        Answer, Fault, Left, Limits, again, answer, asked, checked, give, refusal, socket,
    };
    use crate::engraver::{Engraved, Engraver, Event, Layout, Spelled};
    use crate::midi_in::MidiIn;
    use crate::midi_out::testing::FakePorts;
    use crate::piece_file::Kind;
    use crate::play_screen::{Opening, PlayScreen};
    use crate::timeline::Written;
    use crate::{pixel, theme};

    /// Says to [`the_process_of_a_score`] that it is one.
    pub const PROCESS: &str = "GAMME_TEST_PROCESS_OF_A_SCORE";

    const FAILED: &str =
        "This score cannot be drawn: Gamme failed on it, or it needs too much memory.";

    /// Says to a test that it is run again, in a home of its own: this folder.
    const INSIDE: &str = "GAMME_TEST_SCORE_PROCESS_INSIDE";

    /// How long a score may take: two minutes, as for the player, but where a test waits for its end.
    pub fn time() -> Duration {
        Duration::from_secs(match std::env::var_os(INSIDE) {
            Some(_) => 10,
            None => 120,
        })
    }

    /// Not a test: what [`again`] starts. A score that asks for a fault ([`faulty`]) gets it, and
    /// goes on after it when nothing ended the process.
    #[test]
    fn the_process_of_a_score() {
        if std::env::var_os(PROCESS).is_none() {
            return;
        }
        let socket = socket().unwrap();
        let (asked, score) = asked(&socket).unwrap();
        let wanted = score.split_once("<!--fault ").and_then(|(_, rest)| {
            let (wanted, _) = rest.split_once("-->")?;
            let (fault, note) = wanted.split_once(' ')?;
            Some((fault.to_owned(), PathBuf::from(note)))
        });
        let mut cut = false;
        if let Some((fault, note)) = wanted {
            let written = note.with_extension("new");
            std::fs::write(&written, std::process::id().to_string()).unwrap();
            std::fs::rename(&written, &note).unwrap();
            match fault.as_str() {
                "crash" => std::process::abort(),
                "hang" => std::thread::sleep(Duration::from_secs(25)),
                "fill" => {
                    // Past the limit, and no further when there is none.
                    let filled: Vec<Vec<u8>> = (0..48).map(|_| vec![1; 64 << 20]).collect();
                    std::hint::black_box(&filled);
                }
                "flood" => {
                    for _ in 0..512 {
                        (&socket).write_all(&[b' '; 64 << 10]).unwrap();
                    }
                }
                "cut" => cut = true,
                "none" => {}
                other => panic!("no such fault: {other}"),
            }
        }
        let answer = answer(asked, score);
        if cut {
            let whole = serde_json::to_vec(&answer).unwrap();
            (&socket).write_all(&whole[..whole.len() / 2]).unwrap();
        } else {
            give(&socket, &answer).unwrap();
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// The song of the fixtures, which has the process that engraves it do `fault` first and write
    /// its number in `note`.
    fn faulty(fault: &str, note: &Path) -> String {
        let song = std::fs::read_to_string(fixture("little-song.musicxml")).unwrap();
        let asks = format!("<!--fault {fault} {}--><part-list>", note.display());
        let faulty = song.replacen("<part-list>", &asks, 1);
        assert_ne!(faulty, song);
        faulty
    }

    /// The number of the process a score was given to, once it wrote it.
    fn process(note: &Path) -> Option<u32> {
        std::fs::read_to_string(note).ok()?.parse().ok()
    }

    fn started(note: &Path) -> u32 {
        let since = Instant::now();
        loop {
            if let Some(process) = process(note) {
                return process;
            }
            assert!(since.elapsed().as_secs() < 30, "no process was started");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Whether it still runs: one that ended may be named until its parent has heard of it.
    fn runs(process: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{process}/stat")).is_ok_and(|stat| {
            let state = stat.rsplit(')').next().unwrap_or_default().trim_start();
            !state.starts_with(['Z', 'X'])
        })
    }

    fn assert_ends(process: u32, when: &str) {
        let since = Instant::now();
        while runs(process) {
            let waited = since.elapsed().as_secs();
            assert!(waited < 5, "the process of a score is left behind {when}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// `test` run again alone, its [`INSIDE`] a home of its own.
    fn inside(test: &str, home: &Path) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", &format!("score_process::tests::{test}")])
            .arg("--nocapture")
            .env(INSIDE, home);
        for (variable, folder) in [
            ("HOME", "home"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"),
        ] {
            command.env(variable, home.join(folder));
        }
        command
    }

    /// Runs `test` in a home of its own, unless this is that run already: then its home.
    fn at_home(test: &str) -> Option<PathBuf> {
        if let Some(home) = std::env::var_os(INSIDE) {
            return Some(home.into());
        }
        let home = tempfile::tempdir().unwrap();
        let run = inside(test, home.path()).output().unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        let ran = run.status.success() && said.contains("1 passed");
        assert!(ran, "{said}{}", String::from_utf8_lossy(&run.stderr));
        None
    }

    /// The window, on a piece or on nothing.
    struct Shown(Option<Entity<PlayScreen>>);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(self.0.clone())
        }
    }

    fn open(file: &Path, window: &mut Window, cx: &mut Context<Shown>) -> Entity<PlayScreen> {
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let midi_in = MidiIn::start(ports.clone(), || None);
        cx.new(|cx| PlayScreen::new(Opening::file(file), ports, &midi_in, window, cx))
    }

    fn window<'a>(
        cx: &'a mut TestAppContext,
        file: Option<&Path>,
    ) -> (Entity<Shown>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            pixel::register(cx);
        });
        let (shown, cx) =
            cx.add_window_view(|window, cx| Shown(file.map(|file| open(file, window, cx))));
        cx.simulate_resize(size(px(1_100.), px(760.)));
        (shown, cx)
    }

    /// A piece whose process does `fault`, opened in the window: what is said is `words`, no process is
    /// left, and the window opens the next piece.
    fn said_in_the_window(cx: &mut TestAppContext, home: &Path, fault: &str, words: &str) {
        let (file, note) = (home.join("piece.musicxml"), home.join("process"));
        std::fs::write(&file, faulty(fault, &note)).unwrap();
        let (shown, cx) = window(cx, Some(&file));
        cx.run_until_parked();
        let said = cx.update(|window, _| {
            let line = window.try_find("play-failed")?;
            Some(line.label()?.to_owned())
        });
        assert_eq!(said.as_deref(), Some(words), "what the window says");
        assert!(!runs(process(&note).unwrap()), "its process still runs");
        shown.update_in(cx, |shown, window, cx| {
            shown.0 = Some(open(&fixture("little-song.musicxml"), window, cx));
            cx.notify();
        });
        cx.run_until_parked();
        let opened = cx.update(|window, _| {
            window.try_find("play-failed").is_none() && window.try_find("play-hands").is_some()
        });
        assert!(opened, "the next piece does not open");
    }

    #[gpui_kit::test]
    fn a_process_that_crashes_is_said_and_the_window_stays(cx: &mut TestAppContext) {
        if let Some(home) = at_home("a_process_that_crashes_is_said_and_the_window_stays") {
            let words = FAILED;
            said_in_the_window(cx, &home, "crash", words);
        }
    }

    #[gpui_kit::test]
    fn a_process_that_hangs_is_said_and_the_window_stays(cx: &mut TestAppContext) {
        if let Some(home) = at_home("a_process_that_hangs_is_said_and_the_window_stays") {
            let words = "This score cannot be drawn: it takes too long.";
            said_in_the_window(cx, &home, "hang", words);
        }
    }

    #[gpui_kit::test]
    fn a_process_that_fills_its_memory_is_said_and_the_window_stays(cx: &mut TestAppContext) {
        if let Some(home) = at_home("a_process_that_fills_its_memory_is_said_and_the_window_stays")
        {
            let words = FAILED;
            said_in_the_window(cx, &home, "fill", words);
        }
    }

    #[gpui_kit::test]
    fn an_answer_cut_short_is_said_and_the_window_stays(cx: &mut TestAppContext) {
        if let Some(home) = at_home("an_answer_cut_short_is_said_and_the_window_stays") {
            let words = FAILED;
            said_in_the_window(cx, &home, "cut", words);
        }
    }

    /// The window goes back before the background has come to the score: its process never starts.
    #[gpui_kit::test]
    fn a_piece_left_before_it_is_drawn_starts_no_process(cx: &mut TestAppContext) {
        let Some(home) = at_home("a_piece_left_before_it_is_drawn_starts_no_process") else {
            return;
        };
        let (file, note) = (home.join("piece.musicxml"), home.join("process"));
        std::fs::write(&file, faulty("none", &note)).unwrap();
        let (shown, cx) = window(cx, None);
        // In one go: the background comes to nothing in between.
        shown.update_in(cx, |_, window, cx| drop(open(&file, window, cx)));
        cx.run_until_parked();
        assert_eq!(process(&note), None, "a piece that was left is drawn");
    }

    #[test]
    fn leaving_a_score_ends_its_process() {
        let folder = tempfile::tempdir().unwrap();
        let note = folder.path().join("process");
        let engraver = Engraver::start(Some(folder.path().join("cache")));
        let left = Left::default();
        let (score, leaving) = (faulty("hang", &note), left.clone());
        let drawn =
            std::thread::spawn(move || engraver.draw(Kind::MusicXml, &score, &leaving).err());
        let process = started(&note);
        left.leave();
        assert_ends(process, "by a piece that was left");
        assert_eq!(drawn.join().unwrap(), Some(Fault::Left));
    }

    /// A computer with less memory than a score may take: the window is not what is ended.
    #[test]
    fn a_computer_out_of_memory_ends_the_process_of_the_score_first() {
        let folder = tempfile::tempdir().unwrap();
        let note = folder.path().join("process");
        let engraver = Engraver::start(Some(folder.path().join("cache")));
        let left = Left::default();
        let (score, leaving) = (faulty("hang", &note), left.clone());
        let drawn =
            std::thread::spawn(move || engraver.draw(Kind::MusicXml, &score, &leaving).err());
        let first = std::fs::read_to_string(format!("/proc/{}/oom_score_adj", started(&note)));
        left.leave();
        drawn.join().unwrap();
        assert_eq!(first.unwrap().trim(), "1000", "it is ended as any other");
    }

    /// Run again as a Gamme that draws a score in `INSIDE`, until it is ended.
    fn draws_until_it_ends(home: PathBuf) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let score = faulty("hang", &home.join("process"));
            let engraver = Engraver::start(Some(home.join("cache")));
            let _ = engraver.draw(Kind::MusicXml, &score, &Left::default());
        })
    }

    #[test]
    fn a_gamme_that_is_killed_leaves_no_process() {
        if let Some(home) = std::env::var_os(INSIDE) {
            draws_until_it_ends(home.into()).join().unwrap();
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let mut gamme = inside("a_gamme_that_is_killed_leaves_no_process", home.path())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let process = started(&home.path().join("process"));
        gamme.kill().unwrap();
        gamme.wait().unwrap();
        assert_ends(process, "by a Gamme that was killed");
    }

    #[test]
    fn a_gamme_that_closes_leaves_no_process() {
        if let Some(home) = std::env::var_os(INSIDE) {
            let home = PathBuf::from(home);
            draws_until_it_ends(home.clone());
            started(&home.join("process"));
            // As its window closes: the main thread is over, and the others with it.
            std::process::exit(0);
        }
        let home = tempfile::tempdir().unwrap();
        let mut gamme = inside("a_gamme_that_closes_leaves_no_process", home.path());
        assert!(gamme.stdout(Stdio::null()).status().unwrap().success());
        let process = process(&home.path().join("process")).unwrap();
        assert_ends(process, "by a Gamme that closed");
    }

    /// Started by a link, its file then replaced by another program, as an update does, and last
    /// taken away: it still draws.
    #[test]
    fn a_gamme_that_is_replaced_or_a_link_still_draws() {
        const NAME: &str = "a_gamme_that_is_replaced_or_a_link_still_draws";
        if std::env::var_os(INSIDE).is_some() {
            // A line for each step done outside.
            let mut steps = std::io::stdin().lines();
            for step in ["linked", "replaced", "removed"] {
                steps.next().unwrap().unwrap();
                let cache = tempfile::tempdir().unwrap();
                let engraver = Engraver::start(Some(cache.path().join("gamme")));
                let drawn = engraver.engrave(&fixture("little-song.musicxml"));
                println!("\n{step}: {:?}", drawn.map(|it| it.pages.len()));
            }
            return;
        }
        let tests = std::env::current_exe().unwrap();
        // Beside the tests' own program, which is too large to be copied.
        let folder = tempfile::tempdir_in(tests.parent().unwrap()).unwrap();
        let (binary, link) = (folder.path().join("gamme"), folder.path().join("link"));
        std::fs::hard_link(&tests, &binary).unwrap();
        std::os::unix::fs::symlink(&binary, &link).unwrap();
        let mut gamme = Command::new(&link)
            .args(["--exact", &format!("score_process::tests::{NAME}")])
            .arg("--nocapture")
            .env(INSIDE, folder.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut asks = gamme.stdin.take().unwrap();
        let mut says = BufReader::new(gamme.stdout.take().unwrap()).lines();
        let mut drawn = Vec::new();
        for step in ["linked", "replaced", "removed"] {
            match step {
                "replaced" => {
                    let new = folder.path().join("new");
                    std::fs::copy("/bin/false", &new).unwrap();
                    std::fs::rename(&new, &binary).unwrap();
                }
                "removed" => std::fs::remove_file(&binary).unwrap(),
                _ => {}
            }
            writeln!(asks).unwrap();
            let said = says
                .by_ref()
                .map_while(Result::ok)
                .find(|line| line.starts_with(step));
            drawn.push(said.unwrap_or_else(|| format!("{step}: it ended")));
        }
        gamme.wait().unwrap();
        assert_eq!(
            drawn,
            ["linked: Ok(1)", "replaced: Ok(1)", "removed: Ok(1)"]
        );
    }

    fn drawn_within(limits: Limits, fault: &str) -> Option<Fault> {
        let folder = tempfile::tempdir().unwrap();
        let score = faulty(fault, &folder.path().join("process"));
        let cache = folder.path().join("cache");
        super::engrave(
            again(),
            limits,
            Some(&cache),
            (Kind::MusicXml, &score, Layout::Pages),
            &Left::default(),
        )
        .err()
    }

    #[test]
    fn an_answer_without_end_is_not_kept() {
        let limits = Limits {
            answer: 1 << 20,
            ..Limits::default()
        };
        assert_eq!(drawn_within(limits, "flood"), Some(Fault::TooLarge));
    }

    #[test]
    fn a_program_that_is_not_there_is_said() {
        let nothing = Command::new("/nothing/is/here");
        let asked = (Kind::MusicXml, "<score-partwise/>", Layout::Pages);
        let drawn = super::engrave(nothing, Limits::default(), None, asked, &Left::default());
        assert!(matches!(drawn, Err(Fault::NotStarted(_))));
    }

    /// C++ says it with an exception: the score is not refused for what it holds.
    #[test]
    fn a_memory_that_is_full_is_no_refusal_of_the_score() {
        let full = refusal("Verovio cannot read this score (std::bad_alloc)".into());
        assert!(matches!(full, Answer::Full), "it is a refusal");
        let refused = refusal("Verovio cannot read this score".into());
        assert!(matches!(refused, Answer::Refused(_)));
    }

    #[test]
    fn a_cache_whose_path_is_no_text_is_said() {
        use std::os::unix::ffi::OsStrExt as _;
        let cache = Path::new(std::ffi::OsStr::from_bytes(b"/nowhere/\xff"));
        let asked = (Kind::MusicXml, "<score-partwise/>", Layout::Pages);
        let (limits, left) = (Limits::default(), Left::default());
        let said = super::engrave(again(), limits, Some(cache), asked, &left).map(|it| it.err());
        assert_eq!(
            said,
            Ok(Some("the cache folder's path is not UTF-8".into()))
        );
    }

    fn engraved() -> Engraved {
        let spelled = Spelled {
            letter: 6,
            alter: -2,
            written: true,
            crossed: false,
        };
        let written = Written {
            staff: 1,
            key: Some(127),
            octave: 12,
        };
        Engraved {
            pages: vec!["<svg/>".into()],
            events: vec![
                Event {
                    measure_on: Some("m".into()),
                    on: vec!["n".into()],
                    ..Event::default()
                },
                Event {
                    // Neither of them is a short decimal number.
                    tstamp: 1e3 / 7.,
                    qstamp: 0.1 + 0.2,
                    off: vec!["n".into()],
                    ..Event::default()
                },
            ],
            numbers: [("m".to_owned(), "1".to_owned())].into(),
            midi: vec![0, 127, 255],
            written: [("n".to_owned(), written)].into(),
            fingers: [("n".to_owned(), 5)].into(),
            spelled: [("n".to_owned(), spelled)].into(),
            slurs: vec![("n".into(), "n".into())],
        }
    }

    /// The times are the very same: the cursor, the judge and the loop compare them.
    #[test]
    fn what_is_engraved_comes_back_as_it_was() {
        let said = serde_json::to_vec(&Answer::Drawn(engraved().into())).unwrap();
        let Answer::Drawn(back) = serde_json::from_slice(&said).unwrap() else {
            panic!("another answer");
        };
        let sent = engraved();
        assert_eq!(back.events, sent.events);
        assert_eq!((back.pages, back.midi), (sent.pages, sent.midi));
        assert_eq!((back.numbers, back.slurs), (sent.numbers, sent.slurs));
        assert_eq!((back.written, back.fingers), (sent.written, sent.fingers));
        assert_eq!(back.spelled, sent.spelled);
    }

    #[test]
    fn an_answer_that_makes_no_sense_is_refused() {
        assert!(checked(engraved()).is_some());
        type Change = fn(&mut Engraved);
        let wrong: [(&str, Change); 9] = [
            ("no page", |it| it.pages.clear()),
            ("a time that is no number", |it| {
                it.events[1].tstamp = f64::NAN;
            }),
            ("a place past any piece", |it| it.events[1].qstamp = 1e300),
            ("events out of order", |it| it.events[0].qstamp = 9.),
            ("notes that never stop", |it| {
                let on = |n: usize| Event {
                    qstamp: n as f64,
                    on: vec![n.to_string()],
                    ..Event::default()
                };
                it.events = (0..6_000).map(on).collect();
            }),
            ("a sixth finger", |it| {
                it.fingers.insert("n".into(), 6);
            }),
            ("an eighth letter", |it| {
                it.spelled.get_mut("n").unwrap().letter = 7;
            }),
            ("a triple flat", |it| {
                it.spelled.get_mut("n").unwrap().alter = -3;
            }),
            ("a key past the last", |it| {
                it.written.get_mut("n").unwrap().key = Some(128);
            }),
        ];
        let mut taken = Vec::new();
        for (name, wrong) in wrong {
            let mut engraved = engraved();
            wrong(&mut engraved);
            if checked(engraved).is_some() {
                taken.push(name);
            }
        }
        assert!(taken.is_empty(), "{taken:?}");
    }
}
