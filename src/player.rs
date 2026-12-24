//! A piece being played: its timeline, its clock, and the output that sounds it: the built-in
//! piano, or a MIDI output (`midi_out.rs`), both an [`Audio`].
//!
//! The window holds a [`Player`] and calls it: `play`, `pause`, `seek_measure`, `set_speed`. The
//! first `play` has the output made ready on a thread of its own (for the built-in piano, the
//! SoundFont fetched if it is not there yet, loaded, the audio output opened) and the clock starts
//! when it is; what the window shows meanwhile is [`Player::sound`] and [`Player::progress`]. The
//! thread keeps the output (a `cpal` stream is not `Send`) until the player goes.
//!
//! An output that cannot be opened, or that is lost while the piece plays (a MIDI port unplugged),
//! gives way to its [`Audio::fallback`] when it has one: the piece goes on from where it stood and
//! [`Player::notice`] says what happened. The pedal the player holds then goes to what takes over.
//!
//! The keys the player strikes (MIDI in) sound on the same output, through [`Player::keys`]:
//! [`Player::warm`] opens it without playing, so that they sound before the piece does.

use std::any::Any;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustysynth::SoundFont as RustySoundFont;

use crate::clock::{Clock, Speed};
use crate::piano::{self, Hands};
use crate::practice::Chords;
use crate::soundfont::{self, Fetcher, Font, Progress};
use crate::timeline::{PartHand, Timeline};
use crate::touch::Touch;
use crate::wall_clock::WallClock;

/// How long a player that goes waits for its output to be closed: a port that does not answer
/// must not hold the window.
const CLOSE_WAIT: Duration = Duration::from_millis(500);

/// Where the sound of the piece stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Nothing asked for yet: the first `play` prepares it.
    Off,
    /// The SoundFont is being fetched, checked, unpacked or loaded: see [`Player::progress`].
    Preparing,
    Ready,
    Failed(String),
}

/// What opens the sound once the SoundFont is there; the real one is [`Builtin`].
pub trait Audio: Send + Sync {
    /// The open output, which must stay alive for as long as the piece may sound. It stays on
    /// the thread that made it. `lost` is set when the output stops working (a device unplugged).
    fn open(
        &self,
        soundfont: &Path,
        timeline: &Timeline,
        clock: &Clock,
        hands: &Hands,
        lost: &Arc<AtomicBool>,
    ) -> Result<Box<dyn Any>, String>;

    /// Whether `open` is given a SoundFont to play: the built-in piano's, not a MIDI output's.
    fn needs_soundfont(&self) -> bool {
        true
    }

    /// What the output is called, when it is not the built-in piano ("MIDI output “Piano”").
    fn label(&self) -> Option<String> {
        None
    }

    /// What plays instead when this output cannot be opened or is lost.
    fn fallback(&self) -> Option<Arc<dyn Audio>> {
        None
    }

    /// A key the player strikes (`velocity` above 0) or lets go, on the input port `from` (its
    /// id), sounded on the output open now; nothing when none is. Called on MIDI's threads, or on the
    /// window's as the keys go to another page (`MidiIn::attach`).
    fn live(&self, _key: u8, _velocity: u8, _from: &str) {}

    /// The player's sustain pedal (its value, 64 and above down), as [`Audio::live`]. An output that
    /// takes over is also given the pedal held then, on whichever thread puts it in place and with
    /// no port (`from` is empty); the player's lock is held, so it must not wait there.
    fn live_pedal(&self, _value: u8, _from: &str) {}
}

/// The built-in piano: `rustysynth` on the default output.
#[derive(Default)]
pub struct Builtin {
    /// The player's keys, read by the output each one opens.
    keys: piano::LiveKeys,
    /// How the player's keys are struck (the settings'): the piece's notes are not touched by it.
    touch: Touch,
}

impl Builtin {
    pub fn new(touch: Touch) -> Self {
        Self {
            keys: piano::LiveKeys::default(),
            touch,
        }
    }
}

impl Audio for Builtin {
    fn open(
        &self,
        soundfont: &Path,
        timeline: &Timeline,
        clock: &Clock,
        hands: &Hands,
        lost: &Arc<AtomicBool>,
    ) -> Result<Box<dyn Any>, String> {
        let file = File::open(soundfont).map_err(|e| format!("cannot open the SoundFont: {e}"))?;
        let font = RustySoundFont::new(&mut BufReader::new(file))
            .map_err(|e| format!("cannot read the SoundFont: {e}"))?;
        let output = piano::start(&Arc::new(font), timeline, clock, hands, lost, &self.keys)?;
        Ok(Box::new(output))
    }

    fn live(&self, key: u8, velocity: u8, _from: &str) {
        // On MIDI's thread, before the ring: the audio callback only plays what it finds.
        self.keys.push(key, self.touch.velocity(velocity));
    }

    fn live_pedal(&self, value: u8, _from: &str) {
        self.keys.push_pedal(value);
    }
}

/// The keys the player strikes, to the player's output, whichever it is now (the one chosen or
/// the built-in piano that took over). Cloned to MIDI in's threads.
#[derive(Clone)]
pub struct Keys(Arc<Shared>);

impl Keys {
    pub fn note(&self, key: u8, velocity: u8, from: &str) {
        self.0.audio().live(key, velocity, from);
    }

    pub fn pedal(&self, value: u8, from: &str) {
        // Kept and the output read in one go: an output that gives way right after hands on this
        // value, and one that gave way before is not the one it is sent to.
        let audio = {
            let mut current = self.0.current();
            current.pedal = value;
            current.audio.clone()
        };
        audio.live_pedal(value, from);
    }
}

/// The output in place, and what the one that takes over from it must know.
struct Current {
    /// What sounds the piece: the one the player was given, then its fallback if it gave way.
    audio: Arc<dyn Audio>,
    /// The player's pedal as he left it last.
    pedal: u8,
}

struct Shared {
    current: Mutex<Current>,
    /// What the window is to say once: the output was replaced, and why.
    notice: Mutex<Option<String>>,
    /// An output gave way and its fallback is not open yet: what is to be said of it, which is
    /// not said before the fallback plays (it may fail to open too).
    pending: Mutex<Option<String>>,
    sound: Mutex<Sound>,
    /// The player pressed play and the clock has not started yet.
    play_when_ready: AtomicBool,
    /// The flag of the output opened last, set by its error callback (an atomic: nothing else is
    /// allowed there). Each output has its own: one that is closing, and says it is lost on its
    /// way out, must not condemn the output that took its place.
    device_lost: Mutex<Arc<AtomicBool>>,
    progress: Progress,
}

pub struct Player {
    /// Made with the piece's measures and the player's chords, for the loop and the wait.
    pub clock: Clock,
    pub timeline: Arc<Timeline>,
    /// The hands the computer plays.
    pub hands: Hands,
    /// The player's chords, the clock's to wait at and the window's to judge.
    pub chords: Arc<Chords>,
    data: PathBuf,
    font: Font,
    fetcher: Arc<dyn Fetcher>,
    shared: Arc<Shared>,
    /// Dropping it ends the thread that holds the output.
    stop: Mutex<Option<Sender<()>>>,
    /// That thread, so that the next one waits for the output to be closed before it opens its own.
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Player {
    /// `data` is `$XDG_DATA_HOME/gamme`.
    pub fn new(
        timeline: Timeline,
        data: PathBuf,
        font: Font,
        fetcher: Arc<dyn Fetcher>,
        audio: Arc<dyn Audio>,
    ) -> Self {
        let chords = Chords::of(&timeline);
        Self {
            clock: Clock::with_marks(timeline.duration_ms(), &chords.marks(&timeline)),
            hands: Hands::of(&timeline),
            timeline: Arc::new(timeline),
            chords: Arc::new(chords),
            data,
            font,
            fetcher,
            shared: Arc::new(Shared {
                current: Mutex::new(Current { audio, pedal: 0 }),
                notice: Mutex::new(None),
                pending: Mutex::new(None),
                sound: Mutex::new(Sound::Off),
                play_when_ready: AtomicBool::new(false),
                device_lost: Mutex::new(Arc::new(AtomicBool::new(false))),
                progress: Progress::default(),
            }),
            stop: Mutex::new(None),
            thread: Mutex::new(None),
        }
    }

    pub fn sound(&self) -> Sound {
        let mut sound = self.shared.sound.lock().expect("the sound's lock");
        if *sound == Sound::Ready && self.shared.lost() {
            if self.shared.fall_back("was lost") {
                // The piece goes on from where it stood, on what takes over.
                let was_playing = self.clock.playing() || self.shared.play_when_ready.load(Relaxed);
                self.clock.pause();
                self.shared.play_when_ready.store(was_playing, Relaxed);
                *sound = Sound::Preparing;
                drop(sound);
                self.prepare();
                return Sound::Preparing;
            }
            // The piece would run on in silence: stop it and say why.
            *sound = Sound::Failed("the audio output was lost".into());
            self.shared.play_when_ready.store(false, Relaxed);
            self.clock.pause();
        }
        sound.clone()
    }

    /// What the window is to tell the player, once: the output was replaced by the built-in
    /// piano, and why.
    pub fn notice(&self) -> Option<String> {
        self.shared.notice.lock().expect("the notice's lock").take()
    }

    /// What the piece sounds on, when it is not the built-in piano ("MIDI output “Piano”").
    pub fn output_label(&self) -> Option<String> {
        self.shared.audio().label()
    }

    pub fn progress(&self) -> &Progress {
        &self.shared.progress
    }

    pub fn font(&self) -> &Font {
        &self.font
    }

    /// Where the keys the player strikes go to be heard.
    pub fn keys(&self) -> Keys {
        Keys(self.shared.clone())
    }

    /// Makes the output ready without playing, if nothing was asked of it yet: the keys the
    /// player strikes are heard before the piece plays.
    pub fn warm(&self) {
        let mut sound = self.shared.sound.lock().expect("the sound's lock");
        if *sound == Sound::Off {
            *sound = Sound::Preparing;
            drop(sound);
            self.prepare();
        }
    }

    /// Moves the clock on by the wall clock while no output does (`wall_clock.rs`). A piece that
    /// ends so was played: the wish to play it ends with it, or it would start again by itself once
    /// the piano is ready. Under the lock the thread that makes the piano ready takes to say it is:
    /// the piece never ends between that thread's look at the wish and its play.
    pub fn tick(&self, wall: &mut WallClock, now: Instant) {
        let _sound = self.shared.sound.lock().expect("the sound's lock");
        wall.tick_at(&self.clock, now);
        if self.clock.ended() {
            self.shared.play_when_ready.store(false, Relaxed);
        }
    }

    /// Whether the piece is playing, or will as soon as the piano is ready.
    pub fn wants_to_play(&self) -> bool {
        self.clock.playing() || self.shared.play_when_ready.load(Relaxed)
    }

    pub fn play(&mut self) {
        // Looks first, so that a lost output is seen as lost.
        self.sound();
        // The state and the wish to play change together, under the lock the thread that makes
        // the piano ready takes to say it is: a play is never lost between the two.
        let mut sound = self.shared.sound.lock().expect("the sound's lock");
        // From its start: a piece at its end once the piano is ready was played meanwhile.
        if *sound != Sound::Ready && self.clock.ended() {
            self.clock.seek_ms(0.);
        }
        match &*sound {
            Sound::Ready => self.clock.play(),
            Sound::Preparing => self.shared.play_when_ready.store(true, Relaxed),
            Sound::Off | Sound::Failed(_) => {
                self.shared.play_when_ready.store(true, Relaxed);
                *sound = Sound::Preparing;
                drop(sound);
                self.prepare();
            }
        }
    }

    pub fn pause(&mut self) {
        let _sound = self.shared.sound.lock().expect("the sound's lock");
        self.shared.play_when_ready.store(false, Relaxed);
        self.clock.pause();
    }

    pub fn toggle(&mut self) {
        if self.wants_to_play() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Gives the piece's parts to `hands`, one per part. The piece is paused where it stands, what
    /// sounds of it let go; the output stays open, or goes on being made ready, and reads the new
    /// hands from the same atomics as before.
    pub fn give_hands(&mut self, hands: &[PartHand]) {
        self.pause();
        // Paused, it is what was played: the window's is ahead of it while the piece plays, and the
        // notes in between would never be struck.
        let at = self.clock.position_ms();
        let timeline = self.timeline.with_hands(hands);
        let chords = Chords::of(&timeline);
        self.hands.give(&timeline);
        self.clock.set_gates(&chords.marks(&timeline).gates_ms);
        self.timeline = Arc::new(timeline);
        self.chords = Arc::new(chords);
        // A seek, not the pause alone: played again before the output rendered anything of the pause,
        // the notes that sounded are let go all the same, and the chords released are owed again.
        self.clock.seek_ms(at);
    }

    pub fn set_speed(&self, percent: u32) {
        self.clock.set_speed(Speed::new(percent));
    }

    pub fn seek_measure(&self, index: usize) -> bool {
        self.clock.seek_measure(&self.timeline, index)
    }

    /// Stops what `prepare` started; the part of a download is kept.
    pub fn cancel_download(&self) {
        self.shared.progress.cancel();
    }

    /// Lets the output go and waits for it to be closed (its keys let go), for `wait` at most:
    /// what the window does when it quits, since a thread that is detached is not waited for.
    pub fn shutdown(&self, wait: Duration) {
        self.shared.progress.cancel();
        // The thread ends with its sender, and drops the output.
        self.stop.lock().expect("the stop's lock").take();
        let Some(thread) = self.thread.lock().expect("the thread's lock").take() else {
            return;
        };
        let (done, finished) = mpsc::channel::<()>();
        let waiter = std::thread::Builder::new()
            .name("gamme-audio-wait".into())
            .spawn(move || {
                let _ = thread.join();
                let _ = done.send(());
            });
        if waiter.is_ok() {
            let _ = finished.recv_timeout(wait);
        }
    }

    /// Starts the thread that makes the output ready; the state is `Preparing` already.
    fn prepare(&self) {
        // A new job: what the last one met does not apply to it.
        self.shared.progress.reset();
        self.shared.fresh_lost();
        let previous = self.thread.lock().expect("the thread's lock").take();
        let (stop, stopped) = mpsc::channel::<()>();
        // The last output's thread ends with its sender, and lets its keys go.
        *self.stop.lock().expect("the stop's lock") = Some(stop);
        let job = Job {
            shared: self.shared.clone(),
            data: self.data.clone(),
            font: self.font,
            fetcher: self.fetcher.clone(),
            timeline: self.timeline.clone(),
            clock: self.clock.clone(),
            hands: self.hands.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("gamme-audio".into())
            .spawn(move || {
                // The last output is closed first: it renders no more, so it cannot take the
                // clock again after it is released, and a MIDI port is let go of before the
                // next one opens.
                if let Some(previous) = previous {
                    let _ = previous.join();
                }
                // An output lost or never made drives the clock no more: the wall clock does
                // until the new one renders.
                job.clock.release();
                let output = job.run();
                // The output lives until the player goes (the channel closes).
                let _ = stopped.recv();
                drop(output);
            });
        match spawned {
            Ok(thread) => *self.thread.lock().expect("the thread's lock") = Some(thread),
            Err(error) => self
                .shared
                .fail(format!("cannot start the audio thread: {error}")),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // A window closed during the download does not leave curl running; the part is kept.
        // The output is closed, and a MIDI one lets its keys go, before the player is gone.
        self.shutdown(CLOSE_WAIT);
    }
}

struct Job {
    shared: Arc<Shared>,
    data: PathBuf,
    font: Font,
    fetcher: Arc<dyn Fetcher>,
    timeline: Arc<Timeline>,
    clock: Clock,
    hands: Hands,
}

impl Job {
    /// Opens `audio`: the SoundFont first when it plays one.
    fn open(&self, audio: &dyn Audio) -> Result<Box<dyn Any>, String> {
        // The output's own flag: a dead one's cannot say this one is lost.
        let lost = self.shared.fresh_lost();
        let soundfont = if audio.needs_soundfont() {
            soundfont::install(
                &self.font,
                &self.data,
                &*self.fetcher,
                &self.shared.progress,
            )
            .map_err(|e| e.to_string())?
        } else {
            PathBuf::new()
        };
        audio.open(&soundfont, &self.timeline, &self.clock, &self.hands, &lost)
    }

    fn run(self) -> Option<Box<dyn Any>> {
        let mut opened = self.open(&*self.shared.audio());
        if let Err(why) = &opened
            && self.shared.fall_back(&format!("cannot be used ({why})"))
        {
            opened = self.open(&*self.shared.audio());
        }
        match opened {
            Ok(output) => {
                // An output gave way: it is said now that what takes over plays.
                if let Some(said) = self
                    .shared
                    .pending
                    .lock()
                    .expect("the notice's lock")
                    .take()
                {
                    *self.shared.notice.lock().expect("the notice's lock") =
                        Some(format!("{said} The built-in piano plays instead."));
                }
                // Ready and the start of a piece asked for meanwhile, in one go. The output moves
                // the clock from the moment it opens: the piece may have ended on it already.
                let mut sound = self.shared.sound.lock().expect("the sound's lock");
                *sound = Sound::Ready;
                if self.shared.play_when_ready.swap(false, Relaxed) && !self.clock.ended() {
                    self.clock.play();
                }
                Some(output)
            }
            Err(message) => {
                // What gave way is said alone: the failure of what took over is the state's.
                if let Some(said) = self
                    .shared
                    .pending
                    .lock()
                    .expect("the notice's lock")
                    .take()
                {
                    *self.shared.notice.lock().expect("the notice's lock") = Some(said);
                }
                self.shared.fail(message);
                None
            }
        }
    }
}

impl Shared {
    fn current(&self) -> MutexGuard<'_, Current> {
        self.current.lock().expect("the audio's lock")
    }

    fn audio(&self) -> Arc<dyn Audio> {
        self.current().audio.clone()
    }

    /// The flag a new output is opened with, which is the one [`Shared::lost`] reads from now on.
    fn fresh_lost(&self) -> Arc<AtomicBool> {
        let fresh = Arc::new(AtomicBool::new(false));
        *self.device_lost.lock().expect("the lost flag's lock") = fresh.clone();
        fresh
    }

    /// Whether the output opened last says it is lost.
    fn lost(&self) -> bool {
        self.device_lost
            .lock()
            .expect("the lost flag's lock")
            .load(Relaxed)
    }

    /// Puts the output's fallback in its place, if it has one. What is to be told of it (`why`
    /// follows the output's name) waits for the fallback to open. The pedal the player holds goes
    /// to it now: it is not told of it again before the pedal moves.
    fn fall_back(&self, why: &str) -> bool {
        let mut current = self.current();
        let Some(next) = current.audio.fallback() else {
            return false;
        };
        let name = current
            .audio
            .label()
            .unwrap_or_else(|| "The sound output".into());
        *self.pending.lock().expect("the notice's lock") = Some(format!("{name} {why}."));
        if current.pedal > 0 {
            // Before it is in place, so that a later move of the pedal comes after. No port is
            // named: what takes over is the built-in piano, which has no keyboard of its own.
            next.live_pedal(current.pedal, "");
        }
        current.audio = next;
        true
    }

    fn fail(&self, message: String) {
        self.play_when_ready.store(false, Relaxed);
        *self.sound.lock().expect("the sound's lock") = Sound::Failed(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi_in::{self, MidiIn, Pedal, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::midi_out::{MidiOut, PEDAL_DOWN, PortInfo};
    use crate::piano::{Renderer, Sink};
    use crate::soundfont::{Archive, Error};
    use crate::timeline::{Hand, Note};

    #[test]
    fn the_built_in_piano_shapes_the_players_keys_by_the_touch_before_the_ring() {
        let strike = |touch: Touch| {
            let piano = Builtin::new(touch);
            piano.live(60, 30, "20:0");
            piano.live(60, 0, "20:0");
            piano.live_pedal(127, "20:0");
            piano.keys.take_keys()
        };
        assert_eq!(strike(Touch::Normal), [(60, 30), (60, 0)]);
        // A soft key lifted, a key let go still a release.
        assert_eq!(strike(Touch::Light), [(60, 62), (60, 0)]);
        assert_eq!(strike(Touch::Heavy), [(60, 15), (60, 0)]);
        assert_eq!(strike(Touch::Fixed), [(60, 100), (60, 0)]);
        // The settings' default.
        assert_eq!(strike(Builtin::default().touch), strike(Touch::Light));
    }

    /// A fetcher that writes a "SoundFont" of its own and waits to be let go.
    struct Gate {
        released: Arc<AtomicBool>,
        calls: Mutex<u32>,
    }

    impl Fetcher for Gate {
        fn fetch(&self, _: &str, partial: &Path, progress: &Progress) -> Result<(), Error> {
            *self.calls.lock().unwrap() += 1;
            while !self.released.load(Relaxed) {
                if progress.cancelled() {
                    return Err(Error::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            std::fs::write(partial, b"archive")?;
            progress.set_downloaded(7);
            Ok(())
        }
    }

    /// An output that records what it was opened on, and keeps the flag it would set when the
    /// device is lost.
    struct Opened {
        paths: Mutex<Vec<PathBuf>>,
        lost: Mutex<Option<Arc<AtomicBool>>>,
        /// The player's keys it was given.
        keys: Mutex<Vec<(u8, u8)>>,
    }

    impl Opened {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                paths: Mutex::new(Vec::new()),
                lost: Mutex::new(None),
                keys: Mutex::new(Vec::new()),
            })
        }
    }

    impl Audio for Opened {
        fn open(
            &self,
            path: &Path,
            _: &Timeline,
            _: &Clock,
            _: &Hands,
            lost: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            self.paths.lock().unwrap().push(path.to_owned());
            *self.lost.lock().unwrap() = Some(lost.clone());
            Ok(Box::new(()))
        }

        fn live(&self, key: u8, velocity: u8, _: &str) {
            self.keys.lock().unwrap().push((key, velocity));
        }

        /// The pedal, as a key 128 can never be.
        fn live_pedal(&self, value: u8, _: &str) {
            self.keys.lock().unwrap().push((128, value));
        }
    }

    /// A font whose archive is the 7z fixture of `soundfont.rs`' tests, so that a real install
    /// runs: the fetcher below hands that archive out.
    const SEVEN_ZIP: &[u8] = include_bytes!("../tests/fixtures/fake.7z");

    struct Serves(Arc<AtomicBool>);

    impl Fetcher for Serves {
        fn fetch(&self, _: &str, partial: &Path, progress: &Progress) -> Result<(), Error> {
            while !self.0.load(Relaxed) {
                if progress.cancelled() {
                    return Err(Error::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            std::fs::write(partial, SEVEN_ZIP)?;
            progress.set_downloaded(SEVEN_ZIP.len() as u64);
            Ok(())
        }
    }

    fn font() -> Font {
        use sha2::{Digest as _, Sha256};
        let sum: String = Sha256::digest(SEVEN_ZIP)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Font {
            id: "fake",
            name: "Fake piano",
            author: "nobody",
            licence: "CC0 1.0",
            url: "https://example.test/fake.7z",
            archive: Archive::SevenZip,
            archive_bytes: SEVEN_ZIP.len() as u64,
            archive_sha256: Box::leak(sum.into_boxed_str()),
            member: "fake/fake.sf2",
            bytes: 16,
        }
    }

    fn timeline() -> Timeline {
        let note = Note {
            key: 60,
            velocity: 90,
            on_ms: 0.,
            off_ms: 500.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        Timeline::new(vec![note], vec![0., 2000.], 4000.)
    }

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("gamme-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited for {what}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_first_play_fetches_the_soundfont_then_sounds() {
        let data = temp("player-first");
        let gate = Arc::new(AtomicBool::new(false));
        let audio = Opened::new();
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(gate.clone())),
            audio.clone(),
        );
        assert_eq!(player.sound(), Sound::Off);

        player.play();
        assert_eq!(player.sound(), Sound::Preparing);
        assert!(player.wants_to_play());
        // Nothing moves while the piano is not there.
        assert!(!player.clock.playing());

        gate.store(true, Relaxed);
        until("the piano", || player.sound() == Sound::Ready);
        assert!(player.clock.playing());
        assert_eq!(
            *audio.paths.lock().unwrap(),
            [data.join("soundfonts/fake.sf2")]
        );

        // The second play of the session needs nothing.
        player.pause();
        assert!(!player.clock.playing());
        player.play();
        assert!(player.clock.playing());
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_lost_output_stops_the_clock_and_is_said() {
        let data = temp("player-lost");
        let audio = Opened::new();
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            audio.clone(),
        );
        player.play();
        until("the piano", || player.sound() == Sound::Ready);
        assert!(player.clock.playing());

        // What the stream's error callback does.
        audio
            .lost
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .store(true, Relaxed);
        assert_eq!(
            player.sound(),
            Sound::Failed("the audio output was lost".into())
        );
        assert!(!player.clock.playing());
        assert!(!player.wants_to_play());

        // A new play opens the output again.
        player.play();
        until("the piano again", || player.sound() == Sound::Ready);
        assert!(player.clock.playing());
        assert_eq!(audio.paths.lock().unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_pause_while_it_downloads_keeps_the_clock_stopped_when_the_piano_is_ready() {
        let data = temp("player-pause");
        let gate = Arc::new(AtomicBool::new(false));
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(gate.clone())),
            Opened::new(),
        );
        player.play();
        player.pause();
        assert!(!player.wants_to_play());
        gate.store(true, Relaxed);
        until("the piano", || player.sound() == Sound::Ready);
        assert!(!player.clock.playing());
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_failure_is_said_and_the_next_play_tries_again() {
        let data = temp("player-failure");
        let released = Arc::new(AtomicBool::new(false));
        let gate = Arc::new(Gate {
            released: released.clone(),
            calls: Mutex::new(0),
        });
        // `Gate` writes 7 bytes that are not the archive: the check fails.
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            gate.clone(),
            Opened::new(),
        );
        released.store(true, Relaxed);
        player.play();
        until("the failure", || matches!(player.sound(), Sound::Failed(_)));
        assert!(!player.wants_to_play());
        player.play();
        until("the second failure", || {
            matches!(player.sound(), Sound::Failed(_))
        });
        assert!(*gate.calls.lock().unwrap() >= 2);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_warm_player_opens_its_output_without_playing_and_once() {
        let data = temp("player-warm");
        let audio = Opened::new();
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            audio.clone(),
        );
        player.warm();
        until("the piano", || player.sound() == Sound::Ready);
        assert!(!player.clock.playing());
        assert!(!player.wants_to_play());
        // Warm again, or play: the output that is open stays.
        player.warm();
        player.play();
        assert!(player.clock.playing());
        assert_eq!(audio.paths.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_keys_struck_go_to_the_output_in_place_now() {
        let data = temp("player-keys");
        let piano = Opened::new();
        let midi = Midi::new(piano.clone(), false);
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            midi.clone(),
        );
        let keys = player.keys();
        player.play();
        until("the output", || player.sound() == Sound::Ready);
        keys.note(60, 90, "24:0");
        assert_eq!(*midi.keys.lock().unwrap(), [(60, 90)]);
        // The MIDI output is lost: the built-in piano that takes over gets them.
        let (lost, _) = midi.opened.lock().unwrap().clone().unwrap();
        lost.store(true, Relaxed);
        until("the built-in piano", || player.sound() == Sound::Ready);
        keys.note(60, 0, "24:0");
        keys.pedal(127, "24:0");
        assert_eq!(*piano.keys.lock().unwrap(), [(60, 0), (128, 127)]);
        assert_eq!(midi.keys.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(data);
    }

    /// The player's keys as a synthesizer sounds them: a key let go rings on under the pedal. The
    /// piece's apart: those that sound, and all those struck.
    #[derive(Default)]
    struct Heard {
        down: Vec<u8>,
        ringing: Vec<u8>,
        pedal: bool,
        piece: Vec<u8>,
        struck: Vec<u8>,
    }

    impl Sink for Heard {
        fn note_on(&mut self, key: u8, _: u8) {
            self.piece.push(key);
            self.struck.push(key);
        }
        fn note_off(&mut self, key: u8) {
            self.piece.retain(|sounds| *sounds != key);
        }
        fn release_all(&mut self) {
            self.piece.clear();
        }
        fn live_on(&mut self, key: u8, _: u8) {
            self.down.push(key);
            self.ringing.push(key);
        }
        fn live_off(&mut self, key: u8) {
            self.down.retain(|down| *down != key);
            if !self.pedal {
                self.ringing.retain(|ringing| *ringing != key);
            }
        }
        fn live_pedal(&mut self, value: u8) {
            self.pedal = value >= PEDAL_DOWN;
            if !self.pedal {
                self.ringing.clone_from(&self.down);
            }
        }
        fn render(&mut self, _: &mut [f32], _: &mut [f32]) {}
    }

    /// The built-in piano without its device: its keys and the callback's logic, each buffer
    /// rendered when the test asks for one. With another that stands by, a MIDI output: it plays no
    /// SoundFont.
    #[derive(Default)]
    struct Deviceless {
        piano: Builtin,
        /// None once the output is closed.
        renderer: Arc<Mutex<Option<Renderer<Heard>>>>,
        /// The flag its device would set as it is lost.
        lost: Mutex<Arc<AtomicBool>>,
        stands_by: Option<Arc<Deviceless>>,
    }

    /// An open [`Deviceless`]: dropped, it renders no more.
    struct Open(Arc<Mutex<Option<Renderer<Heard>>>>);

    impl Drop for Open {
        fn drop(&mut self) {
            self.0.lock().unwrap().take();
        }
    }

    impl Deviceless {
        fn unplug(&self) {
            self.lost.lock().unwrap().store(true, Relaxed);
        }

        fn is_open(&self) -> bool {
            self.renderer.lock().unwrap().is_some()
        }

        /// The piece's keys that sound once `ms` milliseconds more are rendered, and all those
        /// struck since it opened.
        fn piece(&self, ms: usize) -> (Vec<u8>, Vec<u8>) {
            let mut renderer = self.renderer.lock().unwrap();
            let renderer = renderer.as_mut().expect("the output is open");
            renderer.render(&mut vec![0.; ms], &mut vec![0.; ms]);
            let heard = renderer.sink();
            (heard.piece.clone(), heard.struck.clone())
        }

        /// The player's keys that ring once a buffer more is rendered.
        fn ringing(&self) -> Vec<u8> {
            let mut renderer = self.renderer.lock().unwrap();
            let renderer = renderer.as_mut().expect("the built-in piano is open");
            renderer.render(&mut [0.; 8], &mut [0.; 8]);
            renderer.sink().ringing.clone()
        }
    }

    impl Audio for Deviceless {
        fn open(
            &self,
            _: &Path,
            timeline: &Timeline,
            clock: &Clock,
            hands: &Hands,
            lost: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            assert!(
                !self.is_open(),
                "what sounded on the last one ended with it"
            );
            *self.lost.lock().unwrap() = lost.clone();
            let renderer = Renderer::new(
                Heard::default(),
                piano::events(timeline),
                clock.clone(),
                hands.clone(),
                1_000,
            )
            .with_live(self.piano.keys.clone());
            *self.renderer.lock().unwrap() = Some(renderer);
            Ok(Box::new(Open(self.renderer.clone())))
        }

        fn needs_soundfont(&self) -> bool {
            self.stands_by.is_none()
        }

        fn fallback(&self) -> Option<Arc<dyn Audio>> {
            let piano = self.stands_by.clone()?;
            Some(piano)
        }

        fn live(&self, key: u8, velocity: u8, from: &str) {
            self.piano.live(key, velocity, from);
        }

        fn live_pedal(&self, value: u8, from: &str) {
            self.piano.live_pedal(value, from);
        }
    }

    /// A player on a simulated MIDI port, the pedal of another keyboard moved to `pedal`, then
    /// the port unplugged: the built-in piano plays when it returns.
    fn unplugged(data: &Path, pedal: Option<u8>) -> (Player, Arc<Deviceless>) {
        let piano = Arc::new(Deviceless::default());
        let ports = Arc::new(FakePorts::new(&["Test piano 20:0"], &[]));
        let player = Player::new(
            timeline(),
            data.to_owned(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Arc::new(MidiOut::new(
                ports.clone(),
                "Test piano".into(),
                piano.clone(),
            )),
        );
        player.warm();
        until("the MIDI output", || player.sound() == Sound::Ready);
        assert!(player.output_label().is_some(), "on the MIDI output");
        if let Some(value) = pedal {
            player.keys().pedal(value, "40:0");
            assert!(ports.sent().contains(&vec![0xB0, 64, value]));
        }
        ports.unplug();
        until("the built-in piano", || {
            player.sound() == Sound::Ready && player.output_label().is_none()
        });
        (player, piano)
    }

    #[test]
    fn a_pedal_held_as_the_midi_output_is_lost_sustains_on_the_built_in_piano() {
        let data = temp("player-pedal-held");
        let (player, piano) = unplugged(&data, Some(127));
        player.keys().note(60, 90, "40:0");
        assert_eq!(piano.ringing(), [60]);
        player.keys().note(60, 0, "40:0");
        assert_eq!(piano.ringing(), [60], "the pedal holds it");
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_pedal_let_up_after_the_midi_output_is_lost_ends_what_it_held() {
        let data = temp("player-pedal-let-up");
        let (player, piano) = unplugged(&data, Some(127));
        player.keys().note(60, 90, "40:0");
        player.keys().note(60, 0, "40:0");
        assert_eq!(piano.ringing(), [60], "the pedal holds it");
        player.keys().pedal(0, "40:0");
        assert!(piano.ringing().is_empty());
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_pedal_held_before_a_midi_output_that_is_not_there_sustains_on_the_built_in_piano() {
        let data = temp("player-pedal-absent");
        let piano = Arc::new(Deviceless::default());
        let player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Midi::new(piano.clone(), true),
        );
        player.keys().pedal(127, "40:0");
        player.warm();
        until("the built-in piano", || player.sound() == Sound::Ready);
        player.keys().note(60, 90, "40:0");
        player.keys().note(60, 0, "40:0");
        assert_eq!(piano.ringing(), [60], "the pedal holds it");
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn no_pedal_held_as_the_midi_output_is_lost_sustains_nothing() {
        let data = temp("player-pedal-none");
        let (player, piano) = unplugged(&data, None);
        player.keys().note(60, 90, "40:0");
        assert_eq!(piano.ringing(), [60]);
        player.keys().note(60, 0, "40:0");
        assert!(piano.ringing().is_empty());
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    /// MIDI in's keys and pedal, to the player's output, as the play screen hands them on.
    struct ToPlayer(Keys);

    impl midi_in::Keys for ToPlayer {
        fn played(&self, played: Played, from: &PortInfo) {
            self.0.note(played.key, played.velocity, &from.id);
        }

        fn pedal(&self, pedal: Pedal, from: &PortInfo) {
            self.0.pedal(pedal.value, &from.id);
        }
    }

    /// A piano that is both a keyboard and the output, unplugged with its pedal down and plugged
    /// back within a second, while another keyboard plays.
    #[test]
    fn a_quick_replug_with_the_pedal_down_does_not_sustain_the_other_keyboard() {
        const PIANO: &str = "Test piano 20:0";
        const KEYBOARD: &str = "Test keyboard 40:0";
        let data = temp("player-quick-replug");
        let piano = Arc::new(Deviceless::default());
        let ports = Arc::new(FakePorts::new(&[PIANO], &[KEYBOARD]));
        ports.plug_input(PIANO, "20:0");
        let player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Arc::new(MidiOut::new(
                ports.clone(),
                "Test piano".into(),
                piano.clone(),
            )),
        );
        player.warm();
        until("the MIDI output", || player.sound() == Sound::Ready);
        let midi = MidiIn::start(ports.clone(), || None);
        let _attached = midi.attach(Arc::new(ToPlayer(player.keys())));
        until("both keyboards", || ports.listened().len() == 2);

        assert!(ports.send_from(PIANO, &[0xB0, 64, 127]));
        // Right after a look, so that one a second later would find it back.
        let looks = ports.looks();
        until("a look", || ports.looks() > looks);
        let unplugged = Instant::now();
        ports.unplug_input(PIANO);
        ports.break_wires();
        // What is sent to it fails: the output is lost.
        ports.send_from(KEYBOARD, &[0x90, 62, 90]);
        ports.send_from(KEYBOARD, &[0x80, 62, 0]);
        // The built-in piano takes over, handed the pedal if it is still down.
        until("the built-in piano", || {
            player.sound() == Sound::Ready && player.output_label().is_none()
        });
        std::thread::sleep(Duration::from_millis(600).saturating_sub(unplugged.elapsed()));
        ports.plug_input(PIANO, "20:0");

        ports.send_from(KEYBOARD, &[0x90, 60, 90]);
        assert_eq!(piano.ringing(), [60]);
        ports.send_from(KEYBOARD, &[0x80, 60, 0]);
        assert!(piano.ringing().is_empty(), "no pedal holds it");
        // The other keyboard's own pedal is the one that counts.
        ports.send_from(KEYBOARD, &[0xB0, 64, 127]);
        ports.send_from(KEYBOARD, &[0x90, 64, 90]);
        ports.send_from(KEYBOARD, &[0x80, 64, 0]);
        assert_eq!(piano.ringing(), [64]);
        ports.send_from(KEYBOARD, &[0xB0, 64, 0]);
        assert!(piano.ringing().is_empty());
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    /// The hands changed while the bass sounds on a MIDI port, and the piece played again at once.
    #[test]
    fn hands_given_on_a_midi_output_end_what_sounds_and_keep_the_port_open() {
        const BASS: u8 = 48;
        let data = temp("player-hands-midi");
        let ports = Arc::new(FakePorts::new(&["Test piano 20:0"], &[]));
        let bytes = include_bytes!("../tests/fixtures/three-voices.mid");
        let midi = MidiOut::new(
            ports.clone(),
            "Test piano".into(),
            Arc::new(Deviceless::default()),
        );
        let mut player = Player::new(
            Timeline::from_smf(bytes).unwrap(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Arc::new(midi),
        );
        player.play();
        let sent = |status: u8| {
            let sent = ports.sent();
            sent.iter().filter(|m| m[..2] == [status, BASS]).count()
        };
        until("the bass", || sent(0x90) == 1);
        // It lasts 2 s: only the change of hands ends it so soon.
        player.give_hands(&[PartHand::Right; 3]);
        assert!(!player.clock.playing());
        assert!(player.chords.get(crate::clock::Wait::Left, 0).is_none());
        player.play();
        until("the bass let go", || sent(0x80) > 0);
        assert!(player.clock.position_ms() < 1_900.);
        assert_eq!((sent(0x90), ports.connections()), (1, 1));
        assert_eq!(player.sound(), Sound::Ready);
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    /// `three-voices.mid` on `output`: the bass, 2 s from the start, is the left hand's, the two
    /// other voices the right's. The built-in piano has its SoundFont once `gate` is open.
    fn three_voices(data: &Path, gate: &Arc<AtomicBool>, output: &Arc<Deviceless>) -> Player {
        let bytes = include_bytes!("../tests/fixtures/three-voices.mid");
        Player::new(
            Timeline::from_smf(bytes).unwrap(),
            data.to_owned(),
            font(),
            Arc::new(Serves(gate.clone())),
            output.clone(),
        )
    }

    /// The voices of [`three_voices`] given to the other hand, each.
    const SWAPPED: [PartHand; 3] = [PartHand::Right, PartHand::Left, PartHand::Left];

    /// How far the piece is when its hands change, in ms: the bass sounds, and the melody's next note
    /// comes 1 ms later.
    const CHANGED_AT: usize = 499;

    /// The window shows the piece past that next note, ahead of what plays it: nothing is late but the
    /// next buffer.
    fn is_shown_further_on(player: &Player) {
        until("the window", || player.clock.position_ms() > 500.);
    }

    /// The piece is at [`CHANGED_AT`] still, plays, and nothing sounds yet on `output`. To its end,
    /// the computer plays the left hand as it is now, each of its notes once, and none rings on.
    fn goes_on_with_the_hands_swapped(player: &Player, output: &Deviceless) {
        assert!(player.clock.playing());
        assert_eq!(
            player.clock.snapshot().position_us,
            CHANGED_AT as u64 * 1_000
        );
        player.hands.set(false, true);
        let (sounding, before) = output.piece(1);
        assert!(sounding.is_empty(), "{sounding:?}");
        assert!(before.is_empty(), "{before:?}");
        let notes = player.timeline.notes().iter();
        let left: Vec<u8> = notes
            .filter(|note| note.part > 0 && note.on_ms > CHANGED_AT as f64)
            .map(|note| note.key)
            .collect();
        assert!(!left.is_empty());
        let (_, struck) = output.piece(player.timeline.duration_ms() as usize);
        assert_eq!(struck, left);
        assert!(output.piece(1).0.is_empty());
        assert!(!player.clock.playing(), "the piece is over");
    }

    #[test]
    fn hands_given_while_the_output_is_made_ready_are_those_it_plays() {
        for played_before_it_is in [true, false] {
            let data = temp("player-hands-preparing");
            let gate = Arc::new(AtomicBool::new(false));
            let output = Arc::new(Deviceless::default());
            let mut player = three_voices(&data, &gate, &output);
            player.play();
            assert_eq!(player.sound(), Sound::Preparing);
            // The window has the piece go on meanwhile, in silence.
            player.clock.play();
            let from = player.clock.snapshot();
            let us = CHANGED_AT as u64 * 1_000;
            assert!(player.clock.advance_unclaimed(&from, us));
            is_shown_further_on(&player);

            player.give_hands(&SWAPPED);
            assert!(!player.wants_to_play());
            if played_before_it_is {
                player.play();
            }
            gate.store(true, Relaxed);
            until("the piano", || player.sound() == Sound::Ready);
            assert_eq!(player.clock.playing(), played_before_it_is);
            player.play();
            goes_on_with_the_hands_swapped(&player, &output);
            drop(player);
            let _ = std::fs::remove_dir_all(data);
        }
    }

    /// The window has seen the loss already, or not yet.
    #[test]
    fn hands_given_as_the_output_is_lost_are_those_the_next_one_plays() {
        for seen in [true, false] {
            let data = temp("player-hands-lost");
            let gate = Arc::new(AtomicBool::new(true));
            let output = Arc::new(Deviceless::default());
            let mut player = three_voices(&data, &gate, &output);
            player.play();
            until("the piano", || player.sound() == Sound::Ready);
            assert!(!output.piece(CHANGED_AT).0.is_empty(), "the piece sounds");
            is_shown_further_on(&player);

            output.unplug();
            let failed = |player: &Player| matches!(player.sound(), Sound::Failed(_));
            assert!(!seen || failed(&player));
            player.give_hands(&SWAPPED);
            assert!(failed(&player) && !player.wants_to_play());
            player.play();
            until("the piano again", || player.sound() == Sound::Ready);
            goes_on_with_the_hands_swapped(&player, &output);
            drop(player);
            let _ = std::fs::remove_dir_all(data);
        }
    }

    /// As the MIDI output is lost, or while the built-in piano is made ready in its place.
    #[test]
    fn hands_given_as_the_built_in_piano_takes_over_are_those_it_plays() {
        for taking_over in [true, false] {
            let data = temp("player-hands-fallback");
            let gate = Arc::new(AtomicBool::new(false));
            let piano = Arc::new(Deviceless::default());
            let midi = Arc::new(Deviceless {
                stands_by: Some(piano.clone()),
                ..Deviceless::default()
            });
            let mut player = three_voices(&data, &gate, &midi);
            player.play();
            until("the MIDI output", || player.sound() == Sound::Ready);
            assert!(!midi.piece(CHANGED_AT).0.is_empty(), "the piece sounds");
            is_shown_further_on(&player);

            midi.unplug();
            if taking_over {
                assert_eq!(player.sound(), Sound::Preparing);
                assert!(player.wants_to_play(), "it goes on by itself");
            }
            player.give_hands(&SWAPPED);
            assert_eq!(player.sound(), Sound::Preparing);
            assert!(!player.wants_to_play());
            player.play();
            gate.store(true, Relaxed);
            until("the built-in piano", || player.sound() == Sound::Ready);
            assert!(!midi.is_open(), "what it sounded ended with it");
            goes_on_with_the_hands_swapped(&player, &piano);
            drop(player);
            let _ = std::fs::remove_dir_all(data);
        }
    }

    #[test]
    fn seek_and_speed_reach_the_clock() {
        let mut player = Player::new(
            timeline(),
            temp("player-seek"),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Opened::new(),
        );
        assert!(player.seek_measure(1));
        assert_eq!(player.clock.snapshot().position_us, 2_000_000);
        assert!(!player.seek_measure(5));
        player.set_speed(10);
        assert_eq!(player.clock.speed(), Speed::MIN);
        player.set_speed(50);
        assert_eq!(player.clock.speed().factor(), 0.5);
        player.pause();
    }

    /// Says it is closed when the player lets go of it.
    struct Closes(Arc<AtomicBool>);

    impl Drop for Closes {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }

    /// A MIDI output as the player sees it: it plays no SoundFont, and the built-in piano (here
    /// `Opened`) stands by.
    struct Midi {
        fallback: Arc<dyn Audio>,
        /// Whether the port is not there.
        absent: bool,
        opened: Mutex<Option<(Arc<AtomicBool>, Arc<AtomicBool>)>>,
        keys: Mutex<Vec<(u8, u8)>>,
    }

    impl Midi {
        fn new(fallback: Arc<dyn Audio>, absent: bool) -> Arc<Self> {
            Arc::new(Self {
                fallback,
                absent,
                opened: Mutex::new(None),
                keys: Mutex::new(Vec::new()),
            })
        }
    }

    impl Audio for Midi {
        fn open(
            &self,
            path: &Path,
            _: &Timeline,
            _: &Clock,
            _: &Hands,
            lost: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            assert_eq!(path, Path::new(""), "no SoundFont for a MIDI output");
            if self.absent {
                return Err("it is not connected".into());
            }
            let closed = Arc::new(AtomicBool::new(false));
            *self.opened.lock().unwrap() = Some((lost.clone(), closed.clone()));
            Ok(Box::new(Closes(closed)))
        }

        fn needs_soundfont(&self) -> bool {
            false
        }

        fn label(&self) -> Option<String> {
            Some("MIDI output “Test piano”".into())
        }

        fn fallback(&self) -> Option<Arc<dyn Audio>> {
            Some(self.fallback.clone())
        }

        fn live(&self, key: u8, velocity: u8, _: &str) {
            self.keys.lock().unwrap().push((key, velocity));
        }
    }

    #[test]
    fn a_midi_output_plays_without_a_soundfont() {
        let data = temp("player-midi");
        // The fetcher would have been asked for the SoundFont, and it waits to be let go.
        let gate = Arc::new(Gate {
            released: Arc::new(AtomicBool::new(false)),
            calls: Mutex::new(0),
        });
        let midi = Midi::new(Opened::new(), false);
        let mut player = Player::new(timeline(), data.clone(), font(), gate.clone(), midi.clone());
        assert_eq!(player.output_label().unwrap(), "MIDI output “Test piano”");
        player.play();
        until("the output", || player.sound() == Sound::Ready);
        assert!(player.clock.playing());
        assert_eq!(*gate.calls.lock().unwrap(), 0);
        assert_eq!(player.notice(), None);

        // The player going closes the output: its keys are let go (see `midi_out`).
        let (_, closed) = midi.opened.lock().unwrap().clone().unwrap();
        assert!(!closed.load(Relaxed));
        drop(player);
        until("the output to close", || closed.load(Relaxed));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_midi_output_that_is_not_there_gives_way_to_the_built_in_piano_and_says_so() {
        let data = temp("player-midi-absent");
        let piano = Opened::new();
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Midi::new(piano.clone(), true),
        );
        player.play();
        until("the built-in piano", || player.sound() == Sound::Ready);
        assert!(
            player.clock.playing(),
            "the piece plays, on the other output"
        );
        assert_eq!(piano.paths.lock().unwrap().len(), 1);
        assert_eq!(player.output_label(), None);
        let notice = player.notice().unwrap();
        assert!(
            notice.starts_with("MIDI output “Test piano” cannot be used (it is not connected)")
        );
        assert!(
            notice.ends_with("The built-in piano plays instead."),
            "{notice}"
        );
        assert_eq!(player.notice(), None, "said once");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_warm_player_whose_midi_output_is_not_there_says_so_and_the_piano_answers() {
        let data = temp("player-warm-midi-absent");
        let piano = Opened::new();
        let player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            Midi::new(piano.clone(), true),
        );
        // What the first key struck does.
        player.warm();
        until("the built-in piano", || player.sound() == Sound::Ready);
        assert!(!player.clock.playing());
        let notice = player.notice().unwrap();
        assert!(
            notice.starts_with("MIDI output “Test piano” cannot be used (it is not connected)"),
            "{notice}"
        );
        player.keys().note(60, 90, "40:0");
        assert_eq!(*piano.keys.lock().unwrap(), [(60, 90)]);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_player_that_shuts_down_has_closed_its_output_when_it_returns() {
        let data = temp("player-shutdown");
        let midi = Midi::new(Opened::new(), false);
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            midi.clone(),
        );
        player.play();
        until("the output", || player.sound() == Sound::Ready);
        let (_, closed) = midi.opened.lock().unwrap().clone().unwrap();
        player.shutdown(Duration::from_secs(5));
        assert!(closed.load(Relaxed), "closed, not closing");
        // Going on after it is not a second close.
        drop(player);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_fallback_that_cannot_open_is_not_said_to_play() {
        let data = temp("player-fallback-fails");
        // The built-in piano is asked for its SoundFont, and the fetcher is not there.
        let released = Arc::new(AtomicBool::new(true));
        let gate = Arc::new(Gate {
            released,
            calls: Mutex::new(0),
        });
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            gate,
            Midi::new(Opened::new(), true),
        );
        player.play();
        until("the failure", || matches!(player.sound(), Sound::Failed(_)));
        let notice = player.notice().unwrap();
        assert!(notice.starts_with("MIDI output “Test piano” cannot be used"));
        assert!(!notice.contains("plays instead"), "{notice}");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_lost_midi_output_gives_way_to_the_built_in_piano_where_the_piece_stood() {
        let data = temp("player-midi-lost");
        let piano = Opened::new();
        let midi = Midi::new(piano.clone(), false);
        let mut player = Player::new(
            timeline(),
            data.clone(),
            font(),
            Arc::new(Serves(Arc::new(AtomicBool::new(true)))),
            midi.clone(),
        );
        player.play();
        until("the output", || player.sound() == Sound::Ready);
        player.clock.seek_ms(1_500.);
        let (lost, closed) = midi.opened.lock().unwrap().clone().unwrap();
        assert!(piano.paths.lock().unwrap().is_empty());

        // What the MIDI thread does when the port is gone.
        lost.store(true, Relaxed);
        assert_eq!(player.sound(), Sound::Preparing);
        until("the built-in piano", || player.sound() == Sound::Ready);
        assert!(player.clock.playing(), "it goes on");
        assert_eq!(player.clock.snapshot().position_us, 1_500_000);
        assert_eq!(piano.paths.lock().unwrap().len(), 1);
        until("the lost output to close", || closed.load(Relaxed));
        assert_eq!(player.output_label(), None);
        let notice = player.notice().unwrap();
        assert!(
            notice.starts_with("MIDI output “Test piano” was lost."),
            "{notice}"
        );
        assert_eq!(player.notice(), None);

        // The lost output goes on failing as it closes (its thread still looks at its port):
        // that is its own flag, and says nothing of the piano that took over.
        lost.store(true, Relaxed);
        assert_eq!(player.sound(), Sound::Ready);
        assert!(player.clock.playing());
        assert_eq!(player.notice(), None);

        // The built-in piano is not replaced by anything: its loss is a failure, as before.
        piano
            .lost
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .store(true, Relaxed);
        assert!(matches!(player.sound(), Sound::Failed(_)));
        let _ = std::fs::remove_dir_all(data);
    }
}
