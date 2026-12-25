//! What the player chose in the settings page, kept in `$XDG_CONFIG_HOME/gamme/settings.json`:
//! which piano the built-in synthesizer plays (its SoundFont), whether the piece goes to a MIDI
//! output instead, which MIDI input the keys come from, the touch of the player's keys on the
//! built-in piano, the latency of his keys (`latency.rs`), the hit effects (`effects.rs`), how the
//! notes are named (`spelling.rs`), whether the piano's keys carry their names, whether the hands are
//! shown on them (`hand_view.rs`), and whether Gamme
//! looks for a new version (`updates.rs`).
//!
//! The colours are the kit's appearance state and stay in the state folder (`appearance.rs`).
//!
//! The file is written beside and renamed over the old one, the folder `0700` and the file `0600`.
//! It is changed one setting at a time ([`choose`]), each change in its turn among every window and
//! every command: what another one chose meanwhile is not lost, and an open window sees it
//! (`settings_watch.rs`). When each was last chosen is kept with them, for a choice written late (a slow
//! disk) never to take the place of a later one ([`change_asked`]).
//! Absent, or a key missing: the defaults (the small piano, no MIDI out, every input port, a light
//! touch, no latency, medium effects, notes named C D E, their names on the piano's keys, the hands
//! on them, new versions looked for).
//!
//! What this version does not understand is not lost by saving:
//! - a key it does not know (written by a newer Gamme, or by hand) is kept as it is, in
//!   [`Settings::extra`];
//! - a `touch`, a `latency_ms`, `effects`, `note_names`, `key_names` or `hands` it cannot read is the
//!   default for what Gamme does (a `check_updates` it cannot read is no), but its value in the file is written back as it was
//!   until that setting is chosen, be it as what Gamme does already;
//! - a file it cannot read at all (not JSON, or a `piano`, `midi_out` or `midi_in` of the wrong
//!   type) is put aside as `settings.json.unreadable` before the first save replaces it.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::effects::{Effects, Strength};
use crate::latency;
use crate::midi_out::{MidiOut, Ports};
use crate::paths;
use crate::player::{Audio, Builtin};
use crate::soundfont::{self, Font};
use crate::spelling::NoteNames;
use crate::touch::Touch;

/// The settings, as they are kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The SoundFont the built-in piano plays, by its `Font::id`: the small upright (the
    /// default) or the concert grand.
    pub piano: String,
    /// The MIDI output the piece sounds on, by the port's key (`midi_out::keys`: its name, and
    /// "Name (2)"... for identical devices), instead of the built-in piano. None: the built-in
    /// piano.
    pub midi_out: Option<String>,
    /// The only MIDI input port the player's keys are read from (`midi_in.rs`). None: every port,
    /// as it appears.
    pub midi_in: Option<String>,
    /// How the player's keys are struck on the built-in piano (`touch.rs`). A value this version
    /// does not know is the default, and the file is read all the same.
    pub touch: Touch,
    /// How late the player's keys land, in ms, as the settings' calibration measured it: the
    /// judge takes it away from each key. Missing, or not a number within
    /// ±[`latency::LIMIT_MS`], it is 0.
    #[serde(default, deserialize_with = "latency_or_none")]
    pub latency_ms: i32,
    /// The hit effects of the judgements, "Light and sparks": on, medium, until he turns them off.
    pub effects: Effects,
    /// How the notes are named: C D E until do ré mi is chosen.
    pub note_names: NoteNames,
    /// Whether the keys of a piece's piano carry their names: they do until he hides them. A value
    /// that is not yes or no is yes, what who never chose sees.
    #[serde(default = "yes", deserialize_with = "shown_or_not")]
    pub key_names: bool,
    /// Whether the hands are shown on the keys of a piece's piano, with the fingers Gamme suggests: they
    /// are until he hides them. Read as `key_names` is.
    #[serde(default = "yes", deserialize_with = "shown_or_not")]
    pub hands: bool,
    /// Whether Gamme looks for a new version by itself (`updates.rs`). Missing, it does; a value
    /// that is not yes or no is no: nothing is asked of the network on a doubt.
    #[serde(default = "yes", deserialize_with = "yes_or_no")]
    pub check_updates: bool,
    /// When each setting was last chosen, by its key, in ms since the epoch: none for one never chosen, or
    /// by an older Gamme. What cannot be read there is none.
    #[serde(
        default,
        deserialize_with = "moments_or_none",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    chosen_at: BTreeMap<String, u64>,
    /// The keys of the file this version does not know, as they were read: they are written
    /// back unchanged, so that an older Gamme does not undo what a newer one kept.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    /// The values this version could not read (see [`Unread`]), to be written back.
    #[serde(skip)]
    unread: Vec<Unread>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            piano: soundfont::SMALL_PIANO.id.to_owned(),
            midi_out: None,
            midi_in: None,
            touch: Touch::default(),
            latency_ms: 0,
            effects: Effects::default(),
            note_names: NoteNames::default(),
            key_names: true,
            hands: true,
            check_updates: true,
            chosen_at: BTreeMap::new(),
            extra: Map::new(),
            unread: Vec::new(),
        }
    }
}

/// The keys read as a default when their value cannot be read.
const TOLERANT: [&str; 7] = [
    "touch",
    "latency_ms",
    "effects",
    "note_names",
    "key_names",
    "hands",
    "check_updates",
];

/// A value in the file that was read as something else: `raw` as the file had it, `read_as` what
/// it came to. The file keeps `raw` for as long as the setting is still `read_as`, and was not chosen
/// ([`change_within`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unread {
    key: &'static str,
    raw: Value,
    read_as: Value,
}

impl Unread {
    /// Whether choosing the setting as it was read leaves `raw`: the effects are only turned on or off, and
    /// one whose strength is known says which. What else it has (one a newer Gamme leaves out) was not chosen.
    fn has_more_than_the_choice(&self) -> bool {
        let strength = self.raw.get("strength").and_then(Value::as_str);
        self.key == "effects" && strength.and_then(Strength::from_id).is_some()
    }
}

/// A latency this version cannot take (a text, a value out of range, a file edited by hand) is
/// none: the file is read all the same.
fn latency_or_none<'de, D: serde::Deserializer<'de>>(read: D) -> Result<i32, D::Error> {
    let value = serde_json::Value::deserialize(read)?;
    Ok(value
        .as_f64()
        .filter(|ms| ms.is_finite() && ms.abs() <= f64::from(latency::LIMIT_MS))
        .map_or(0, |ms| ms.round() as i32))
}

fn moments_or_none<'de, D: serde::Deserializer<'de>>(
    read: D,
) -> Result<BTreeMap<String, u64>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(read)?).unwrap_or_default())
}

fn yes() -> bool {
    true
}

fn yes_or_no<'de, D: serde::Deserializer<'de>>(read: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(read)?.as_bool().unwrap_or(false))
}

fn shown_or_not<'de, D: serde::Deserializer<'de>>(read: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(read)?.as_bool().unwrap_or(true))
}

impl Settings {
    /// How the keys of a piece's piano are named; none when their names are hidden.
    pub fn names_on_keys(&self) -> Option<NoteNames> {
        self.key_names.then_some(self.note_names)
    }

    /// What `key` holds now, as it is written in the file.
    fn written(&self, key: &str) -> Option<Value> {
        match key {
            "touch" => Some(Value::from(self.touch.id())),
            "latency_ms" => Some(Value::from(self.latency_ms)),
            "effects" => serde_json::to_value(self.effects).ok(),
            "note_names" => Some(Value::from(self.note_names.id())),
            "key_names" => Some(Value::from(self.key_names)),
            "hands" => Some(Value::from(self.hands)),
            "check_updates" => Some(Value::from(self.check_updates)),
            _ => None,
        }
    }

    /// Notes the values of `file` (the whole file as read) that were read as something else.
    fn note_unread(&mut self, file: &Value) {
        for key in TOLERANT {
            let (Some(raw), Some(read_as)) = (file.get(key), self.written(key)) else {
                continue;
            };
            if *raw != read_as {
                self.unread.push(Unread {
                    key,
                    raw: raw.clone(),
                    read_as,
                });
            }
        }
    }

    /// The settings whose value in the file was read as another one, and that one.
    pub fn read_otherwise(&self) -> Vec<(&'static str, Value)> {
        let unread = self.unread.iter();
        let mut keys: Vec<_> = unread.map(|it| (it.key, it.read_as.clone())).collect();
        let font = self.font().id;
        if self.piano != font {
            keys.push(("piano", Value::from(font)));
        }
        keys
    }

    /// The SoundFont chosen; one this version does not know (a file edited by hand, or written by
    /// another version) is the default.
    pub fn font(&self) -> Font {
        soundfont::FONTS
            .iter()
            .find(|font| font.id == self.piano)
            .copied()
            .unwrap_or(soundfont::SMALL_PIANO)
    }

    /// What plays the piece, and the SoundFont it would use: the MIDI output when one is chosen,
    /// the built-in piano otherwise (and when the MIDI output cannot be used: see
    /// [`Audio::fallback`]).
    pub fn audio(&self, ports: Arc<dyn Ports>) -> (Arc<dyn Audio>, Font) {
        let builtin: Arc<dyn Audio> = Arc::new(Builtin::new(self.touch));
        let audio: Arc<dyn Audio> = match &self.midi_out {
            Some(port) => Arc::new(MidiOut::new(ports, port.clone(), builtin)),
            None => builtin,
        };
        (audio, self.font())
    }
}

/// Where the settings are in the folder `config`.
pub fn file(config: &Path) -> PathBuf {
    config.join("settings.json")
}

/// The settings kept: the defaults when there is no file, and why when there is one that cannot
/// be read.
pub fn read(config: &Path) -> Result<Settings, String> {
    let bytes = match std::fs::read(file(config)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Settings::default());
        }
        Err(error) => return Err(format!("settings.json: {error}")),
    };
    let why = |error: serde_json::Error| format!("settings.json: {error}");
    let file: Value = serde_json::from_slice(&bytes).map_err(why)?;
    let mut settings: Settings = serde_json::from_value(file.clone()).map_err(why)?;
    settings.note_unread(&file);
    Ok(settings)
}

/// The settings kept, for a start: the defaults when none are kept, or when they cannot be read,
/// and then why, for the window to say (it is on the error output too). Reads a file: not for the
/// main thread.
pub fn load() -> (Settings, Option<String>) {
    let Some(config) = paths::config() else {
        return (Settings::default(), None);
    };
    match read(&config) {
        Ok(settings) => (settings, None),
        Err(why) => {
            eprintln!("gamme: the kept settings cannot be read, the defaults are used: {why}");
            (Settings::default(), Some(why))
        }
    }
}

/// The changes of the settings, and of the colours (`appearance.rs`), take turns in this process.
static CHANGES: Mutex<()> = Mutex::new(());

/// The longest a change waits for that of another Gamme: as those of the library do.
pub const OTHERS: Duration = Duration::from_secs(5);

/// What [`turn`] gives: the turn lasts as long as it is kept.
pub type Turn = (MutexGuard<'static, ()>, Option<File>);

/// The turn of one change in `folder`, made if it is not there: in this process, then among all the
/// Gammes open, windows and commands ([`held`]). It may wait: never on the main thread.
pub fn turn(folder: &Path, wait: Duration) -> io::Result<Turn> {
    private_folder(folder)?;
    let here = CHANGES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok((here, held(folder, wait)?))
}

/// `folder`, locked against the other Gammes until what this gives is dropped, or its process ends. A
/// change lasts milliseconds: one that is still not over after `wait` is of a Gamme that hangs, and
/// `TimedOut` says so. None where there is no such lock: no folder yet, a file system that has none.
pub fn held(folder: &Path, wait: Duration) -> io::Result<Option<File>> {
    let asked = Instant::now();
    let folder = match File::open(folder) {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    loop {
        match folder.try_lock() {
            Ok(()) => return Ok(Some(folder)),
            Err(TryLockError::WouldBlock) if asked.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "another Gamme window is holding it: close it, then try again",
                ));
            }
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
}

/// Makes one choice, of the setting `key`, among those kept in the folder `config`, as they are there now,
/// and gives what is kept then: what another window or a command chose meanwhile stays. In its [`turn`]:
/// `TimedOut` when another Gamme does not end its own, and nothing is changed.
///
/// A file that cannot be read is an error, and is left as it is. It reads and writes files, and may wait:
/// never on the main thread.
pub fn choose(
    key: &str,
    config: &Path,
    change: impl FnOnce(&mut Settings),
) -> io::Result<Settings> {
    change_within(OTHERS, Asked::Now, Some(key), config, None, change)
}

/// [`choose`], of whatever `change` changes: what another Gamme does, for the tests.
#[cfg(test)]
pub fn change(
    config: &Path,
    if_unreadable: Option<&Settings>,
    change: impl FnOnce(&mut Settings),
) -> io::Result<Settings> {
    change_within(OTHERS, Asked::Now, None, config, if_unreadable, change)
}

/// When a change was asked for.
enum Asked {
    /// As it is called: it is made on what is there at its turn, whatever that is.
    Now,
    /// Then: it leaves what was chosen since.
    At(SystemTime),
}

/// [`choose`], of a choice made at `asked`: when the setting was chosen since, by another window or a command,
/// nothing is changed. With `if_unreadable`, what is shown in place of a file that cannot be read, the change
/// is made on that, and the file is put aside.
pub fn change_asked(
    key: &str,
    asked: SystemTime,
    config: &Path,
    if_unreadable: Option<&Settings>,
    change: impl FnOnce(&mut Settings),
) -> io::Result<Settings> {
    let asked = Asked::At(asked);
    change_within(OTHERS, asked, Some(key), config, if_unreadable, change)
}

/// In ms since the epoch.
fn in_ms(moment: SystemTime) -> u64 {
    let since = moment.duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// `chosen` is the key of the setting chosen: chosen as it already is, it is still the last
/// choice, which an older one written later must leave.
fn change_within(
    wait: Duration,
    asked: Asked,
    chosen: Option<&str>,
    config: &Path,
    if_unreadable: Option<&Settings>,
    change: impl FnOnce(&mut Settings),
) -> io::Result<Settings> {
    // Before the wait: a later choice may come during it.
    let (asked, leaves) = match asked {
        Asked::Now => (in_ms(SystemTime::now()), false),
        Asked::At(asked) => (in_ms(asked), true),
    };
    let _turn = turn(config, wait)?;
    let mut settings = match (read(config), if_unreadable) {
        (Ok(settings), _) => settings,
        (Err(_), Some(shown)) => shown.clone(),
        (Err(why), None) => return Err(io::Error::other(why)),
    };
    let before = settings.clone();
    change(&mut settings);
    // Chosen as what it was read as, it is written all the same.
    let stays = |it: &Unread| chosen != Some(it.key) || it.has_more_than_the_choice();
    settings.unread.retain(stays);
    let (was, is) = (
        serde_json::to_value(&before)?,
        serde_json::to_value(&settings)?,
    );
    let now = in_ms(SystemTime::now());
    for (key, value) in is.as_object().into_iter().flatten() {
        if was.get(key) == Some(value) && chosen != Some(key.as_str()) {
            continue;
        }
        // One after now is of a clock set back since.
        let last = settings.chosen_at.insert(key.clone(), asked);
        if leaves && last.is_some_and(|last| asked < last && last <= now) {
            return Ok(before);
        }
    }
    save(config, &settings)?;
    Ok(settings)
}

/// Keeps `settings`: what it was read with that this version does not know is written back too
/// (see the module's notes). It writes over what another Gamme chose since they were read:
/// [`choose`] does not.
pub fn save(config: &Path, settings: &Settings) -> std::io::Result<()> {
    let mut file = serde_json::to_value(settings)?;
    if let Value::Object(keys) = &mut file {
        for unread in &settings.unread {
            // Not changed since it was read: the file's own value stays.
            if keys.get(unread.key) == Some(&unread.read_as) {
                keys.insert(unread.key.to_owned(), unread.raw.clone());
            }
        }
    }
    put_aside_if_unreadable(config);
    write_private(config, "settings.json", &serde_json::to_vec_pretty(&file)?)
}

/// A file that is there and cannot be read as settings is about to be replaced by what the page
/// shows (the defaults): its content is kept beside it first, for the player to get back.
fn put_aside_if_unreadable(config: &Path) {
    let Ok(bytes) = std::fs::read(file(config)) else {
        return;
    };
    if serde_json::from_slice::<Settings>(&bytes).is_err() {
        // Best effort: the save goes on whether or not it worked.
        let _ = write_private(config, "settings.json.unreadable", &bytes);
    }
}

/// Makes `folder` if it is not there, `0700` whether or not it was.
pub fn private_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    // A folder that was there already keeps the mode it had: it is made private.
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// How old a temporary file or folder is before it can be one a crash left: a write takes far less,
/// that of a process not seen from here (another machine's, on a shared folder) too, even stuck for
/// hours. One stuck for longer loses its temporary file, and its write fails: what was saved stays.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The process that writes the temporary file `name`, as [`write_private`] names it.
pub(crate) fn writer_of(name: &str) -> Option<u32> {
    let (_, process) = name.strip_suffix(".tmp")?.rsplit_once('.')?;
    digits(process).then(|| process.parse().ok())?
}

/// The process that writes the temporary file `name` of a piece's metadata, as the library names
/// it: `.piece.json.<process>.<count>.new`.
pub(crate) fn writer_of_metadata(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(".piece.json.")?.strip_suffix(".new")?;
    let (process, count) = rest.split_once('.')?;
    (digits(process) && digits(count)).then(|| process.parse().ok())?
}

/// Whether a crash left `entry`, which `process` was making: it is old ([`ABANDONED`]), and its
/// process gone. What is not sure is not.
pub(crate) fn is_abandoned(entry: &std::fs::DirEntry, process: u32) -> bool {
    let old = entry.metadata().is_ok_and(|entry| {
        let age = entry.modified().ok().and_then(|at| at.elapsed().ok());
        age.is_some_and(|age| age >= ABANDONED)
    });
    old && is_gone(process)
}

/// Whether `process` is no longer there. What is not sure is not.
pub(crate) fn is_gone(process: u32) -> bool {
    let processes = Path::new("/proc");
    // Without it, every process would seem gone.
    processes.join("self").exists()
        && matches!(processes.join(process.to_string()).try_exists(), Ok(false))
}

/// Removes the temporary files a crash left in `folder` ([`is_abandoned`]): those `writer_of` knows
/// the process of, by their names. Best effort.
pub(crate) fn remove_abandoned(folder: &Path, writer_of: fn(&str) -> Option<u32>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let Some(writer) = entry.file_name().to_str().and_then(writer_of) else {
            continue;
        };
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && is_abandoned(&entry, writer) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Writes `name` in `folder` (made `0700` if it is new) as `0600`, beside and then renamed over
/// the old one, so that it is the old content or the new one, never half of one. What a crash left
/// beside is removed first ([`remove_abandoned`]).
pub fn write_private(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    private_folder(folder)?;
    remove_abandoned(folder, writer_of);
    let path = folder.join(name);
    let temp = folder.join(format!("{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        std::fs::rename(&temp, &path)
    })();
    if written.is_err() {
        // Not left beside the file kept.
        let _ = std::fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Effect;
    use crate::midi_out::testing::FakePorts;

    /// A folder of its own in the temporary one, removed on drop: never the real config.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("gamme-config-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn nothing_kept_is_the_small_piano_on_every_input() {
        let config = Temp::new("default");
        let settings = read(&config.0).unwrap();
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.piano, soundfont::SMALL_PIANO.id);
        assert_eq!(settings.midi_out, None);
        assert_eq!(settings.midi_in, None);
        assert_eq!(settings.touch, Touch::Light);
        assert_eq!(settings.font().id, soundfont::SMALL_PIANO.id);
    }

    #[test]
    fn new_versions_are_looked_for_unless_the_file_says_otherwise() {
        let config = Temp::new("check-updates");
        std::fs::create_dir_all(&config.0).unwrap();
        for (text, checks) in [
            ("{}", true),
            (r#"{"check_updates":true}"#, true),
            (r#"{"check_updates":false}"#, false),
            (r#"{"check_updates":"never"}"#, false),
        ] {
            std::fs::write(file(&config.0), text).unwrap();
            assert_eq!(read(&config.0).unwrap().check_updates, checks, "{text}");
        }
        // What was not understood is written back as it was.
        let settings = read(&config.0).unwrap();
        save(&config.0, &settings).unwrap();
        let text = std::fs::read_to_string(file(&config.0)).unwrap();
        assert!(text.contains("\"check_updates\": \"never\""), "{text}");
    }

    #[test]
    fn a_touch_is_kept_with_the_other_settings_as_they_are() {
        let config = Temp::new("touch");
        let kept = Settings {
            piano: soundfont::CONCERT_GRAND.id.into(),
            midi_out: Some("Digital Piano MIDI 1".into()),
            midi_in: Some("Keystation 49".into()),
            touch: Touch::Normal,
            latency_ms: 35,
            ..Settings::default()
        };
        save(&config.0, &kept).unwrap();
        // The touch changes, the rest of what was kept does not.
        let mut read_back = read(&config.0).unwrap();
        read_back.touch = Touch::Heavy;
        save(&config.0, &read_back).unwrap();
        assert_eq!(
            read(&config.0).unwrap(),
            Settings {
                touch: Touch::Heavy,
                ..kept
            }
        );
        let text = std::fs::read_to_string(file(&config.0)).unwrap();
        assert!(text.contains("\"touch\": \"heavy\""), "{text}");
    }

    #[test]
    fn a_touch_missing_or_unknown_is_light_and_the_rest_is_kept() {
        let config = Temp::new("touch-unknown");
        std::fs::create_dir_all(&config.0).unwrap();
        for text in [
            r#"{"piano":"grand","midi_in":"Keystation 49"}"#,
            r#"{"piano":"grand","midi_in":"Keystation 49","touch":"firm"}"#,
            r#"{"piano":"grand","midi_in":"Keystation 49","touch":7}"#,
            r#"{"piano":"grand","midi_in":"Keystation 49","touch":null}"#,
        ] {
            std::fs::write(file(&config.0), text).unwrap();
            let settings = read(&config.0).unwrap();
            assert_eq!(settings.touch, Touch::Light, "{text}");
            assert_eq!(settings.piano, "grand", "{text}");
            assert_eq!(settings.midi_in.as_deref(), Some("Keystation 49"), "{text}");
        }
    }

    #[test]
    fn the_names_of_the_notes_are_letters_until_chosen_and_one_not_known_is_written_back() {
        let config = Temp::new("note-names");
        assert_eq!(read(&config.0).unwrap().note_names, NoteNames::Letters);
        let kept = Settings {
            note_names: NoteNames::Syllables,
            ..Settings::default()
        };
        save(&config.0, &kept).unwrap();
        assert_eq!(read(&config.0).unwrap(), kept);

        std::fs::write(file(&config.0), r#"{"note_names":"numbers"}"#).unwrap();
        let settings = read(&config.0).unwrap();
        assert_eq!(settings.note_names, NoteNames::Letters);
        save(&config.0, &settings).unwrap();
        let text = std::fs::read_to_string(file(&config.0)).unwrap();
        assert!(text.contains("\"note_names\": \"numbers\""), "{text}");
    }

    #[test]
    fn the_names_on_the_keys_are_kept_shown_or_hidden_as_chosen() {
        let config = Temp::new("key-names");
        for shown in [true, false] {
            let chosen = Settings {
                key_names: shown,
                ..Settings::default()
            };
            save(&config.0, &chosen).unwrap();
            assert_eq!(read(&config.0).unwrap().key_names, shown);
        }
    }

    #[test]
    fn settings_kept_before_the_names_on_the_keys_could_be_hidden_show_them() {
        let config = Temp::new("key-names-before");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), r#"{"piano":"grand","touch":"heavy"}"#).unwrap();
        let settings = read(&config.0).unwrap();
        assert_eq!(
            (settings.piano.as_str(), settings.touch),
            ("grand", Touch::Heavy)
        );
        assert!(settings.key_names);
    }

    #[test]
    fn a_damaged_choice_of_the_names_on_the_keys_loses_no_other_setting() {
        let config = Temp::new("key-names-damaged");
        std::fs::create_dir_all(&config.0).unwrap();
        for damaged in [r#""maybe""#, "3", "null", "[false]"] {
            let text = format!(r#"{{"piano":"grand","latency_ms":42,"key_names":{damaged}}}"#);
            std::fs::write(file(&config.0), text).unwrap();
            let kept = read(&config.0).map(|settings| (settings.piano, settings.latency_ms));
            assert_eq!(kept, Ok(("grand".to_owned(), 42)), "{damaged}");
        }
    }

    #[test]
    fn a_damaged_choice_of_the_names_on_the_keys_shows_them() {
        let config = Temp::new("key-names-damaged-shown");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), r#"{"key_names":3}"#).unwrap();
        assert!(read(&config.0).unwrap().key_names);
    }

    #[test]
    fn a_damaged_choice_of_the_names_on_the_keys_is_written_back_as_it_was() {
        let config = Temp::new("key-names-written-back");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), r#"{"key_names":3}"#).unwrap();
        let settings = read(&config.0).unwrap();
        save(&config.0, &settings).unwrap();
        assert_eq!(kept_file(&config.0)["key_names"], 3);
    }

    #[test]
    fn a_latency_missing_or_unknown_is_none_and_the_rest_is_kept() {
        let config = Temp::new("latency");
        std::fs::create_dir_all(&config.0).unwrap();
        for (text, latency) in [
            (r#"{"piano":"grand"}"#, 0),
            (r#"{"piano":"grand","latency_ms":42}"#, 42),
            (r#"{"piano":"grand","latency_ms":-17}"#, -17),
            (r#"{"piano":"grand","latency_ms":12.6}"#, 13),
            (r#"{"piano":"grand","latency_ms":250}"#, 250),
            (r#"{"piano":"grand","latency_ms":-250}"#, -250),
            (r#"{"piano":"grand","latency_ms":251}"#, 0),
            (r#"{"piano":"grand","latency_ms":-9000}"#, 0),
            (r#"{"piano":"grand","latency_ms":"fast"}"#, 0),
            (r#"{"piano":"grand","latency_ms":null}"#, 0),
            (r#"{"piano":"grand","latency_ms":[3]}"#, 0),
        ] {
            std::fs::write(file(&config.0), text).unwrap();
            let settings = read(&config.0).unwrap();
            assert_eq!(settings.latency_ms, latency, "{text}");
            assert_eq!(settings.piano, "grand", "{text}");
        }
        // Kept as a number, and read back.
        let kept = Settings {
            latency_ms: 28,
            ..Settings::default()
        };
        save(&config.0, &kept).unwrap();
        let text = std::fs::read_to_string(file(&config.0)).unwrap();
        assert!(text.contains("\"latency_ms\": 28"), "{text}");
        assert_eq!(read(&config.0).unwrap(), kept);
    }

    #[test]
    fn what_is_chosen_is_kept_and_read_again() {
        let config = Temp::new("roundtrip");
        let chosen = Settings {
            piano: soundfont::CONCERT_GRAND.id.into(),
            midi_out: Some("Digital Piano MIDI 1".into()),
            midi_in: Some("Keystation 49".into()),
            touch: Touch::Heavy,
            latency_ms: -20,
            ..Settings::default()
        };
        save(&config.0, &chosen).unwrap();
        assert_eq!(read(&config.0).unwrap(), chosen);
        assert_eq!(chosen.font().id, soundfont::CONCERT_GRAND.id);
        // A new choice replaces the last, and no temporary file is left.
        let back = Settings::default();
        save(&config.0, &back).unwrap();
        assert_eq!(read(&config.0).unwrap(), back);
        let leftovers: Vec<_> = std::fs::read_dir(&config.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, ["settings.json"]);
    }

    #[test]
    fn the_folder_is_0700_and_the_file_0600() {
        let config = Temp::new("modes");
        save(&config.0.join("gamme"), &Settings::default()).unwrap();
        assert_eq!(mode(&config.0.join("gamme")), 0o700);
        assert_eq!(mode(&file(&config.0.join("gamme"))), 0o600);
    }

    #[test]
    fn a_folder_that_was_there_with_another_mode_is_made_0700() {
        let config = Temp::new("existing");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::set_permissions(&config.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        save(&config.0, &Settings::default()).unwrap();
        assert_eq!(mode(&config.0), 0o700);
    }

    #[test]
    fn a_write_that_fails_leaves_no_temporary_file() {
        let config = Temp::new("failed");
        // The name is a folder: the rename onto it fails after the temporary file was written.
        std::fs::create_dir_all(config.0.join("settings.json")).unwrap();
        assert!(save(&config.0, &Settings::default()).is_err());
        let names: Vec<_> = std::fs::read_dir(&config.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
    }

    /// A process that lives until it goes.
    struct Alive(std::process::Child);

    impl Drop for Alive {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn a_temporary_file_left_by_a_crash_is_removed_and_one_being_written_is_not() {
        let config = Temp::new("crashed");
        save(&config.0, &Settings::default()).unwrap();
        let alive = Alive(
            std::process::Command::new("sleep")
                .arg("600")
                .spawn()
                .unwrap(),
        );
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let (alive, ended) = (alive.0.id(), ended.id());
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        let leave = |name: &str, age| {
            let path = config.0.join(name);
            std::fs::write(&path, "half").unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
        };
        // Left by a process that ended, whichever file it was writing.
        leave(&format!("settings.json.{ended}.tmp"), day);
        leave(&format!("other.json.{ended}.tmp"), day);
        let kept = [
            // Its process is still there, however long it takes.
            format!("settings.json.{alive}.tmp"),
            // Written a moment ago: its process may be one not seen from here.
            format!("fresh.json.{ended}.tmp"),
            // Hours ago: that process may be stuck, not gone.
            format!("stuck.json.{ended}.tmp"),
            // Not named as Gamme's are.
            "notes.tmp".to_owned(),
            "settings.json.old.tmp".to_owned(),
            format!("settings.json.{ended}"),
        ];
        for name in &kept {
            let age = match name.split('.').next() {
                Some("fresh") => std::time::Duration::ZERO,
                Some("stuck") => day / 4,
                _ => day,
            };
            leave(name, age);
        }

        save(&config.0, &Settings::default()).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&config.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let mut wanted = kept.to_vec();
        wanted.push("settings.json".to_owned());
        wanted.sort();
        assert_eq!(names, wanted);
    }

    #[test]
    fn a_key_missing_is_its_default_and_a_file_that_cannot_be_read_is_a_reason() {
        let config = Temp::new("unreadable");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), r#"{"midi_in":"Keystation 49"}"#).unwrap();
        assert_eq!(
            read(&config.0).unwrap(),
            Settings {
                midi_in: Some("Keystation 49".into()),
                ..Settings::default()
            }
        );
        // A piano this version does not know is the default one, and is kept as it is.
        std::fs::write(file(&config.0), r#"{"piano":"giant"}"#).unwrap();
        let unknown = read(&config.0).unwrap();
        assert_eq!(unknown.piano, "giant");
        assert_eq!(unknown.font().id, soundfont::SMALL_PIANO.id);
        for text in [
            "not json",
            r#"{"midi_out":3}"#,
            r#"{"piano":null}"#,
            "[1]",
            "\"text\"",
        ] {
            std::fs::write(file(&config.0), text).unwrap();
            let why = read(&config.0).unwrap_err();
            assert!(why.starts_with("settings.json: "), "{text}: {why}");
        }
    }

    /// The file as a JSON value.
    fn kept_file(config: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(file(config)).unwrap()).unwrap()
    }

    #[test]
    fn keys_this_version_does_not_know_are_kept_through_a_change() {
        let config = Temp::new("extra");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(
            file(&config.0),
            r#"{"piano":"grand","metronome":{"on":true,"bpm":[60,72]},"theme":"dusk","gain":0.5,"later":null}"#,
        )
        .unwrap();
        let mut settings = read(&config.0).unwrap();
        assert_eq!(settings.piano, "grand");
        assert_eq!(settings.extra.len(), 4);
        // A change made in the page, and kept.
        settings.touch = Touch::Heavy;
        settings.midi_in = Some("Keystation 49".into());
        save(&config.0, &settings).unwrap();
        let after = kept_file(&config.0);
        assert_eq!(
            after["metronome"],
            serde_json::json!({"on": true, "bpm": [60, 72]})
        );
        assert_eq!(after["theme"], "dusk");
        assert_eq!(after["gain"], 0.5);
        assert!(after["later"].is_null() && after.get("later").is_some());
        assert_eq!(after["touch"], "heavy");
        assert_eq!(after["midi_in"], "Keystation 49");
        // And they are read again, and kept again.
        let again = read(&config.0).unwrap();
        assert_eq!(again, settings);
        save(&config.0, &again).unwrap();
        assert_eq!(kept_file(&config.0), after);
        // The defaults have none.
        assert!(Settings::default().extra.is_empty());
    }

    #[test]
    fn a_touch_or_latency_that_cannot_be_read_is_written_back_until_it_is_changed() {
        let config = Temp::new("unread");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(
            file(&config.0),
            r#"{"piano":"grand","touch":"firm","latency_ms":"fast"}"#,
        )
        .unwrap();
        let mut settings = read(&config.0).unwrap();
        assert_eq!(settings.touch, Touch::Light);
        assert_eq!(settings.latency_ms, 0);
        // Something else is changed: the two values are as the file had them.
        settings.piano = "upright".into();
        save(&config.0, &settings).unwrap();
        let after = kept_file(&config.0);
        assert_eq!(after["piano"], "upright");
        assert_eq!(after["touch"], "firm");
        assert_eq!(after["latency_ms"], "fast");
        // The touch is chosen: it is the file's no more, the latency's is still.
        settings.touch = Touch::Normal;
        save(&config.0, &settings).unwrap();
        let after = kept_file(&config.0);
        assert_eq!(after["touch"], "normal");
        assert_eq!(after["latency_ms"], "fast");
        // A calibration measures it: the same.
        settings.latency_ms = 31;
        save(&config.0, &settings).unwrap();
        assert_eq!(kept_file(&config.0)["latency_ms"], 31);
        // Read again, nothing is left to write back.
        assert!(read(&config.0).unwrap().unread.is_empty());
        // A value that is read as it is, is not held back.
        std::fs::write(file(&config.0), r#"{"touch":"heavy","latency_ms":-17}"#).unwrap();
        assert!(read(&config.0).unwrap().unread.is_empty());
    }

    #[test]
    fn a_value_that_cannot_be_read_is_replaced_by_the_one_chosen_though_it_was_read_as_it() {
        let config = Temp::new("unread-chosen");
        std::fs::create_dir_all(&config.0).unwrap();
        let text = r#"{"touch":"firm","latency_ms":"fast"}"#;
        std::fs::write(file(&config.0), text).unwrap();
        let now = choose("touch", &config.0, |it| it.touch = Touch::Light).unwrap();
        let after = kept_file(&config.0);
        assert_eq!(after["touch"], "light", "what was chosen is not written");
        assert_eq!(after["latency_ms"], "fast", "it was not chosen");
        assert_eq!(read(&config.0).unwrap(), now);
    }

    #[test]
    fn the_effects_chosen_as_they_are_keep_what_a_newer_gamme_left_out() {
        let config = Temp::new("effects-chosen");
        std::fs::create_dir_all(&config.0).unwrap();
        let set = |effects: Value, on: bool| {
            let text = serde_json::json!({ "effects": effects }).to_string();
            std::fs::write(file(&config.0), text).unwrap();
            choose("effects", &config.0, |it| {
                it.effects = it.effects.switched(on)
            })
            .unwrap();
            kept_file(&config.0)["effects"].clone()
        };
        let newer = serde_json::json!({"strength": "strong", "without": ["confetti"]});
        assert_eq!(set(newer.clone(), true), newer, "what was left out is lost");
        let off = serde_json::json!({"strength": "off", "without": ["confetti"]});
        assert_eq!(set(off.clone(), false), off, "what was left out is lost");
        // A strength that is not known does not say that they are on.
        let huge = serde_json::json!({"strength": "huge"});
        let medium = serde_json::json!({"strength": "medium", "without": []});
        assert_eq!(set(huge, true), medium, "what was chosen is not written");
    }

    #[test]
    fn the_effects_are_on_until_turned_off_and_a_later_one_is_kept() {
        let config = Temp::new("effects");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), r#"{"piano":"grand"}"#).unwrap();
        assert_eq!(read(&config.0).unwrap().effects.strength, Strength::Medium);
        // Turned off by an earlier version, they stay so.
        std::fs::write(
            file(&config.0),
            r#"{"effects":{"strength":"off","without":["shake"]}}"#,
        )
        .unwrap();
        let off = read(&config.0).unwrap();
        assert!(!off.effects.on());
        save(&config.0, &off).unwrap();
        assert_eq!(
            kept_file(&config.0)["effects"],
            serde_json::json!({"strength": "off", "without": ["shake"]})
        );
        std::fs::write(
            file(&config.0),
            r#"{"piano":"grand","effects":{"strength":"huge","without":["confetti"]}}"#,
        )
        .unwrap();
        let mut settings = read(&config.0).unwrap();
        assert_eq!(settings.effects, Effects::default());
        assert_eq!(settings.piano, "grand");
        settings.touch = Touch::Heavy;
        save(&config.0, &settings).unwrap();
        assert_eq!(kept_file(&config.0)["effects"]["strength"], "huge");
        // Chosen here, they are this version's.
        settings.effects = Effects::new(Strength::Medium).toggled(Effect::Wave);
        save(&config.0, &settings).unwrap();
        assert_eq!(read(&config.0).unwrap().effects, settings.effects);
    }

    #[test]
    fn a_change_is_made_on_what_the_file_holds_by_then() {
        let config = Temp::new("change");
        // The folder is made by the first one.
        let first = change(&config.0, None, |it| it.touch = Touch::Heavy).unwrap();
        assert_eq!(first.touch, Touch::Heavy);
        let second = change(&config.0, None, |it| it.latency_ms = 12).unwrap();
        assert_eq!((second.touch, second.latency_ms), (Touch::Heavy, 12));
        assert_eq!(read(&config.0).unwrap(), second);
    }

    #[test]
    fn a_choice_written_late_leaves_a_later_one_and_no_other() {
        let config = Temp::new("change-late");
        let asked = SystemTime::now() - Duration::from_secs(3);
        change(&config.0, None, |it| it.touch = Touch::Heavy).unwrap();
        let normal = |it: &mut Settings| it.touch = Touch::Normal;
        let late = change_asked("touch", asked, &config.0, None, normal).unwrap();
        assert_eq!(late.touch, Touch::Heavy, "an older choice took its place");
        assert_eq!(read(&config.0).unwrap(), late);
        // Another setting was not chosen since.
        let latency = |it: &mut Settings| it.latency_ms = 12;
        change_asked("latency_ms", asked, &config.0, None, latency).unwrap();
        let now = read(&config.0).unwrap();
        assert_eq!((now.touch, now.latency_ms), (Touch::Heavy, 12));
        // Chosen by a clock since set back, a setting can still be changed.
        let mut ahead = now;
        let tomorrow = SystemTime::now() + Duration::from_secs(24 * 60 * 60);
        ahead.chosen_at.insert("touch".into(), in_ms(tomorrow));
        save(&config.0, &ahead).unwrap();
        let now = SystemTime::now();
        let now = change_asked("touch", now, &config.0, None, normal).unwrap();
        assert_eq!(now.touch, Touch::Normal, "a clock set back holds it");
    }

    /// A switch chosen last as the disk still has it: the choice before it is not written yet.
    #[test]
    fn a_choice_of_what_is_already_kept_is_the_last_one_all_the_same() {
        let config = Temp::new("change-same");
        let hands = |shown: bool, ago: u64| {
            let asked = SystemTime::now() - Duration::from_secs(ago);
            change_asked("hands", asked, &config.0, None, |it| it.hands = shown).unwrap();
        };
        hands(true, 60);
        hands(false, 3600);
        assert!(
            read(&config.0).unwrap().hands,
            "an older choice took the place of a later one"
        );
    }

    #[test]
    fn moments_that_cannot_be_read_lose_no_setting() {
        let config = Temp::new("moments-damaged");
        std::fs::create_dir_all(&config.0).unwrap();
        let text = r#"{"touch":"heavy","chosen_at":"yesterday"}"#;
        std::fs::write(file(&config.0), text).unwrap();
        assert_eq!(read(&config.0).unwrap().touch, Touch::Heavy);
        let now = change(&config.0, None, |it| it.latency_ms = 12).unwrap();
        assert_eq!((now.touch, now.latency_ms), (Touch::Heavy, 12));
    }

    #[test]
    fn changes_made_at_once_are_all_kept() {
        let config = Temp::new("change-at-once");
        // One a loaded machine keeps waiting too long is refused, and says so.
        let make = || {
            let made = (0..10).map(|_| change(&config.0, None, |it| it.latency_ms += 1));
            made.filter(Result::is_ok).count()
        };
        let accepted: usize = std::thread::scope(|scope| {
            let makers: Vec<_> = (0..4).map(|_| scope.spawn(make)).collect();
            makers.into_iter().map(|maker| maker.join().unwrap()).sum()
        });
        assert!(accepted > 0, "every change was refused");
        let kept = read(&config.0).unwrap().latency_ms;
        assert_eq!(
            kept, accepted as i32,
            "changes said to be kept are not, of {accepted}"
        );
    }

    #[test]
    fn a_folder_another_gamme_holds_gives_timed_out_and_changes_nothing() {
        let config = Temp::new("change-held");
        let kept = change(&config.0, None, |it| it.latency_ms = 12).unwrap();
        // Opened apart, it is held against this process as against another.
        let other = File::open(&config.0).unwrap();
        other.lock().unwrap();
        let soon = Duration::from_millis(50);
        let late = |it: &mut Settings| it.latency_ms = 30;
        let changed = change_within(soon, Asked::Now, None, &config.0, None, late);
        assert_eq!(
            changed.map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert_eq!(read(&config.0).unwrap(), kept);
        other.unlock().unwrap();
        change(&config.0, None, |it| it.latency_ms = 30).unwrap();
        assert_eq!(read(&config.0).unwrap().latency_ms, 30);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_by_a_change_unless_what_is_shown_is_given() {
        let config = Temp::new("change-damaged");
        std::fs::create_dir_all(&config.0).unwrap();
        std::fs::write(file(&config.0), "{ not json").unwrap();
        let changed = change(&config.0, None, |it| it.touch = Touch::Heavy);
        assert!(changed.is_err(), "it is changed all the same");
        let text = std::fs::read_to_string(file(&config.0)).unwrap();
        assert_eq!(text, "{ not json");
        let aside = config.0.join("settings.json.unreadable");
        assert!(!aside.exists());

        let shown = Settings {
            check_updates: false,
            ..Settings::default()
        };
        let kept = change(&config.0, Some(&shown), |it| it.touch = Touch::Heavy).unwrap();
        assert_eq!((kept.touch, kept.check_updates), (Touch::Heavy, false));
        assert_eq!(read(&config.0).unwrap(), kept);
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "{ not json");
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_an_error() {
        let config = Temp::new("change-nowhere");
        // A file stands where the folder should be: no right makes up for it, not even root's.
        std::fs::write(&config.0, "").unwrap();
        let changed = change(&config.0.join("gamme"), None, |it| it.latency_ms = 30);
        let _ = std::fs::remove_file(&config.0);
        assert!(changed.is_err());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_put_aside_before_the_page_replaces_it() {
        let config = Temp::new("aside");
        std::fs::create_dir_all(&config.0).unwrap();
        for text in ["{ not json", r#"{"midi_out":3,"future":1}"#] {
            std::fs::write(file(&config.0), text).unwrap();
            assert!(read(&config.0).is_err());
            // The page shows the defaults and saves a choice over the file.
            save(&config.0, &Settings::default()).unwrap();
            let aside = config.0.join("settings.json.unreadable");
            assert_eq!(std::fs::read_to_string(&aside).unwrap(), text);
            assert_eq!(mode(&aside), 0o600);
            assert_eq!(read(&config.0).unwrap(), Settings::default());
            // What is readable is not put aside, so the copy is not replaced by the defaults.
            save(&config.0, &Settings::default()).unwrap();
            assert_eq!(std::fs::read_to_string(&aside).unwrap(), text);
            std::fs::remove_file(&aside).unwrap();
        }
        // A file that is fine, or none, leaves nothing beside it.
        save(&config.0, &Settings::default()).unwrap();
        let names: Vec<_> = std::fs::read_dir(&config.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
    }

    #[test]
    fn a_midi_output_chosen_replaces_the_built_in_piano() {
        let ports = Arc::new(FakePorts::new(&["Digital Piano 20:0"], &[]));
        let (built_in, font) = Settings::default().audio(ports.clone());
        assert_eq!(built_in.label(), None);
        assert!(built_in.needs_soundfont());
        assert_eq!(font.id, soundfont::SMALL_PIANO.id);

        let chosen = Settings {
            piano: soundfont::CONCERT_GRAND.id.into(),
            midi_out: Some("Digital Piano".into()),
            midi_in: None,
            touch: Touch::Fixed,
            latency_ms: 0,
            ..Settings::default()
        };
        let (midi, font) = chosen.audio(ports);
        assert_eq!(midi.label().unwrap(), "MIDI output “Digital Piano”");
        assert!(!midi.needs_soundfont());
        assert!(midi.fallback().is_some(), "the built-in piano stands by");
        assert_eq!(font.id, soundfont::CONCERT_GRAND.id);
    }
}
