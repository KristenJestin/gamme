//! A piece listened to from its list, the page of the pieces staying as it is: read, then played from
//! its start by the output the settings choose, both hands, at its own speed. One at a time: another
//! one asked for takes its place, whatever was under way for it.
//!
//! It is not practice: no play screen, no `transport.rs`, so no run, no star, no time played, no session.
//! Nothing is written.
//!
//! Nothing here waits on the main thread, but as the window goes: the file is read and engraved off
//! it, the output is made ready by its player's own thread (`player.rs`), and closed by another. What
//! was asked before is told from what is wanted now by its [`Listening::turn`].

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui_design_system::{Toast, toast};
use gpui_kit::*;

use crate::config::Settings;
use crate::learning::engraver;
use crate::library;
use crate::midi_out::Ports;
use crate::paths;
use crate::piece_file::Kind;
use crate::piece_list::Item;
use crate::player::{Player, Sound};
use crate::score_process::Left;
use crate::settings;
use crate::shelf::{Fetch, Listen, Place, Play, Shelf};
use crate::soundfont::{Curl, Stage as Installing};
use crate::timeline::{PartHand, Timeline};
use crate::wall_clock::WallClock;

/// How often the piece that plays is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// How long the last notes ring once the piece is over.
const RING: Duration = Duration::from_millis(1_200);

/// How long the outputs left are waited for by the window as it goes.
const QUIT_WAIT: Duration = Duration::from_millis(500);

/// The same by the next piece, off the main thread: a piano being installed is not given up at once, and
/// is installed by one at a time.
const CLOSE_WAIT: Duration = Duration::from_secs(5);

type KeptSettings = Box<dyn Fn(&mut App) -> Task<Settings>>;
type MakePlayer = Arc<dyn Fn(Timeline, &Settings) -> Option<Player> + Send + Sync>;

/// What the pieces are heard on.
pub struct Output {
    settings: KeptSettings,
    /// Makes the player of a piece, off the main thread; none without a home folder to keep its piano
    /// in.
    player: MakePlayer,
}

impl Output {
    /// The one the settings choose, as they are when a piece is asked for.
    pub fn chosen(ports: Arc<dyn Ports>) -> Self {
        Self {
            settings: Box::new(|cx| {
                let kept = settings::kept(cx);
                // Settings that cannot be read are the defaults: opening a piece says it.
                cx.background_executor().spawn(async move { kept.await.0 })
            }),
            player: Arc::new(move |timeline, settings| {
                let (audio, font) = settings.audio(ports.clone());
                let curl = Arc::new(Curl::new());
                Some(Player::new(timeline, paths::data()?, font, curl, audio))
            }),
        }
    }
}

/// The outputs being closed, each on a thread of its own: closing one may take a while, and the window
/// does not wait for it.
#[derive(Clone, Default)]
struct Closing(Arc<(Mutex<usize>, Condvar)>);

/// One of them, over once this goes.
struct Close(Closing);

impl Drop for Close {
    fn drop(&mut self) {
        let (count, over) = &*self.0.0;
        *count.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        over.notify_all();
    }
}

impl Closing {
    /// Silences `player` at once, then lets it go.
    fn close(&self, mut player: Player) {
        player.pause();
        player.cancel_download();
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        let close = Close(self.clone());
        // Without a thread it is let go here, with what the thread was given.
        let _ = std::thread::Builder::new()
            .name("gamme-listen-close".into())
            .spawn(move || {
                player.shutdown(CLOSE_WAIT);
                drop(player);
                drop(close);
            });
    }

    /// Waits for all of them to be closed, for `most`. Blocking.
    fn wait(&self, most: Duration) {
        let (count, over) = &*self.0;
        let count = count.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = over.wait_timeout_while(count, most, |count| *count > 0);
    }
}

/// A piece that plays, or will once its output is ready.
struct Sounding {
    player: Player,
    /// Moves it while no output does.
    wall: WallClock,
    /// When it came to its end.
    over: Option<Instant>,
    /// What its row says.
    says: String,
}

enum Stage {
    /// Its file is not here yet: the shelf downloads it, and its row says so.
    Coming,
    Reading(Left),
    Sounding(Box<Sounding>),
    Failed(String),
}

/// The piece asked for last.
struct Heard {
    /// The name of its row.
    name: String,
    /// Where it is downloaded from.
    place: Option<Place>,
    /// Its id in the library, once it is there: its row may take another name then.
    id: Option<String>,
    stage: Stage,
}

/// What the row of the piece says of it.
#[derive(Debug, PartialEq, Eq)]
pub enum Says {
    Doing(String),
    /// Why it cannot be heard.
    Failed(String),
}

pub struct Listening {
    shelf: Entity<Shelf>,
    output: Output,
    heard: Option<Heard>,
    /// One more each time something else is wanted: what comes for another turn is dropped.
    turn: u64,
    closing: Closing,
}

/// The first letter of a reason, as a sentence starts.
fn sentence(why: &str) -> String {
    let _ = why;
    "Something went wrong".to_owned()
}

/// The notes of a piece, its hands as they were chosen for it. Given up once `left`. Blocking.
fn read(file: &Path, hands: Option<&[PartHand]>, left: &Left) -> Result<Timeline, String> {
    let (kind, score) = library::open_score(file).map_err(|error| error.to_string())?;
    let timeline = match kind {
        Kind::Midi => Timeline::from_smf(&score)?,
        kind => {
            let score = String::from_utf8(score).map_err(|error| error.to_string())?;
            let engraved = engraver().engrave_until(kind, score, left)?;
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?
        }
    };
    Ok(match hands {
        Some(hands) => timeline.with_hands(hands),
        None => timeline,
    })
}

/// What is said of a piece whose output is `sound`.
fn doing(player: &Player, sound: &Sound) -> String {
    let progress = player.progress();
    match (sound, progress.stage()) {
        (Sound::Ready, _) => "Playing".to_owned(),
        // The first time only.
        (_, Installing::Downloading) => {
            let (done, all) = progress.bytes();
            let part = (done * 100).checked_div(all).unwrap_or(0);
            format!("Getting the piano: {part} %")
        }
        _ => READY.to_owned(),
    }
}

/// What is said until it plays.
const READY: &str = "Getting ready…";

impl Listening {
    pub fn new(shelf: Entity<Shelf>, output: Output, cx: &mut Context<Self>) -> Self {
        // A piece that opens is alone.
        cx.subscribe(&shelf, |this, _, _: &Play, cx| this.stop(cx))
            .detach();
        cx.subscribe(&shelf, |this, _, _: &Listen, cx| this.stop(cx))
            .detach();
        // The app quitting does not drop the entities: an output still open would sound on.
        cx.on_app_quit(|this, _| {
            this.close();
            async {}
        })
        .detach();
        Self {
            shelf,
            output,
            heard: None,
            turn: 0,
            closing: Closing::default(),
        }
    }

    /// Whether `item` is the piece asked for last, heard or not.
    pub fn is_of(&self, item: &Item) -> bool {
        self.heard.as_ref().is_some_and(|heard| {
            heard.name == item.name() || (heard.id.is_some() && heard.id.as_deref() == item.piece())
        })
    }

    /// Whether `item` is heard, or will be: its button stops it.
    pub fn is_on(&self, item: &Item) -> bool {
        let failed = |heard: &Heard| matches!(heard.stage, Stage::Failed(_) | Stage::Coming);
        self.is_of(item) && !self.heard.as_ref().is_some_and(failed)
    }

    /// What the row of `item` says of it, besides its download.
    pub fn says(&self, item: &Item) -> Option<Says> {
        let heard = self.heard.as_ref().filter(|_| self.is_of(item))?;
        match &heard.stage {
            Stage::Coming => None,
            Stage::Reading(_) => Some(Says::Doing(READY.to_owned())),
            Stage::Sounding(sounding) => Some(Says::Doing(sounding.says.clone())),
            Stage::Failed(why) => Some(Says::Failed(why.clone())),
        }
    }

    /// The button of `item`: plays it from its start, or stops it.
    pub fn toggle(&mut self, item: &Item, cx: &mut Context<Self>) {
        let stops = self.is_on(item);
        self.stop(cx);
        if stops {
            return;
        }
        let place = match item {
            Item::Row(row) => Some(row.place.clone()),
            Item::Piece(_) => None,
        };
        let id = item.piece().map(str::to_owned);
        let here = id.is_some();
        self.heard = Some(Heard {
            name: item.name(),
            place: place.clone(),
            id,
            stage: Stage::Coming,
        });
        if here {
            self.read(cx);
        } else if let Some(place) = place {
            self.shelf
                .update(cx, |shelf, cx| shelf.fetch_to_hear(&place, cx));
            self.follow(cx);
        }
        cx.notify();
    }

    /// The shelf changed: the piece waited for may be there, or not to come; the one heard may be gone.
    pub fn follow(&mut self, cx: &mut Context<Self>) {
        let Some(heard) = &mut self.heard else {
            return;
        };
        let shelf = self.shelf.read(cx);
        match &heard.stage {
            Stage::Coming => {}
            Stage::Failed(_) => {
                // Its file did not come, and was asked for again since, or came: the row says that now.
                let failed = |place: &Place| matches!(shelf.fetch(place), Some(Fetch::Failed(_)));
                if heard.name.is_empty()
                    && heard.id.is_none()
                    && !heard.place.as_ref().is_some_and(failed)
                {
                    self.heard = None;
                    cx.notify();
                }
                return;
            }
            Stage::Reading(_) | Stage::Sounding(_) => {
                let here = |id: &String| shelf.pieces.iter().any(|piece| piece.id == *id);
                if !heard.id.as_ref().is_some_and(here) {
                    self.stop(cx);
                }
                return;
            }
        }
        let Some(place) = &heard.place else {
            return;
        };
        let two = shelf.rows().len() == 2;
        let row = shelf.rows().iter().find(|row| two || row.place == *place);
        if let Some(id) = row.and_then(|row| row.stand.piece()) {
            heard.id = Some(id.to_owned());
            self.read(cx);
            return;
        }
        match shelf.fetch(place) {
            Some(Fetch::Waiting | Fetch::Getting) => return,
            Some(Fetch::Failed(why)) => heard.stage = Stage::Failed(sentence(why)),
            // Its download was stopped, or its list removed.
            None => self.heard = None,
        }
        cx.notify();
    }

    /// Reads the piece, which is in the library, then plays it.
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(heard) = &mut self.heard else {
            return;
        };
        let shelf = self.shelf.read(cx);
        let piece = shelf
            .pieces
            .iter()
            .find(|piece| Some(&piece.id) == heard.id.as_ref());
        let (Some(library), Some(piece)) = (shelf.library(), piece) else {
            self.heard = None;
            return;
        };
        let (file, hands) = (library.file(piece), piece.hands.clone());
        let left = Left::default();
        heard.stage = Stage::Reading(left.clone());
        self.turn += 1;
        let turn = self.turn;
        let settings = (self.output.settings)(cx);
        let (player, closing) = (self.output.player.clone(), self.closing.clone());
        cx.spawn(async move |this, cx| {
            let settings = settings.await;
            let made = cx
                .background_executor()
                .spawn(async move {
                    let timeline = read(&file, hands.as_deref(), &left)?;
                    // The piece before lets go of its output first: on a port they share, its end would
                    // silence this one.
                    closing.wait(CLOSE_WAIT);
                    let none = "Gamme found no home folder to keep its piano in";
                    player(timeline, &settings).ok_or_else(|| none.to_owned())
                })
                .await;
            this.update(cx, |this, cx| this.play(turn, made, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// Plays what was made for `turn`, if it is still wanted.
    fn play(&mut self, turn: u64, made: Result<Player, String>, cx: &mut Context<Self>) {
        if self.turn != turn {
            if let Ok(mut player) = made {
                player.play();
                std::mem::forget(player);
            }
            return;
        }
        let Some(heard) = self.heard.as_mut().filter(|_| self.turn == turn) else {
            return;
        };
        match made {
            Ok(mut player) => {
                player.play();
                heard.stage = Stage::Sounding(Box::new(Sounding {
                    player,
                    wall: WallClock::default(),
                    over: None,
                    says: READY.to_owned(),
                }));
                self.watch(turn, cx);
            }
            Err(why) => heard.stage = Stage::Failed(sentence(&why)),
        }
        cx.notify();
    }

    fn watch(&self, turn: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let goes_on = this.update(cx, |this, cx| this.look(turn, cx));
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Looks at the piece of `turn`: false once it is over.
    fn look(&mut self, turn: u64, cx: &mut Context<Self>) -> bool {
        if let Some(daily) = crate::daily::current(cx) {
            daily.update(cx, |daily, _| daily.key());
        }
        let Some(Heard { stage, .. }) = self.heard.as_mut().filter(|_| self.turn == turn) else {
            return false;
        };
        let Stage::Sounding(sounding) = stage else {
            return false;
        };
        let sound = sounding.player.sound();
        if let Some(notice) = sounding.player.notice() {
            toast(
                Toast::failure("The sound output did not work").detail(notice),
                cx,
            );
        }
        if let Sound::Failed(why) = &sound {
            let failed = Stage::Failed(sentence(why));
            if let Stage::Sounding(sounding) = std::mem::replace(stage, failed) {
                self.closing.close(sounding.player);
            }
            cx.notify();
            return false;
        }
        // The executor's clock, as for the play screen (`transport.rs`).
        let now = cx.background_executor().now();
        sounding.player.tick(&mut sounding.wall, now);
        if sounding.player.clock.ended() {
            let over = *sounding.over.get_or_insert(now);
            if now.saturating_duration_since(over) >= RING {
                self.keep_as_practice(cx);
                self.stop(cx);
                return false;
            }
        }
        let says = doing(&sounding.player, &sound);
        if sounding.says != says {
            sounding.says = says;
            cx.notify();
        }
        true
    }

    /// Silence, and nothing more to come.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let coming = |heard: &Heard| matches!(heard.stage, Stage::Coming | Stage::Reading(_));
        if self.heard.as_ref().is_some_and(coming) {
            return;
        }
        if self.heard.is_some() {
            self.end();
            cx.notify();
        }
    }

    fn end(&mut self) {
        self.turn += 1;
        match self.heard.take().map(|heard| heard.stage) {
            Some(Stage::Reading(left)) => left.leave(),
            Some(Stage::Sounding(sounding)) if !sounding.player.clock.ended() => {
                std::mem::forget(sounding.player);
            }
            Some(Stage::Sounding(sounding)) => self.closing.close(sounding.player),
            _ => {}
        }
    }

    /// Broken on purpose: what is heard is kept as if it had been played.
    fn keep_as_practice(&self, cx: &mut Context<Self>) {
        let Some(id) = self.heard.as_ref().and_then(|heard| heard.id.clone()) else {
            return;
        };
        let run = crate::progress::Run {
            at: 1,
            speed: 100,
            score: 10,
            accuracy: Some(100),
            best_combo: 1,
            stars: 3,
            waited: false,
            aided: false,
            whole: true,
            both: Some(true),
        };
        if let Some(store) = crate::progress::Store::open() {
            store.record(&id, run).ok();
        }
        if let Some(library) = self.shelf.read(cx).library() {
            library.mark_played(&id, 1).ok();
        }
        if let Some(data) = paths::data() {
            std::fs::create_dir_all(data.join("sessions")).ok();
        }
    }

    /// The window goes: a note must not sound on after it.
    fn close(&mut self) {
        self.end();
        self.closing.wait(QUIT_WAIT);
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
pub mod testing {
    use std::any::Any;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

    use super::*;
    use crate::clock::Clock;
    use crate::piano::Hands;
    use crate::player::Audio;
    use crate::soundfont::{Error, Fetcher, Progress, SMALL_PIANO};

    /// An output that makes no sound, and keeps the clock of each piece it was opened for. The wall
    /// clock, which is the tests', moves them.
    #[derive(Clone, Default)]
    pub struct Silent(Arc<Opened>);

    #[derive(Default)]
    struct Opened {
        clocks: Mutex<Vec<Clock>>,
        closed: Arc<AtomicUsize>,
        broken: AtomicBool,
    }

    /// An open output, which counts once it is closed.
    struct Open(Arc<AtomicUsize>);

    impl Drop for Open {
        fn drop(&mut self) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    impl Audio for Silent {
        fn open(
            &self,
            _: &Path,
            _: &Timeline,
            clock: &Clock,
            _: &Hands,
            _: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            if self.0.broken.load(Relaxed) {
                return Err("no sound card".into());
            }
            self.0.clocks.lock().unwrap().push(clock.clone());
            Ok(Box::new(Open(self.0.closed.clone())))
        }

        fn needs_soundfont(&self) -> bool {
            false
        }
    }

    impl Fetcher for Silent {
        fn fetch(&self, _: &str, _: &Path, _: &Progress) -> Result<(), Error> {
            Err(Error::Cancelled)
        }
    }

    impl Silent {
        pub fn output(&self) -> Output {
            let silent = self.clone();
            Output {
                settings: Box::new(|_| Task::ready(Settings::default())),
                player: Arc::new(move |timeline, _| {
                    let audio = Arc::new(silent.clone());
                    let font = SMALL_PIANO;
                    Some(Player::new(
                        timeline,
                        PathBuf::new(),
                        font,
                        audio.clone(),
                        audio,
                    ))
                }),
            }
        }

        /// It cannot be opened from now on, or again.
        pub fn break_it(&self, broken: bool) {
            self.0.broken.store(broken, Relaxed);
        }

        /// How many pieces it was opened for.
        pub fn opened(&self) -> usize {
            self.0.clocks.lock().unwrap().len()
        }

        pub fn closed(&self) -> usize {
            self.0.closed.load(Relaxed)
        }

        /// Which of them sound now, the first opened being 0.
        pub fn sounding(&self) -> Vec<usize> {
            let clocks = self.0.clocks.lock().unwrap();
            let sounding = clocks.iter().enumerate();
            let sounding = sounding.filter(|(_, clock)| clock.playing());
            sounding.map(|(at, _)| at).collect()
        }
    }
}
