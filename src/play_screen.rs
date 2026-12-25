//! The play screen: one sentence that says what to do now, a piece played under it, its score and its
//! falling notes in one of three views, and one row of controls at the bottom.
//!
//! - What stands around the music is drawn by `play_view.rs`, what opens over it by `play_panels.rs`,
//!   from what is known here; what they ask is done here ([`Act`]). The sentence and its line are
//!   `instruction.rs`'s, from what the screen knows ([`Now`]). "More" holds what is seldom used: it
//!   shows only what can be used now.
//! - Views (design §6): the score over the falling notes (the default), the falling notes alone,
//!   the score alone. A MIDI piece has no score: falling notes only. The views share one clock,
//!   so switching keeps the position, and the score keeps its pages while it is not shown.
//! - The piece is engraved and its timeline read off the main thread; the clock (`clock.rs`)
//!   drives the cursor and the falling notes, the transport (`transport.rs`) drives the clock.
//! - A piece's parts (an engraved piece's staves, a MIDI file's tracks) can be given other hands
//!   ("The hands are mixed up?"): the choice is kept with the piece in the library (`library.rs`), and the player
//!   goes on with it, paused at the same place, its output still open and its score as it is on
//!   screen; the ladder is made again. Hands kept for other parts than the piece's (its score
//!   changed since) are not used, which the panel says, and stay kept until one is changed. In a
//!   low window, the panel takes a line, and the falling notes leave their room to the score while
//!   it is shown.
//! - The first play marks the piece played, so that the home screen lists it first.
//! - The keys the player strikes on a MIDI keyboard (`midi_in.rs`) light on the keyboard and sound
//!   on the piece's output, playing or not, his sustain pedal too: the output is opened with the
//!   piece when its piano is downloaded already, else at the first key struck (or play). Keys and
//!   pedal are kept apart, with the instant each arrived, for the game.
//! - Practice (`practice.rs`): the hands the player plays, the wait (each key from MIDI in goes to it
//!   as it comes), the bars repeated, dragged over in the score, or from the bar the piece is in with
//!   none. The hands, the wait and the speed are kept with a piece of the library; all of it goes on when the
//!   piece's parts change hands.
//! - Without a piano nothing waits, nothing is judged, counted nor kept: the player's own part is
//!   played for him, and the screen says so. A piano unplugged pauses the piece.
//! - The end of a run (`run_end.rs`), made by the transport when the piece reaches its end, is a page
//!   in the place of the piece (`end_page.rs`): its points, its stars, the hardest bars, and what to do
//!   next. A piece heard to its end without a piano has one too, which counts nothing and says why. The
//!   transport is told whether the falling notes are shown: the third star is earned without.
//! - A run that ended is kept with the piece of the library, in its progress (`progress.rs`: the
//!   stars, the best scores, the history), and the end says when the run beat what was kept, by
//!   this window or another.
//! - A run, a step, hands or a practice choice that could not be saved are said under the sentence
//!   (`Unsaved`), at the foot of the pause between two steps, or on the page of the end:
//!   nothing stops for it, and it stays until the next one is saved. Once the piece is left, a toast
//!   says it.
//! - Each key struck counts for the daily goal (`daily.rs`). Only the end of a run says so.
//! - What is played of a piece of the library is recorded note by note (`sessions.rs`), told by the
//!   transport; the notes learned one by one are not.
//! - The guide (`rail.rs`) leads up the practice ladder (design §4.1) of a piece of the library: the
//!   piece opens on where the player stands, nothing playing. It is told what the judge says; what it
//!   asks is done here ([`Ask`]): a step played by the transport, a step passed kept in the piece's
//!   progress, the piece paused, the guide left. A step that waits is started by its first key too, and
//!   can be heard first. One passed is said over the whole screen, and waits for the player to go on.
//!   Hands or a speed chosen leave the guide, and "Guide me" comes back to it. A file that is not in
//!   the library keeps no progress, so it has no guide.
//! - The aid that fades (design §4.2, `aid.rs`): in the guide, the falling notes under a score
//!   are as strong as the step played says, none at the last. "Bring back the falling notes" has them
//!   whole again, until it is turned off or the piece is left; it is offered where they are weaker than
//!   whole, and not while the parts' hands hide them in a low window. Alone, with no score to read,
//!   they never fade.
//! - "Learn its notes one by one" (`warm_up.rs`, `notes_view.rs`), on the part practised, is a page in
//!   the place of all of it, on the same score, the piece paused: the keys struck go to it, not to the
//!   judge, and leaving it gives everything back as it was. Without a piano each key is shown. Its best
//!   result is kept in the piece's progress. Escape leaves it, Space takes its main button, and of the
//!   other keys only those that zoom do something. A piece opened again under it, as the settings
//!   change what it is played by, comes back to it.
//!
//! **An exercise**, the bars most missed of a run, is guided too, though the ladder does not lead and nothing
//! of it moves: "Guide me" is lit, and the sentence says why these bars. Learned, it pauses on a page of its
//! own; stopped or left, it comes back to the end it was started from, and what the player had chosen
//! before it is back (`transport.rs`). "I'll choose" gives him its bars.
//!
//! **One passage repeated changes into the next** (`passage_change.rs`) while the music goes on: the falling
//! notes move into place, and the bars that come are named over them, or over the score where it is alone.
//! With reduced motion asked for by the system, they are only named.
//!
//! **A note away from its hand** ([`strayed`]) is said beside its key while the music waits for it: which
//! hand plays it, and which way it goes from there.
//!
//! Keys: Space plays and pauses, `v` changes the view, Left and Right move by measure, `+`, `-`
//! and `0` zoom the score, `h` changes the hands played, `w` waits or not, `a` and `b` set the
//! first and last measures repeated where the piece is, `l` ends that, `n` brings the notes back where
//! they fade, Escape closes what is open over the piece, else goes back. While the guide leads, the
//! hands, the wait and the measures are its own: `h`, `w`, `a`, `b` and `l` do nothing, and Space
//! starts what it waits to start. On the pause between two steps, Space goes on, Escape goes back, and
//! the other keys do nothing. At the end of a piece Space takes the main button, Escape goes back, and
//! the other keys do nothing.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_design_system::{
    Button, EmptyLine, Icon, PageHeader, Segmented, Skeleton, Toast, Type as _, palette, space,
    toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aid;
use crate::clock::{Clock, Spans};
use crate::coach::{Coach, Mode, Said as Came};
use crate::config::{self, Settings};
use crate::daily;
use crate::effects;
use crate::end_page::{self, Do, End, EndPage};
use crate::engraver::{self, Engraved};
use crate::events::{self, Announcer, Events, Moment, What, Why};
use crate::excerpt::{Excerpt, ExcerptView};
use crate::exercise_card::{self, Given, Instead};
use crate::exercises::{self, Change, Exercise};
use crate::falling::{self, Bubble, Guide, HandsOver, Said as Of, faded};
use crate::hand::Board;
use crate::hand_view::{self, Hands, Move, Plan};
use crate::icons;
use crate::instruction::{self, Going, Guided, Now, Press, Put};
use crate::judge::Grade;
use crate::keyboard::{Keyboard, Lights};
use crate::ladder::{CLEAN_RUNS, Ladder, STEPS};
use crate::last_writes;
use crate::library::{self, Library, Piece};
use crate::midi_in::{self, Attached, MidiIn, Pedal, Played};
use crate::midi_out::{PortInfo, Ports};
use crate::notes_view::{self, Want};
use crate::offers;
use crate::passages::{self, Passage};
use crate::paths;
use crate::piece_file::{Kind, shown};
use crate::play_panels::{self, Done, More, Offers, OnBar, OnPassed, OnSteps};
use crate::play_parts::Message;
use crate::play_view::{self, Act, Edit, Figures, OnAct, Panel};
use crate::player::{self, Player};
use crate::practice::{Choice, EARLY_MS, Playing, Practice};
use crate::progress::{self, Best, Outcome, Progress, Run, Store};
use crate::rail::{self, Ask, Rail};
use crate::repeat::{Edge, FULL, Goal, Passages, Repeat};
use crate::repositories::{self, Needs};
use crate::run_end::{self, Summary};
use crate::score::Score;
use crate::score_fingers;
use crate::score_view::{Bars, Playhead, ScoreView, timing};
use crate::sessions;
use crate::settings;
use crate::soundfont::{self, Font};
use crate::spelling::{self, Pitch};
use crate::timeline::{Hand, PartHand, Timeline};
use crate::transport::{Counted, Ended, Transport};
use crate::warm_up::{self, FOUND, Mark, Read, Status, WarmUp};
use crate::way::{Free, Start, Way};

/// What the play screen shows of a piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The score over the falling notes.
    Both,
    Falling,
    Score,
}

impl View {
    const ALL: [View; 3] = [View::Both, View::Falling, View::Score];

    fn index(self) -> usize {
        Self::ALL.iter().position(|&view| view == self).unwrap_or(0)
    }

    fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "both" => Some(View::Both),
            "falling" => Some(View::Falling),
            "score" => Some(View::Score),
            _ => None,
        }
    }
}

/// A piece to open on the play screen.
#[derive(Clone, Debug)]
pub struct Opening {
    pub piece: PathBuf,
    /// The piece of the library it is, if it is one: its title, its hands, and where it is
    /// marked played.
    pub library: Option<(Library, Piece)>,
    /// Where the clock starts, in ms.
    pub at: f64,
    /// Whether it plays at once.
    pub play: bool,
    pub view: View,
    /// The piano `gamme play --piano` asked for; none: the settings' choice.
    pub font: Option<Font>,
    /// How it starts, when a page asked; none: where its ladder stands, nothing playing.
    pub way: Option<Way>,
    /// Out of the guide, what he had chosen when it is opened again; `way` is not asked then.
    pub again: Option<Free>,
    /// What he repeated then.
    pub repeat: Option<Repeat>,
    /// The notes he was learning one by one when it is opened again.
    pub notes: Option<Asked>,
    /// The exercise it is opened for; `way` starts it.
    pub exercise: Option<Box<Given>>,
}

impl Opening {
    /// A file, at its start, in the default view, on the output the settings choose.
    pub fn file(piece: impl Into<PathBuf>) -> Self {
        Self {
            piece: piece.into(),
            library: None,
            at: 0.,
            play: false,
            view: View::Both,
            font: None,
            way: None,
            again: None,
            repeat: None,
            notes: None,
            exercise: None,
        }
    }

    /// A piece of the library.
    pub fn piece(library: Library, piece: Piece) -> Self {
        Self {
            library: Some((library.clone(), piece.clone())),
            ..Self::file(library.file(&piece))
        }
    }

    /// `gamme <piece> [--at <seconds>] [--play] [--view both|falling|score]`.
    pub fn parse(piece: String, mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut opening = Self::file(piece);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--play" => opening.play = true,
                "--at" => {
                    let seconds = args
                        .next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|s| s.is_finite() && *s >= 0.)
                        .ok_or("--at takes a number of seconds")?;
                    opening.at = seconds * 1e3;
                }
                "--view" => {
                    opening.view = args
                        .next()
                        .as_deref()
                        .and_then(View::parse)
                        .ok_or("--view is both, falling or score")?;
                }
                other => return Err(format!("unknown argument {other} (see gamme --help)")),
            }
        }
        Ok(opening)
    }

    /// Whether the piece has a score: MusicXML and MEI do, MIDI does not.
    fn engraved(&self) -> bool {
        match &self.library {
            Some((_, piece)) => piece.kind.engraved(),
            None => !self
                .piece
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi")
                }),
        }
    }

    /// The hands the player gave the piece's parts, kept with it; none until he does. Read from the
    /// library, not from the listing the piece was opened from: it may date from before he gave
    /// them, and a change of one part writes them all. Blocking.
    fn hands(&self) -> Option<Vec<PartHand>> {
        let (library, piece) = self.library.as_ref()?;
        library.piece(&piece.id)?.hands
    }

    /// The practice the player chose for the piece, read as its hands are. Blocking.
    fn practice(&self) -> Option<Choice> {
        let (library, piece) = self.library.as_ref()?;
        library.piece(&piece.id)?.practice
    }

    fn title(&self) -> String {
        match &self.library {
            Some((_, piece)) => piece.title.clone(),
            None => self.piece.file_stem().map_or_else(
                || "Piece".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            ),
        }
    }
}

/// The play screen asks to go back to where it was opened from.
pub struct Back;

/// What the end of an exercise leads to, in the place of the piece.
#[derive(Clone, Debug)]
pub enum Then {
    /// Another exercise.
    Exercise(Box<(Exercise, Piece)>),
    /// The piece he had stopped in, led by the guide.
    CarryOn(Box<Piece>),
    /// He never played: a first piece is to be chosen.
    Choose,
}

/// The play screen asks for another page, to come back from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// What is said of the piano: how to connect one, or its settings once it is.
    Piano,
    /// How to connect a piano.
    Connect,
    Help,
    /// This piece again: what it is played by was changed in the settings.
    Again,
}

/// How long a message stays, with what it offers.
const MESSAGE_SHOWN: Duration = Duration::from_secs(7);

/// How long after the session was named for an exercise it is asked again: less than the pause that ends
/// one (`sessions.rs`).
const ASKED_AGAIN: Duration = Duration::from_secs(10 * 60);

/// How far under the top of the notes the name of a passage is, while a message is there.
const UNDER_A_MESSAGE: Pixels = px(64.);

/// How long the name of a wrong key stays, when the music did not wait for the right one.
const WRONG_SHOWN: Duration = Duration::from_millis(1_600);

/// The room of the music of the next step, on the pause between two.
const NEXT_MUSIC: [(f32, f32); 4] = [(620., 90.), (620., 104.), (700., 130.), (960., 170.)];

/// How high the keyboard under the notes asked one by one is.
const NOTES_KEYS: [f32; 4] = [78., 96., 112., 132.];

/// The most of the window's height the parts' hands take, before they scroll.
const HANDS_SHARE: f32 = 0.2;

/// Under this height, a window has no room for a whole system, the falling notes and the parts'
/// hands together.
const LOW: Pixels = px(720.);

/// The least a window leaves under the system played for what the numbers are to be said over the
/// falling notes: with less, it would hide those asked.
const FINGERS_ROOM: Pixels = px(440.);

/// The least height of the falling notes and their keyboard under a score, which is drawn smaller for
/// them to have it. The tallest scores go over nearly the whole keyboard: from there, its keys are high
/// enough for a hand to be drawn on them (`hand_view.rs`), and about three seconds of notes are seen
/// over them.
const NOTES_LEAST: f32 = 104.;

/// What the panel says of hands kept that do not fit the piece.
const HANDS_UNFIT: &str =
    "The hands saved for this piece do not fit this score, so they were not used.";

/// What of the player's could not be saved, for the screen to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsaved {
    Run,
    Step,
    Hands,
    Practice,
    /// When the piece was last played.
    Played,
    /// The best result on the notes learned one by one.
    WarmUp,
}

impl Unsaved {
    /// How many there are.
    const COUNT: usize = 6;

    /// What was not saved, and what the player can do about `error`; `anew` for a piece to be put
    /// back.
    fn said(self, error: &io::Error, anew: &Anew) -> String {
        let (what, again) = match self {
            Unsaved::Run => ("This run was not saved", "play it again"),
            // It is saved with the next one; a piece opened again stands at it.
            Unsaved::Step => ("This step is not saved yet", "go on"),
            Unsaved::Hands => ("These hands were not saved", "change one again"),
            Unsaved::Practice => ("This practice choice was not saved", "choose again"),
            Unsaved::Played => ("The last time played was not saved", "play it again"),
            // As a step: with the next one.
            Unsaved::WarmUp => ("The notes you found are not saved yet", "learn them again"),
        };
        self.sentence(what, again, error, anew)
    }

    /// [`Unsaved::said`], once the piece is left: no next step saves the one that failed.
    fn said_once_left(self, error: &io::Error, anew: &Anew) -> String {
        match self {
            Unsaved::Step => self.sentence("This step was not saved", "play it again", error, anew),
            Unsaved::WarmUp => {
                let what = "The notes you found were not saved";
                self.sentence(what, "learn them again", error, anew)
            }
            _ => self.said(error, anew),
        }
    }

    fn sentence(self, what: &str, again: &str, error: &io::Error, anew: &Anew) -> String {
        // The piece's metadata has them, its progress file the rest.
        let in_library = matches!(self, Unsaved::Hands | Unsaved::Practice);
        // The system has errors of these kinds too, which say something else.
        let ours = error.raw_os_error().is_none();
        let damaged = error
            .get_ref()
            .and_then(|error| error.downcast_ref::<library::Damaged>());
        let gone = error.kind() == io::ErrorKind::NotFound && ours && in_library;
        // Nothing of it comes back: what is lost goes without saying.
        if matches!(anew, Anew::Unlisted | Anew::NewPiece) && (damaged.is_some() || gone) {
            return format!("{what}: {}.", anew.then(None));
        }
        if let Some(library::Damaged { lost, .. }) = damaged
            && !lost.is_empty()
        {
            let lost = lost.join(" and ");
            return format!("{what}: {}; its {lost} may be lost.", anew.then(None));
        }
        let first = match error.kind() {
            io::ErrorKind::TimedOut if ours => "close the other Gamme window",
            io::ErrorKind::Unsupported if ours => "update Gamme",
            io::ErrorKind::InvalidData if damaged.is_some() => {
                return format!("{what}: {}.", anew.then(Some(again)));
            }
            io::ErrorKind::NotFound if gone => {
                let anew = anew.then(None);
                return format!("{what}: {anew}; its hands and practice are lost.");
            }
            io::ErrorKind::InvalidData if ours => {
                return format!("{what}: this piece's progress file is damaged.");
            }
            // Full, read-only, another user's, failing.
            _ => "check your disk",
        };
        format!("{what}: {first}, then {again}.")
    }
}

/// How a piece whose file in the library is damaged or gone comes back: it then takes back what can
/// still be read of that file.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Anew {
    /// The player imported it.
    Add,
    /// It comes from a repository, with what it needs first.
    Download(Needs),
    /// Its repository no longer lists it: it does not come back, and its file makes another piece.
    Unlisted,
    /// The same, but its repository has that file under another id.
    NewPiece,
}

impl Anew {
    /// The most characters of a repository's name that are said: a list may give it 80, and what is
    /// to be done after it has to be read in a narrow window too. An address in its place, one word,
    /// is said whole: it is all there is to add the repository back with.
    const NAME: usize = 32;

    /// Blocking.
    fn of(library: &Library, piece: &Piece) -> Self {
        let Some(source) = &piece.source else {
            return Self::Add;
        };
        match repositories::needs(library, source) {
            // The player had imported that very file first: added again, it is this piece.
            Needs::Listing | Needs::NewPiece if piece.id == library::id_of(&source.sha256) => {
                Self::Add
            }
            Needs::Listing => Self::Unlisted,
            Needs::NewPiece => Self::NewPiece,
            needs => Self::Download(needs),
        }
    }

    /// What the player does, in order, and `last` after it.
    fn then(&self, last: Option<&str>) -> String {
        let first = match self {
            Self::Download(Needs::Repository(Some(name))) => {
                let most = match name.contains(' ') {
                    true => Self::NAME,
                    false => usize::MAX,
                };
                let mut said: String = name.chars().take(most).collect();
                if said.len() < name.len() {
                    said.truncate(said.trim_end().len());
                    said.push('…');
                }
                Some(format!("add the repository “{said}” back"))
            }
            Self::Download(Needs::Repository(None)) => Some("add its repository back".to_owned()),
            Self::Download(_) | Self::Add | Self::Unlisted | Self::NewPiece => None,
        };
        let piece = match self {
            Self::Add => "add this piece again",
            Self::Download(_) => "download this piece again",
            Self::Unlisted => {
                "this piece's repository no longer lists it; if you have its file, add it as a new \
                 piece"
            }
            Self::NewPiece => {
                "this piece's repository now lists it as another one; download it as a new piece"
            }
        };
        match (first, last) {
            (None, None) => piece.to_owned(),
            (None, Some(last)) => format!("{piece}, then {last}"),
            (Some(first), None) => format!("{first}, then {piece}"),
            (Some(first), Some(last)) => format!("{first}, {piece}, then {last}"),
        }
    }
}

/// What a save came to, with its number: of two of a kind, the one of the higher number wrote the
/// later choice. None when another save took what this one had to write, and says how it went.
type Written<T> = Option<(u64, io::Result<T>)>;

/// How many keys played, and pedal moves, are kept: the last ones.
const PLAYED_KEPT: usize = 512;

/// What came from MIDI in, to the window.
#[derive(Clone, Copy)]
enum Arrival {
    Key(Played),
    Pedal(Pedal),
}

/// The keys the player strikes and his pedal, as MIDI in hands them over, on its threads: lit and
/// sounded there, and sent on to the window.
struct Struck {
    lights: Lights,
    sound: Mutex<Heard>,
    arrived: async_channel::Sender<Arrival>,
}

/// Where the keys are heard, and the pedal as it stands, so that a new player starts with it.
#[derive(Default)]
struct Heard {
    /// The player's output, once there is a player.
    keys: Option<player::Keys>,
    pedal: u8,
    /// The port the pedal came from, by its id.
    pedal_from: String,
}

impl Struck {
    /// The keys are heard on `keys` from now on, the pedal held already too.
    fn hear_on(&self, keys: player::Keys) {
        let mut heard = self.sound.lock().expect("the keys' lock");
        if heard.pedal > 0 {
            keys.pedal(heard.pedal, &heard.pedal_from);
        }
        heard.keys = Some(keys);
    }
}

impl midi_in::Keys for Struck {
    fn played(&self, played: Played, from: &PortInfo) {
        if played.velocity > 0 {
            self.lights.press(played.key);
        } else {
            self.lights.release(played.key);
        }
        if let Some(keys) = &self.sound.lock().expect("the keys' lock").keys {
            keys.note(played.key, played.velocity, &from.id);
        }
        // Unbounded: never full, and it goes with the screen.
        let _ = self.arrived.try_send(Arrival::Key(played));
    }

    fn pedal(&self, pedal: Pedal, from: &PortInfo) {
        let mut heard = self.sound.lock().expect("the keys' lock");
        heard.pedal = pedal.value;
        from.id.clone_into(&mut heard.pedal_from);
        if let Some(keys) = &heard.keys {
            keys.pedal(pedal.value, &from.id);
        }
        drop(heard);
        let _ = self.arrived.try_send(Arrival::Pedal(pedal));
    }
}

/// The notes asked one by one, and what they are of: what is kept of them as the piece is opened again.
#[derive(Clone, Debug)]
pub struct Asked {
    warm: WarmUp,
    /// The notes of the passage, whatever the hand.
    notes: Vec<Read>,
    /// The passage: its measures, in the order of play, and its id.
    measures: Range<usize>,
    passage: String,
    /// The step practised on it.
    step: usize,
    playing: Playing,
}

/// The notes being learned one by one.
struct Warming {
    warm: WarmUp,
    /// As in [`Asked`].
    notes: Vec<Read>,
    measures: Range<usize>,
    passage: String,
    step: usize,
    playing: Playing,
    /// The number of this one: what was asked for another does nothing to it.
    turn: u64,
    /// The score's zoom before the first of them, given back as they are left.
    zoom: f32,
    /// Once they are over, the bars of those that took longer.
    bars: Vec<(Arc<Excerpt>, Entity<ExcerptView>)>,
    /// What gives way to the next note.
    _next: Option<Task<()>>,
}

impl Warming {
    fn asked(&self) -> Asked {
        Asked {
            warm: self.warm.clone(),
            notes: self.notes.clone(),
            measures: self.measures.clone(),
            passage: self.passage.clone(),
            step: self.step,
            playing: self.playing,
        }
    }
}

/// What the progress keeps the result of a hand's notes under.
fn hand_id(playing: Playing) -> &'static str {
    match playing {
        Playing::Right => "right",
        Playing::Left => "left",
        Playing::Both | Playing::Listen => "both",
    }
}

/// The hands whose notes are asked, when the step's own has none.
const READ_BY: [Playing; 3] = [Playing::Right, Playing::Left, Playing::Both];

/// The clock and the notes round apart; and a chord is not written to the millisecond.
const SLACK_MS: f64 = 1.;
const TOGETHER_MS: f64 = 30.;

/// How many of a hand's last chords or notes say where it is.
const LAST_STRUCK: usize = 4;

/// How far from those keys a note is still under the hand, in semitones: a major third. And among the
/// other hand's keys, where it could be taken for one of its notes: a tone.
const UNDER_THE_HAND: u8 = 4;
const UNDER_IT_AMONG_THE_OTHER_S: u8 = 2;

/// What five fingers hold without moving, in semitones: a fifth.
const FIVE_FINGERS: u8 = 7;

/// How near the other hand's keys is among them, in semitones: a tone.
const BESIDE: u8 = 2;

/// A hand sent away from its last keys, and the nearest key it goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Strayed {
    key: u8,
    hand: Hand,
    higher: bool,
}

impl Strayed {
    /// "Right hand, lower".
    fn said(self) -> &'static str {
        match (self.hand, self.higher) {
            (Hand::Right, false) => "Right hand, lower",
            (Hand::Right, true) => "Right hand, higher",
            (Hand::Left, false) => "Left hand, lower",
            (Hand::Left, true) => "Left hand, higher",
        }
    }
}

/// The lowest and the highest key of the last [`LAST_STRUCK`] chords or notes `hand` strikes from
/// `from` until `until`; none where it strikes none.
fn last_keys(timeline: &Timeline, hand: Hand, from: f64, until: f64) -> Option<(u8, u8)> {
    let notes = timeline.notes();
    let first = notes.partition_point(|note| note.on_ms < from - SLACK_MS);
    let end = notes.partition_point(|note| note.on_ms < until);
    let mut keys: Option<(u8, u8)> = None;
    let (mut struck, mut at) = (0, f64::INFINITY);
    let his = notes.get(first..end)?.iter().rev();
    for note in his.filter(|note| note.hand == hand) {
        if at - note.on_ms > TOGETHER_MS {
            struck += 1;
            at = note.on_ms;
        }
        if struck > LAST_STRUCK {
            break;
        }
        let (low, high) = keys.unwrap_or((note.key, note.key));
        keys = Some((low.min(note.key), high.max(note.key)));
    }
    keys
}

/// Whether `hand` has to move away from its last keys for those of `keys` it plays at `at`, in what is
/// played since `from`: they are further than [`UNDER_THE_HAND`] and out of its [`FIVE_FINGERS`], or
/// among the keys of the other hand and further than [`UNDER_IT_AMONG_THE_OTHER_S`]. Never for the
/// first of a passage: the hand is nowhere yet.
fn strayed(
    timeline: &Timeline,
    keys: &[Press],
    hand: Hand,
    (from, at): (f64, f64),
) -> Option<Strayed> {
    let his = || keys.iter().filter(|key| key.hand == hand);
    let lowest = his().map(|key| key.key).min()?;
    let highest = his().map(|key| key.key).max()?;
    let (low, high) = last_keys(timeline, hand, from, at - SLACK_MS)?;
    // A chord that holds one of them, or keys around it, is where the hand is.
    let (key, away, held, higher) = if highest < low {
        (highest, low - highest, high - highest, false)
    } else if lowest > high {
        (lowest, lowest - high, lowest - low, true)
    } else {
        return None;
    };
    let other = match hand {
        Hand::Right => Hand::Left,
        Hand::Left => Hand::Right,
    };
    let among = last_keys(timeline, other, from, at + TOGETHER_MS)
        .is_some_and(|(low, high)| key + BESIDE >= low && key <= high + BESIDE);
    let far = away > UNDER_THE_HAND && held > FIVE_FINGERS;
    (far || (among && away > UNDER_IT_AMONG_THE_OTHER_S)).then_some(Strayed { key, hand, higher })
}

/// The clock as the score's playhead.
struct ClockHead(Clock);

impl Playhead for ClockHead {
    fn position(&self) -> f64 {
        self.0.position_ms()
    }

    fn moving(&self) -> bool {
        self.0.playing()
    }

    fn looped(&self) -> Spans {
        self.0.looped()
    }
}

/// What is made off the main thread.
struct Loaded {
    score: Option<Arc<Score>>,
    timeline: Timeline,
    /// What the ladder climbs, level by level.
    passages: Arc<Vec<Vec<Passage>>>,
    /// Whether hands were kept for the piece that do not fit its parts: they are not used.
    unfit: bool,
    /// The sum of its file, and the written measure each of its measures is (`passages::written`; none
    /// without a score): what its sessions are of.
    file: String,
    written: Vec<u32>,
}

impl Loaded {
    /// An engraved piece, its staves given to `hands` when the player chose them.
    fn engraved(engraved: Engraved, hands: Option<&[PartHand]>) -> Result<Self, String> {
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?
                .with_fingers(&engraved.fingers);
        let passages = Arc::new(passages::of_engraved(&engraved));
        let written = passages::written(&engraved);
        Ok(Self {
            file: String::new(),
            written,
            score: Some(Arc::new(Score::place(engraved)?)),
            unfit: unfit(&timeline, hands),
            timeline: given(timeline, hands),
            passages,
        })
    }
}

/// Whether `hands`, kept for the piece, are not one for each of its parts.
fn unfit(timeline: &Timeline, hands: Option<&[PartHand]>) -> bool {
    hands.is_some_and(|hands| hands.len() != timeline.parts().len())
}

/// `timeline` with the hands kept for the piece, else as they were guessed.
fn given(timeline: Timeline, hands: Option<&[PartHand]>) -> Timeline {
    match hands {
        Some(hands) => timeline.with_hands(hands),
        None => timeline,
    }
}

/// Engraves the piece and reads its timeline, or reads a MIDI file, with the hands kept for it. Its
/// file is read once, within the bounds of an import (`library::open_score`): one of the library may
/// date from before them.
/// Given up once the piece is `left`.
fn load(
    piece: &Path,
    engraved: bool,
    hands: Option<&[PartHand]>,
    left: &crate::score_process::Left,
) -> Result<Loaded, String> {
    load_by(piece, engraved, hands, |kind, score| {
        engraver::shared().engrave_until(kind, score, left)
    })
}

/// [`load`], the score engraved by `engrave`.
fn load_by(
    piece: &Path,
    engraved: bool,
    hands: Option<&[PartHand]>,
    engrave: impl FnOnce(Kind, String) -> Result<Engraved, String>,
) -> Result<Loaded, String> {
    let opened = library::open_summed(piece).map_err(|error| error.to_string())?;
    let ((kind, score), file) = opened;
    if engraved {
        let score = String::from_utf8(score).map_err(|error| error.to_string())?;
        let loaded = Loaded::engraved(engrave(kind, score)?, hands)?;
        return Ok(Loaded { file, ..loaded });
    }
    let timeline = Timeline::from_smf(&score)?;
    Ok(Loaded {
        score: None,
        passages: Arc::new(passages::of_midi(&timeline)),
        unfit: unfit(&timeline, hands),
        timeline: given(timeline, hands),
        file,
        written: Vec::new(),
    })
}

/// Makes the player of a timeline, on the output the settings choose; none without a home folder
/// to keep its piano in.
type MakePlayer = Box<dyn Fn(Timeline, &Settings) -> Option<Player>>;

struct Ready {
    transport: Entity<Transport>,
    clock: Clock,
    timeline: Arc<Timeline>,
    score: Option<Entity<ScoreView>>,
    /// What the ladder climbs: the measures and the phrases make it, not the hands.
    passages: Arc<Vec<Vec<Passage>>>,
    keyboard: Keyboard,
    /// What the falling notes call the measures, made once.
    bars: Arc<[SharedString]>,
    /// How many bars the music has as it numbers them, one repeated counted once.
    written: usize,
    /// The practice ladder; none for a file that is not a piece of the library, or with no note.
    rail: Option<Entity<Rail>>,
    _rail: Vec<Subscription>,
    /// The bars chosen in the music, to be repeated.
    _bars: Option<Subscription>,
    _observe: Subscription,
    /// The practice chosen, kept with the piece.
    _keep: Subscription,
    /// The runs that end, kept with the piece.
    _ended: Subscription,
}

// One a screen, never moved about: a box would only break the patterns that look inside `Ready`.
#[expect(clippy::large_enum_variant)]
enum State {
    Loading,
    Failed(SharedString),
    Ready(Ready),
}

pub struct PlayScreen {
    opening: Opening,
    make_player: MakePlayer,
    /// What the settings chose, read with the piece (the defaults until then).
    settings: Settings,
    /// The folder they are kept in; none without a home.
    config: Option<PathBuf>,
    title: SharedString,
    state: State,
    /// Whether it was opened from the piece's page, and goes back there rather than home.
    from_page: bool,
    /// Whether another page is shown in its place, to come back from: the keys struck there are not for
    /// the piece.
    away: bool,
    /// When he came back from it: a key struck before is told after.
    back_at: Option<Instant>,
    /// Whether he played since then: a run may be under way, on a pause too.
    played_since: bool,
    view: View,
    /// Whether the player brought the falling notes back, where the ladder's step fades them.
    brought_back: bool,
    /// The keys lit from outside the piece: the ones the player strikes.
    lights: Lights,
    struck: Arc<Struck>,
    /// The keys go to `struck` while it is there.
    _attached: Attached,
    _arrivals: Task<()>,
    /// The keys played last, and the pedal's last moves, oldest first.
    played: VecDeque<Played>,
    pedal: VecDeque<Pedal>,
    /// Whether the output is opened without a play: its piano is there, or a key was struck.
    sound_wanted: bool,
    /// Whether the piece was marked played in the library.
    marked: bool,
    /// What is open over the piece.
    panel: Option<Panel>,
    /// Whether the piece played as what he repeats was opened to be changed: it plays again after.
    held_up: bool,
    /// Whether the passage open in the title was changed.
    changed: bool,
    /// The bar whose music is shown under the grid of the bars, what was cut of it for which passage, and
    /// its view.
    look: Option<usize>,
    looked: Option<(Bars, Option<Arc<Excerpt>>)>,
    look_music: Entity<ExcerptView>,
    /// The number of rounds shown, chosen or not.
    rounds: u32,
    /// Where the passages of the title are scrolled to, and the one brought into view last.
    passages: ScrollHandle,
    in_view: Option<usize>,
    message: Option<Said>,
    /// How many messages there were.
    messages: u64,
    /// Whether the bars to repeat can be dragged over in the music: none is chosen yet.
    choosing: bool,
    /// What the score was last told.
    music: Music,
    /// The wrong key struck last out of the wait, and when.
    wrong: Option<(u8, Instant)>,
    /// The music of the next step, and the passage it is of.
    next_music: Entity<ExcerptView>,
    next_bars: Option<(usize, Option<Arc<Excerpt>>)>,
    /// The exercise offered once this one is done, chosen as it is: what comes later changes nothing here.
    /// Its bars are engraved then.
    then: Option<(Exercise, Piece)>,
    then_bars: Entity<exercise_card::Bars>,
    /// Whether the page that says an exercise is done, or a repeat over, was there at the last look.
    was_learned: bool,
    /// When the session was last asked its name for the exercise, and how many judgements there were at the
    /// last look.
    session_asked: Option<Instant>,
    judged: usize,
    /// Whether the hands of the parts are shown, to be changed.
    hands_open: bool,
    /// Whether the hands kept with the piece do not fit it, and are not used.
    hands_unfit: bool,
    /// The hands on the keys (`hand_view.rs`), what makes their plan, the keyboard they were painted on
    /// last, and what is painted of them at this frame; none where they are not shown.
    hands: Hands,
    hands_task: Task<()>,
    hands_board: Rc<Cell<Option<Board>>>,
    hands_over: Option<HandsOver>,
    /// Where the last frame of the falling notes wrote the fingers.
    worked: falling::Worked,
    /// The number of the save that writes the practice the library was given last.
    kept: Arc<Kept<u64>>,
    /// The number of the save that writes the hands the library was given last.
    hands_kept: Arc<Kept<u64>>,
    /// The number of the last save asked for of each kind, shared as `heard` is.
    asked: Rc<Cell<[u64; Unsaved::COUNT]>>,
    /// The highest number heard of each kind of save. Shared with those on their way, which may end
    /// once the screen is gone.
    heard: Rc<Cell<[u64; Unsaved::COUNT]>>,
    /// Where the piece's progress is kept; none without a home.
    store: Option<Store>,
    /// Where what is played of it is recorded; none without a home.
    sessions: Option<sessions::Store>,
    /// What was kept of the piece, read with it and brought up to date by what is done here: where
    /// its ladder stands (empty for a piece that is not of the library).
    progress: Progress,
    /// How many runs ended.
    runs: u64,
    /// What the run that ended last did to the progress kept, for its end to say; none until it is
    /// saved.
    outcome: Option<Outcome>,
    /// The steps passed and not saved yet, and when, in ms since the epoch: written again with the next.
    steps: BTreeMap<(String, u32), u64>,
    /// The notes learned one by one, over the piece paused.
    warming: Option<Warming>,
    /// How many times notes were asked.
    warmed: u64,
    /// The results on the notes not saved yet, as `steps`.
    readings: BTreeMap<(String, &'static str), (Best, u64)>,
    /// What could not be saved, one of each kind, the latest last, and what the header says of it:
    /// it says the latest.
    unsaved: Vec<(Unsaved, SharedString)>,
    /// Whether a keyboard is listened to, for the wait.
    midi_in: MidiIn,
    focus: FocusHandle,
    /// What happens here, announced; none before the piece is read, nor where nothing is.
    announcer: Option<Announcer>,
    /// Whether the window is closing.
    closing: bool,
    /// When the repeat that is over ended, until it is announced.
    repeated: Option<Moment>,
    /// What the saves asked for from now on wait for before they write: its closing.
    #[cfg(test)]
    held: Option<async_channel::Receiver<()>>,
}

/// What is said of what he repeats, for a moment, and what it offers: another repeat, in words.
struct Said {
    words: SharedString,
    offer: Option<(SharedString, Repeat)>,
}

/// What the score is told: the quiet hand, whether it is silent, the passages framed and the one played.
#[derive(Clone, Debug, Default, PartialEq)]
struct Music {
    quiet: Option<Hand>,
    silent: bool,
    framed: Vec<(usize, usize)>,
    played: Option<usize>,
}

/// A choice on its way to the library: the latest one only, written one at a time and in the
/// order chosen, so that an earlier one never lands after a later one.
struct Kept<T> {
    latest: Mutex<Option<T>>,
    writing: Mutex<()>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            latest: Mutex::new(None),
            writing: Mutex::new(()),
        }
    }
}

impl<T> Kept<T> {
    /// `choice` is the one to write from now on.
    fn wants(&self, choice: T) {
        *self.latest.lock().expect("the choice's lock") = Some(choice);
    }

    /// Writes the latest choice with `write`, unless a write before took it already. Blocking.
    fn write<R>(&self, write: impl FnOnce(T) -> R) -> Option<R> {
        let _turn = self.writing.lock().expect("the choice's lock");
        let latest = self.latest.lock().expect("the choice's lock").take();
        latest.map(write)
    }
}

impl Kept<u64> {
    /// Writes what the library was given last with `keep`, which says whether any was left, for the
    /// save of the latest number. Blocking.
    fn write_given(&self, keep: impl FnOnce() -> io::Result<bool>) -> Written<()> {
        self.write(|number| match keep() {
            // Another call took it, and says itself how it went.
            Ok(false) => None,
            wrote => Some((number, wrote.map(|_| ()))),
        })
        .flatten()
    }
}

/// The saves on their way, each with its piece's id, closed once written, whatever came of it: they
/// outlive the screen that asked for them, and the piece opened again meanwhile has them for its own.
#[derive(Default)]
struct OnTheirWay(Vec<(String, Unsaved, async_channel::Receiver<()>)>);

impl Global for OnTheirWay {}

/// What is kept of the piece `id`, read off the main thread, once what a screen before was still
/// writing there is written; nothing without a store or an id.
fn kept_progress(store: Option<Store>, id: Option<String>, cx: &mut App) -> Task<Progress> {
    let (Some(store), Some(id)) = (store, id) else {
        return Task::ready(Progress::default());
    };
    let saves = cx.default_global::<OnTheirWay>().0.iter();
    let before: Vec<_> = saves
        // The others go to the piece's metadata.
        .filter(|(of, what, _)| {
            *of == id && matches!(what, Unsaved::Run | Unsaved::Step | Unsaved::WarmUp)
        })
        .map(|(_, _, over)| over.clone())
        .collect();
    cx.background_executor().spawn(async move {
        for over in before {
            over.recv().await.ok();
        }
        store.load(&id)
    })
}

/// How often the practice is looked at, to be over for want of a key: it says when it was itself.
const IDLE_LOOK: Duration = Duration::from_secs(5);

/// After a repeat is stopped, how long before it is announced: the last keys struck for it are heard by
/// then, however late.
const LATE_KEYS: Duration = Duration::from_secs(1);

/// The recorded session, once what was played until now is written.
fn session(state: &State, cx: &App) -> Option<Receiver<String>> {
    match state {
        State::Ready(ready) => ready.transport.read(cx).session(),
        _ => None,
    }
}

impl EventEmitter<Back> for PlayScreen {}
impl EventEmitter<Open> for PlayScreen {}
impl EventEmitter<Then> for PlayScreen {}

impl PlayScreen {
    pub fn new(
        opening: Opening,
        ports: Arc<dyn Ports>,
        midi_in: &MidiIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (piece, engraved) = (opening.piece.clone(), opening.engraved());
        let opened = opening.clone();
        let asked = opening.font;
        let id = opening.library.as_ref().map(|(_, piece)| piece.id.clone());
        // What the settings choose: the MIDI output if there is one, else the built-in piano.
        let make_player: MakePlayer = Box::new(move |timeline, settings| {
            let (audio, font) = settings.audio(ports.clone());
            Some(Player::new(
                timeline,
                paths::data()?,
                asked.unwrap_or(font),
                Arc::new(soundfont::Curl::new()),
                audio,
            ))
        });
        let mut screen = Self::loading(opening, Store::open(), make_player, midi_in, window, cx);
        screen.config = paths::config();
        screen.sessions = sessions::Store::open();
        // What the piece's runs kept: what the first run to end is compared with.
        let progress = kept_progress(screen.store.clone(), id, cx);
        // The process that draws the score ends with the screen.
        let left = crate::score_process::Left::default();
        let leaving = left.clone();
        cx.on_release(move |_, _| leaving.leave()).detach();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let (loaded, practice) = cx
                .background_executor()
                .spawn(async move {
                    let loaded = load(&piece, engraved, opened.hands().as_deref(), &left);
                    (loaded, opened.practice())
                })
                .await;
            let progress = progress.await;
            // Last, as they may be changed while the piece is read.
            let (settings, unreadable) = cx.update(settings::kept).await;
            let font = asked.unwrap_or_else(|| settings.font());
            let installed = cx
                .background_executor()
                .spawn(async move { paths::data().is_some_and(|data| font.installed(&data)) })
                .await;
            this.update(cx, |this, cx| {
                this.settings = settings;
                if let (Some((_, piece)), Some(_)) = (&mut this.opening.library, practice) {
                    piece.practice = practice;
                }
                this.progress = progress;
                this.sound_wanted |= installed;
                if let Some(why) = unreadable {
                    toast(
                        Toast::failure("The settings cannot be read")
                            .detail(format!("{why}. The defaults are used.")),
                        cx,
                    );
                }
                timing(format_args!(
                    "opened the piece in {} ms",
                    started.elapsed().as_millis()
                ));
                match loaded {
                    Ok(loaded) => this.ready(loaded, this.opening.at, this.opening.play, cx),
                    Err(error) => this.state = State::Failed(error.into()),
                }
                cx.notify();
            })
        })
        .detach();
        screen
    }

    /// The screen before its piece is read: the keys are heard already. `store` keeps the piece's
    /// progress, `make_player` gives it its players.
    fn loading(
        opening: Opening,
        store: Option<Store>,
        make_player: MakePlayer,
        midi_in: &MidiIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let lights = Lights::default();
        let (arrived, arrivals) = async_channel::unbounded();
        let struck = Arc::new(Struck {
            lights: lights.clone(),
            sound: Mutex::default(),
            arrived,
        });
        let attached = midi_in.attach(struck.clone());
        let then_bars = cx.new(|_| exercise_card::Bars::default());
        cx.observe(&then_bars, |_, _, cx| cx.notify()).detach();
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| {
                this.closing = true;
                this.look_at_the_end(cx);
            })
            .ok();
            true
        });
        cx.on_release(|this, cx| {
            let why = if this.closing { Why::Closed } else { Why::Left };
            this.end_practice(why, cx);
        })
        .detach();
        cx.on_app_quit(|this, cx| {
            this.end_practice(Why::Closed, cx);
            async {}
        })
        .detach();
        let arrivals = cx.spawn(async move |this, cx| {
            while let Ok(arrival) = arrivals.recv().await {
                let shown = this.update(cx, |this, cx| match arrival {
                    Arrival::Key(played) => this.on_played(played, cx),
                    Arrival::Pedal(pedal) => this.on_pedal(pedal),
                });
                if shown.is_err() {
                    break;
                }
            }
        });
        Self {
            title: opening.title().into(),
            view: if opening.engraved() {
                opening.view
            } else {
                View::Falling
            },
            brought_back: false,
            from_page: false,
            away: false,
            back_at: None,
            played_since: false,
            opening,
            make_player,
            settings: Settings::default(),
            config: None,
            state: State::Loading,
            lights,
            struck,
            _attached: attached,
            _arrivals: arrivals,
            played: VecDeque::new(),
            pedal: VecDeque::new(),
            sound_wanted: false,
            marked: false,
            panel: None,
            held_up: false,
            changed: false,
            look: None,
            looked: None,
            look_music: cx.new(|_| ExcerptView::chosen()),
            rounds: CLEAN_RUNS,
            passages: ScrollHandle::new(),
            in_view: None,
            message: None,
            messages: 0,
            choosing: false,
            music: Music::default(),
            wrong: None,
            next_music: cx.new(|_| ExcerptView::default()),
            next_bars: None,
            then: None,
            then_bars,
            was_learned: false,
            session_asked: None,
            judged: 0,
            hands_open: false,
            hands_unfit: false,
            hands: Hands::default(),
            hands_task: Task::ready(()),
            hands_board: Rc::default(),
            hands_over: None,
            worked: falling::Worked::default(),
            kept: Arc::default(),
            hands_kept: Arc::default(),
            asked: Rc::default(),
            heard: Rc::default(),
            store,
            sessions: None,
            progress: Progress::default(),
            runs: 0,
            outcome: None,
            steps: BTreeMap::new(),
            warming: None,
            warmed: 0,
            readings: BTreeMap::new(),
            unsaved: Vec::new(),
            midi_in: midi_in.clone(),
            focus,
            announcer: None,
            closing: false,
            repeated: None,
            #[cfg(test)]
            held: None,
        }
    }

    /// The keys played last, oldest first, each with the instant it arrived.
    #[expect(
        dead_code,
        reason = "the keys played last, for what comes after the judge; the judge and the wait take each as it comes"
    )]
    pub fn played(&self) -> &VecDeque<Played> {
        &self.played
    }

    /// The pedal's last moves, oldest first, apart from the keys.
    #[expect(dead_code, reason = "the game's judgement reads the pedal")]
    pub fn pedal(&self) -> &VecDeque<Pedal> {
        &self.pedal
    }

    /// The pedal moved (sounded already): kept. Nothing on screen shows it.
    fn on_pedal(&mut self, pedal: Pedal) {
        if self.pedal.len() == PLAYED_KEPT {
            self.pedal.pop_front();
        }
        self.pedal.push_back(pedal);
    }

    /// A key came from MIDI in (lit and sounded already): kept, and shown.
    fn on_played(&mut self, played: Played, cx: &mut Context<Self>) {
        let elsewhere = self.away || self.back_at.is_some_and(|back| played.at < back);
        if elsewhere && played.velocity > 0 {
            return;
        }
        // Before anything takes the key: whatever is practised, it counts.
        if played.velocity > 0
            && let Some(daily) = daily::current(cx)
        {
            daily.update(cx, |daily, _| daily.key());
        }
        if self.played.len() == PLAYED_KEPT {
            self.played.pop_front();
        }
        self.played.push_back(played);
        // A key let go is told to the transport in any case: it may have been held as the
        // notes were asked.
        if self.warming.is_some() && played.velocity > 0 {
            self.read_key(played, cx);
            self.announce_key(cx);
        } else if played.velocity > 0 && self.waits_to_start(cx) {
            // The step waits for its first key: this one starts it, then is played.
            self.play_or_pause(cx);
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| {
                    this.tell_first_key(played, cx);
                    this.announce_key(cx);
                })
                .ok();
            });
        } else {
            self.tell_key(played, cx);
            if played.velocity > 0 {
                self.announce_key(cx);
            }
        }
        if played.velocity > 0 {
            // The first key struck opens the output, if nothing did yet; the next ones are heard.
            self.sound_wanted = true;
            if let State::Ready(ready) = &self.state {
                ready.transport.read(cx).player().warm();
            }
        }
        cx.notify();
    }

    /// The piece is open: it is announced, and what happens to it from now on.
    fn announce_piece(&mut self, cx: &mut Context<Self>) {
        let Some(events) = cx.try_global::<Events>().cloned() else {
            return;
        };
        let library = self.opening.library.as_ref();
        let piece = library.map(|(_, piece)| piece.id.clone());
        self.announcer = Some(Announcer::opened(events, piece, Moment::now()));
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_LOOK).await;
                let looked = this.update(cx, |this, cx| {
                    if let Some(announcer) = &mut this.announcer {
                        announcer.look(Moment::now(), || session(&this.state, cx));
                    }
                });
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// A key was struck, once it was handed to the recorder.
    fn announce_key(&mut self, cx: &App) {
        if let Some(announcer) = &mut self.announcer {
            announcer.key(Moment::now(), || session(&self.state, cx));
        }
    }

    /// A run or a step done `at`, which `saved` says to be kept.
    fn announce(&self, at: Moment, what: What, saved: Option<Receiver<()>>, cx: &App) {
        if let Some(announcer) = &self.announcer {
            announcer.done(at, what, || session(&self.state, cx), saved);
        }
    }

    /// A repeat that is over is announced once its last keys are heard, or before he does anything else.
    fn look_at_the_repeat(&mut self, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.read(cx);
        if !transport.has_repeat() {
            return;
        }
        if transport.learned().is_none() {
            self.announce_repeat(cx);
        } else if self.repeated.is_none() {
            let now = Moment::now();
            self.repeated = Some(now);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(LATE_KEYS).await;
                this.update(cx, |this, cx| {
                    // Not another one, over since.
                    if this.repeated.is_some_and(|at| at.up == now.up) {
                        this.announce_repeat(cx);
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    fn announce_repeat(&mut self, cx: &mut App) {
        let at = self.repeated.take().unwrap_or_else(Moment::now);
        let State::Ready(ready) = &self.state else {
            return;
        };
        let repeat = ready
            .transport
            .update(cx, |transport, _| transport.take_repeat());
        if let Some(what) = repeat {
            self.announce(at, what, None, cx);
        }
    }

    fn end_practice(&mut self, why: Why, cx: &mut App) {
        self.announce_repeat(cx);
        if let Some(announcer) = &mut self.announcer {
            announcer.over(Moment::now(), why, || session(&self.state, cx));
        }
    }

    /// The transport hears the key that started a step, unless its first note is still far, after a rest
    /// say: right as it may be, it would be judged wrong. It only started the step then.
    fn tell_first_key(&mut self, played: Played, cx: &mut Context<Self>) {
        let far = match &self.state {
            State::Ready(ready) => {
                let early = EARLY_MS * ready.clock.speed().factor();
                let owed = ready.clock.owed_at(played.at);
                owed.is_some_and(|owed| owed.ahead_ms > early)
            }
            _ => false,
        };
        if far {
            self.with_transport(|transport, _| transport.pass_over(played), cx);
        } else {
            self.tell_key(played, cx);
        }
    }

    /// The transport hears a key, and a wrong one is kept to be named.
    fn tell_key(&mut self, played: Played, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.clone();
        let count = |cx: &App| {
            let judged = transport.read(cx).judged();
            judged.map_or(0, |(_, said, _)| said.len())
        };
        let before = count(cx);
        transport.update(cx, |transport, cx| transport.key(played, cx));
        let judged = transport.read(cx).judged();
        let last = judged.and_then(|(_, said, _)| said.last().filter(|_| said.len() > before));
        if let Some(last) = last {
            let wrong = last.grade == Grade::Wrong;
            self.wrong = wrong.then(|| (last.key, Instant::now()));
        }
        cx.notify();
    }

    /// Whether the guide's step waits for a key, and nothing plays: a key starts it.
    fn waits_to_start(&self, cx: &App) -> bool {
        let State::Ready(ready) = &self.state else {
            return false;
        };
        let transport = ready.transport.read(cx);
        self.step(cx).is_some_and(|step| STEPS[step].wait)
            && transport.practice().keyboard()
            && !transport.player().wants_to_play()
            && !self.resting(cx)
    }

    /// The step the guide plays; none out of it.
    fn step(&self, cx: &App) -> Option<usize> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let rail = ready.rail.as_ref()?.read(cx);
        rail.shown().then(|| rail.coach().ladder().practised().1)
    }

    /// Whether a step was just passed, and the guide waits for him to go on; or the whole piece is
    /// learnt, and it has nothing more to lead.
    fn resting(&self, cx: &App) -> bool {
        let State::Ready(Ready {
            rail: Some(rail), ..
        }) = &self.state
        else {
            return false;
        };
        let coach = rail.read(cx).coach();
        coach.ladder().waiting() || (coach.mode() == Mode::Opening && coach.ladder().learnt())
    }

    /// Whether the exercise is learned, and the page that says so is over the piece.
    fn learned(&self, cx: &App) -> bool {
        match &self.state {
            State::Ready(ready) => ready.transport.read(cx).learned().is_some(),
            _ => false,
        }
    }

    /// Whether the pause between two steps, or after an exercise, is over the piece.
    fn pausing(&self, cx: &App) -> bool {
        match &self.state {
            _ if self.learned(cx) => true,
            State::Ready(Ready {
                rail: Some(rail), ..
            }) => rail.read(cx).passed().is_some(),
            _ => false,
        }
    }

    /// Makes the player of `loaded`, at `at`, playing or not.
    fn ready(&mut self, loaded: Loaded, at: f64, play: bool, cx: &mut Context<Self>) {
        let Some(player) = (self.make_player)(loaded.timeline, &self.settings) else {
            self.state = State::Failed("Gamme found no home folder to keep its piano in.".into());
            return;
        };
        self.hands_unfit = loaded.unfit;
        self.put(player, loaded.score, loaded.passages, at, play, cx);
        self.record(loaded.file, loaded.written, cx);
        self.announce_piece(cx);
        if let Some(asked) = self.opening.notes.take() {
            self.back_to_notes(asked, cx);
        }
    }

    /// What is played of a piece of the library is recorded from now on.
    fn record(&self, file: String, written: Vec<u32>, cx: &mut Context<Self>) {
        let (Some(store), Some((_, piece))) = (self.sessions.clone(), &self.opening.library) else {
            return;
        };
        let about = sessions::About {
            piece: piece.id.clone(),
            file,
            bars: Vec::new(),
            written,
        };
        self.with_transport(|transport, cx| transport.record(store, about, cx), cx);
    }

    /// Puts `player` on the screen, with its score and its ladder.
    fn put(
        &mut self,
        player: Player,
        score: Option<Arc<Score>>,
        passages: Arc<Vec<Vec<Passage>>>,
        at: f64,
        play: bool,
        cx: &mut Context<Self>,
    ) {
        let names: Vec<SharedString> = score.as_ref().map_or_else(Vec::new, |score| {
            score
                .measures()
                .iter()
                .map(|m| SharedString::from(m.name.clone()))
                .collect()
        });
        let keyboard = Keyboard::for_timeline(&player.timeline);
        let bars = Guide::bar_labels(&names);
        let written = match names.is_empty() {
            true => player.timeline.measure_count(),
            false => names.iter().collect::<BTreeSet<_>>().len(),
        };
        let rail = self.make_rail(&passages, &player.timeline, &names, cx);
        let (clock, timeline) = (player.clock.clone(), player.timeline.clone());
        let kept = self.opening.library.as_ref();
        let kept = kept.and_then(|(_, piece)| piece.practice);
        // Opened from no page and never chosen for, it is heard as it is written.
        let own = kept.or_else(|| {
            let has = [Hand::Right, Hand::Left];
            let has = has.map(|hand| timeline.notes().iter().any(|note| note.hand == hand));
            self.opening.way.map(|_| Choice::of(None, has))
        });
        let start = self.opening.way.map(|way| {
            let ladder = rail.as_ref().map(|rail| rail.read(cx).coach().ladder());
            way.start(ladder, own.unwrap_or_default())
        });
        let again = self.opening.again;
        let free = again.or(match start {
            Some(Start::Free(free)) => Some(free),
            _ => None,
        });
        let choice = free.map(|free| free.choice).or(own);
        if let Some(choice) = choice {
            player.set_speed(choice.speed);
        }
        // The guide leads from its part: the music stands there, unless he asked for another place.
        let part = rail.as_ref().map(|rail| rail.read(cx));
        match part.filter(|rail| rail.shown() && at == 0. && !play) {
            Some(rail) => {
                player.seek_measure(rail.start());
            }
            None => {
                let looped = free.filter(|_| again.is_none());
                let from = looped.and_then(|free| timeline.measure_start_ms(free.looped?.0));
                clock.seek_ms(from.unwrap_or(at));
            }
        }
        // The keys struck sound on this player's output from now on.
        self.struck.hear_on(player.keys());
        if self.sound_wanted {
            player.warm();
        }
        let mut practice = Practice::new(choice.unwrap_or_default(), player.chords.clone());
        if let Some(Free { heard, looped, .. }) = free {
            practice = practice.opened(heard, looped);
        }
        if let (Some(Way::Exercise(set)), None) = (self.opening.way, again) {
            practice = practice.repeating(Some(set.repeat()));
        }
        if again.is_some() {
            practice = practice.repeating(self.opening.repeat.clone());
        }
        let midi_in = self.midi_in.clone();
        let latency_ms = self.settings.latency_ms;
        let engraved = self.opening.engraved();
        let aid = self.view != View::Score;
        let transport = cx.new(|cx| {
            let mut transport =
                Transport::new(player, names, practice, midi_in, latency_ms, engraved, cx);
            transport.set_aid(aid);
            transport
        });
        let rail_heard = Self::hear_rail(rail.as_ref(), &transport, cx);
        // The score is drawn again with the screen: a view is drawn only when told to, and it
        // asks for its own frames only once it sees the clock move or a judgement fade.
        let observe = cx.observe(&transport, |this, _, cx| {
            this.see_playing(cx);
            this.tell_exercise(cx);
            this.tell_rail(cx);
            this.tell_keyboard(cx);
            this.tell_music(cx);
            this.look_at_the_repeat(cx);
            if this.end_main(cx).is_some() || this.learned(cx) {
                // What was open over the piece as it ended is not there under the page of the end.
                this.panel = None;
                this.held_up = false;
                this.message = None;
                this.show_hands(false, cx);
            }
            if let State::Ready(Ready {
                score: Some(score), ..
            }) = &this.state
            {
                score.update(cx, |_, cx| cx.notify());
            }
            cx.notify();
        });
        let keep = cx.subscribe(&transport, |this, _, choice: &Choice, cx| {
            // On the bars of an exercise, what he plays is not his choice for the piece.
            if !this.is_on_its_bars(cx) {
                this.keep_practice(*choice, cx);
            }
        });
        let ended = cx.subscribe(&transport, |this, _, ended: &Ended, cx| {
            let saved = this.keep_run(&ended.0, &ended.1, cx);
            this.announce(Moment::now(), ended.2.clone(), saved, cx);
        });
        let flashes = transport.read(cx).flashes().clone();
        let score = score.map(|score| {
            let head = Box::new(ClockHead(clock.clone()));
            // Each note's engraved head, for its judgement.
            let heads = timeline
                .notes()
                .iter()
                .map(|note| timeline.element(note).and_then(|id| score.head(id)))
                .collect();
            let whole_under = self.hands_open.then_some(LOW);
            let strip = self.view == View::Both;
            cx.new(|cx| {
                let mut view = ScoreView::new(score, head).judged(flashes, heads);
                view.set_whole_under(whole_under, cx);
                view.set_strip(strip, cx);
                view
            })
        });
        let chosen = score.as_ref().map(|score| {
            cx.subscribe(score, |this, _, &Bars(first, last), cx| {
                this.repeat((first, last), cx);
            })
        });
        self.music = Music::default();
        self.choosing = false;
        if play || free.is_some_and(|free| free.plays) {
            transport.update(cx, |transport, cx| transport.toggle(cx));
        }
        self.state = State::Ready(Ready {
            transport,
            clock,
            timeline,
            score,
            passages,
            keyboard,
            bars,
            written,
            rail,
            _rail: rail_heard,
            _bars: chosen,
            _observe: observe,
            _keep: keep,
            _ended: ended,
        });
        self.tell_hands(cx);
        self.plan_hands(cx);
        self.place_ladder(cx);
        // Without a keyboard, nothing would wait.
        if start == Some(Start::Led { at_once: true }) && self.keyboard(cx) {
            self.play_or_pause(cx);
        }
    }

    /// What the guide asks is done here.
    fn hear_rail(
        rail: Option<&Entity<Rail>>,
        transport: &Entity<Transport>,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let Some(rail) = rail else {
            return Vec::new();
        };
        rail.update(cx, |rail, _| rail.set_transport(transport.clone()));
        vec![
            cx.subscribe(rail, |this, _, ask: &Ask, cx| this.on_ask(ask, cx)),
            cx.observe(rail, |this, _, cx| {
                this.place_ladder(cx);
                cx.notify();
            }),
        ]
    }

    /// The ladder of a piece of the library, where its progress says the player stands; left, when
    /// the one it replaces was (the hands of the piece's parts changed).
    fn make_rail(
        &self,
        passages: &[Vec<Passage>],
        timeline: &Timeline,
        names: &[SharedString],
        cx: &mut Context<Self>,
    ) -> Option<Entity<Rail>> {
        self.opening.library.as_ref()?;
        let ladder = Ladder::new(passages, timeline, &self.progress.ladder)?;
        let mut coach = Coach::new(ladder);
        let left = match &self.state {
            State::Ready(Ready { rail, .. }) => rail
                .as_ref()
                .is_some_and(|rail| rail.read(cx).coach().mode() == Mode::Free),
            // As the piece opens, unless it is to be led.
            _ => {
                self.opening.again.is_some()
                    || self.opening.way.is_some_and(|way| {
                        let start = way.start(Some(coach.ladder()), Choice::default());
                        matches!(start, Start::Free(_))
                    })
            }
        };
        if left {
            coach.leave();
        }
        // Names that do not fit the measures played are not used (as `Transport::names`).
        let fit = names.len() == timeline.measure_count();
        let names = if fit { names.to_vec() } else { Vec::new() };
        Some(cx.new(|_| Rail::new(coach, names)))
    }

    /// Whether the ladder is on screen: it leads what is played.
    fn laddered(&self, cx: &App) -> bool {
        matches!(&self.state, State::Ready(Ready { rail: Some(rail), .. }) if rail.read(cx).shown())
    }

    /// How strong the falling notes of `ready` are: on the ladder, the step played says it, unless
    /// they are brought `back`.
    fn strength(&self, ready: &Ready, view: View, back: bool, cx: &App) -> f32 {
        let rail = ready.rail.as_ref().map(|rail| rail.read(cx));
        let step = rail
            .filter(|rail| rail.shown())
            .map(|rail| rail.coach().ladder().practised().1);
        let score = ready.score.is_some() && view != View::Falling;
        aid::strength(score, step, back)
    }

    /// Whether the step played fades the notes under the score.
    fn fades(&self, ready: &Ready, cx: &App) -> bool {
        self.strength(ready, View::Both, false, cx) < aid::FULL
    }

    /// Whether the notes can be brought back: they fade, in the view that has them and the score, and
    /// have the room to be seen.
    fn offers_back(&self, ready: &Ready, window: &Window, cx: &App) -> bool {
        self.view == View::Both && !self.crowded(ready, window) && self.fades(ready, cx)
    }

    /// Whether the window is too low for a whole system over the falling notes and the parts' hands.
    fn low(ready: &Ready, window: &Window) -> bool {
        ready.score.is_some() && window.viewport_size().height < LOW
    }

    /// Whether the falling notes under the score leave it their room: the parts' hands are shown in a
    /// low window.
    fn crowded(&self, ready: &Ready, window: &Window) -> bool {
        self.hands_open && Self::low(ready, window)
    }

    /// The transport hears whether any falling note is shown. Those hidden while the parts' hands are
    /// shown in a low window count as shown: the player did not choose to play without them, and
    /// nothing of his run changes as they go and come back.
    fn tell_aid(&self, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let strength = self.strength(ready, self.view, self.brought_back, cx);
        let aid = self.view != View::Score && strength > 0.;
        ready
            .transport
            .update(cx, |transport, _| transport.set_aid(aid));
    }

    /// Brings the falling notes back whole, or gives their fading back.
    fn bring_back(&mut self, window: &Window, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        if !self.offers_back(ready, window, cx) {
            return;
        }
        self.brought_back = !self.brought_back;
        self.tell_aid(cx);
        cx.notify();
    }

    /// The step played says how strong the falling notes are, and which hand is quiet.
    fn place_ladder(&mut self, cx: &mut Context<Self>) {
        self.tell_aid(cx);
        self.tell_keyboard(cx);
        self.tell_music(cx);
    }

    /// The score hears who plays each of its notes.
    fn tell_hands(&self, cx: &mut Context<Self>) {
        let State::Ready(Ready {
            score: Some(score),
            timeline,
            ..
        }) = &self.state
        else {
            return;
        };
        score.update(cx, |view, cx| {
            let score = view.score().clone();
            let notes: Vec<_> = timeline
                .notes()
                .iter()
                .filter_map(|note| Some((score.head(timeline.element(note)?)?, note.hand)))
                .collect();
            view.set_hands(timeline.hands(), notes, cx);
        });
    }

    /// The fingers of the piece and the places of its hands are worked out, off the main thread; until
    /// they are, no hand is shown.
    fn plan_hands(&mut self, cx: &mut Context<Self>) {
        self.hands.set_plan(None);
        let State::Ready(ready) = &self.state else {
            return;
        };
        let timeline = ready.timeline.clone();
        let made = cx
            .background_executor()
            .spawn(async move { Arc::new(Plan::of(&timeline)) });
        // One asked for before is given up.
        self.hands_task = cx.spawn(async move |this, cx| {
            let plan = made.await;
            this.update(cx, |this, cx| {
                if let State::Ready(ready) = &this.state
                    && let Some(score) = &ready.score
                {
                    let (timeline, plan) = (ready.timeline.clone(), plan.clone());
                    score.update(cx, |score, cx| score.suggest(timeline, plan, cx));
                }
                this.hands.set_plan(Some(plan));
                cx.notify();
            })
            .ok();
        });
    }

    /// Whether the player is asked for keys the music waits for.
    fn asks_keys(&self, ready: &Ready, cx: &App) -> bool {
        let practice = ready.transport.read(cx).practice();
        let waits = match self.step(cx) {
            Some(step) => STEPS[step].wait,
            None => practice.choice().wait && practice.can_wait(),
        };
        waits && !practice.played_for_him()
    }

    /// The stretches of the piece that go round, in ms.
    fn stretches(&self, ready: &Ready, cx: &App) -> Vec<(f64, f64)> {
        let end_ms = ready.timeline.duration_ms();
        let start = |bar| ready.timeline.measure_start_ms(bar).unwrap_or(end_ms);
        let spans = self.goes_round(ready, cx);
        let stretches = spans.as_slice().iter();
        stretches
            .map(|&(first, last)| (start(first), start(last + 1)))
            .filter(|(from, to)| to > from)
            .collect()
    }

    /// Where the hands are at this frame, and the poses still to be worked out sent for.
    fn move_hands(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.hands_over = None;
        let State::Ready(ready) = &self.state else {
            return;
        };
        let heard = !ready.transport.read(cx).practice().keyboard();
        let playing = match self.hands_now(ready, cx) {
            // With no piano connected, both are heard to play along with on another one.
            Playing::Listen if heard => Playing::Both,
            playing => playing,
        };
        if let Some(score) = &ready.score {
            let shown = self.settings.hands;
            let has = |hand| shown && hand_view::hands(playing).any(|it| it == hand);
            let hands = score_fingers::Hands {
                right: has(Hand::Right),
                left: has(Hand::Left),
            };
            score.update(cx, |score, cx| score.show_fingers(hands, cx));
        }
        let plan = self.hands.plan().cloned();
        let lays = plan.as_ref().is_none_or(|plan| plan.lays(playing));
        let seen = self.view != View::Score && !self.crowded(ready, window);
        if !self.settings.hands || !seen || playing == Playing::Listen || !lays {
            self.hands.hide();
            return;
        }
        let stretches = self.stretches(ready, cx);
        let position = hand_view::gone_round(ready.clock.position_ms(), &stretches);
        let plays = ready.transport.read(cx).player().wants_to_play();
        let waits = self.asks_keys(ready, cx);
        // Once the last chord is struck nothing is owed: the hands stay on it, not on the first one.
        let clock = &ready.transport.read(cx).player().clock;
        let owes = !plays || clock.owed_at(Instant::now()).is_some();
        let asked = (waits && owes).then(|| self.keys_now(ready, cx));
        let asked = asked.filter(|(_, keys)| !keys.is_empty());
        let starts = stretches.iter().map(|(from, _)| *from);
        let starts = starts.chain(stretches.is_empty().then_some(0.));
        let mut starts = starts.map(|from| (position - from).abs() < SLACK_MS);
        let at_ms = asked.map_or(position, |(at, _)| at);
        // Stopped out of the bars to play, none of them has begun: what is asked first is shown.
        let begun = plays || hand_view::inside(position, &stretches);
        let asks = hand_view::Asks {
            playing,
            at_ms,
            position_ms: if begun { position } else { at_ms },
            placed: !plays && starts.any(|at| at),
            goes_on: plays && !waits,
            stretches: &stretches,
            still: cx.reduce_motion(),
            now: ready.clock.now(),
        };
        let laid = plan.iter().filter(|_| asks.placed).flat_map(|plan| {
            let hands = hand_view::hands(playing);
            hands.filter_map(|hand| plan.placed(hand, asks.at_ms, &stretches))
        });
        let laid = laid.collect();
        let timeline = ready.timeline.clone();
        if let Some((store, plan, board, missing)) = self.hands.missing(&asks) {
            let of = plan.clone();
            let work = cx
                .background_executor()
                .spawn(async move { hand_view::work(store, &of, &board, &missing) });
            cx.spawn(async move |this, cx| {
                let laid = work.await;
                this.update(cx, |this, cx| {
                    this.hands.laid(laid, &plan, board);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        let drawn = self.hands.frame(&asks, &timeline);
        if self.hands.moving(asks.now) && !asks.still {
            window.request_animation_frame();
        }
        let (this, seen) = (cx.entity().downgrade(), self.hands_board.clone());
        let on_board = move |board: Board, window: &mut Window, cx: &mut App| {
            if seen.replace(Some(board)) == Some(board) {
                return;
            }
            // Told once the frame is painted.
            let this = this.clone();
            window.defer(cx, move |_, cx| {
                this.update(cx, |this, cx| {
                    if this.hands.set_board(board) {
                        cx.notify();
                    }
                })
                .ok();
            });
        };
        self.hands_over = Some(HandsOver {
            plan,
            playing,
            drawn,
            laid,
            wrong: None,
            on_board: Rc::new(on_board),
        });
    }

    /// The hand the player does not play, when he plays the other.
    fn quiet(&self, ready: &Ready, cx: &App) -> Option<Hand> {
        match self.hands_now(ready, cx) {
            Playing::Right => Some(Hand::Left),
            Playing::Left => Some(Hand::Right),
            Playing::Both | Playing::Listen => None,
        }
    }

    /// The hands of his part: the guide's step's, before it is played too, but one that has no note in
    /// it.
    fn hands_now(&self, ready: &Ready, cx: &App) -> Playing {
        let rail = ready.rail.as_ref().map(|rail| rail.read(cx));
        let Some(rail) = rail.filter(|rail| rail.shown()) else {
            return ready.transport.read(cx).practice().followed();
        };
        let ladder = rail.coach().ladder();
        let (passage, step) = ladder.practised();
        match (STEPS[step].playing, ladder.climbs()[passage].hands(step)) {
            (Playing::Both, "right hand") => Playing::Right,
            (Playing::Both, "left hand") => Playing::Left,
            (playing, _) => playing,
        }
    }

    /// Whether the hand that is quiet does not sound: the other one alone is played for him.
    fn silent(ready: &Ready, cx: &App) -> bool {
        let practice = ready.transport.read(cx).practice();
        practice.played_for_him() || practice.heard().is_some()
    }

    /// The score hears which hand is quiet, whether it sounds, which bars are repeated and which of them are
    /// played, and whether some are to be chosen, when that changed.
    fn tell_music(&mut self, cx: &mut Context<Self>) {
        if self.warming.is_some() {
            // The notes asked say which hand is quiet; the piece's is told as they are left.
            return;
        }
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.read(cx);
        let practice = transport.practice();
        let guided = self.laddered(cx) || practice.led().is_some();
        let choosing = !guided && practice.repeat().is_some_and(|it| it.passages.is_empty());
        let mut music = Music {
            quiet: self.quiet(ready, cx),
            silent: Self::silent(ready, cx),
            ..Music::default()
        };
        if !guided {
            music.framed = practice.spans().as_slice().to_vec();
            music.played = transport.passage_now();
        }
        if let Some(score) = ready.score.clone() {
            score.update(cx, |score, cx| {
                if choosing != self.choosing {
                    score.set_choosing(choosing, cx);
                }
                if music != self.music {
                    score.set_quiet(music.quiet, cx);
                    score.set_framed(music.framed.clone(), music.played, cx);
                    score.set_silent(music.silent, cx);
                }
            });
        }
        if music.played != self.in_view
            && let Some(played) = music.played
        {
            self.passages.scroll_to_item(played);
        }
        self.in_view = music.played;
        self.choosing = choosing;
        self.music = music;
    }

    /// Whether a keyboard is listened to.
    fn keyboard(&self, cx: &App) -> bool {
        match &self.state {
            State::Ready(ready) => ready.transport.read(cx).practice().keyboard(),
            _ => false,
        }
    }

    /// The notes asked hear whether a keyboard is there: the key of the one asked is shown without.
    fn tell_keyboard(&mut self, cx: &mut Context<Self>) {
        let keyboard = self.keyboard(cx);
        if let Some(warming) = &mut self.warming
            && warming.warm.held() == keyboard
        {
            warming.warm.plug(keyboard, Instant::now());
        }
    }

    /// The notes of the passage practised that can be read; none without a score.
    fn to_read<'a>(&self, ready: &'a Ready, cx: &'a App) -> impl Iterator<Item = Read> + 'a {
        let rail = ready.rail.as_ref().map(|rail| rail.read(cx));
        let score = ready.score.as_ref().map(|score| score.read(cx).score());
        let both = rail.zip(score).into_iter();
        both.flat_map(|(rail, score)| {
            let ladder = rail.coach().ladder();
            let measures = ladder.climbs()[ladder.practised().0].measures.clone();
            warm_up::notes(&ready.timeline, score, measures)
        })
    }

    /// Asks the notes of the passage practised one by one, the piece paused where it is: those of the hand
    /// of the ladder's step, or of the other when that one has none.
    fn learn_notes(&mut self, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let Some(rail) = &ready.rail else {
            return;
        };
        let notes: Vec<Read> = self.to_read(ready, cx).collect();
        let has = |playing| notes.iter().any(|note| warm_up::plays(playing, note.hand));
        let ladder = rail.read(cx).coach().ladder();
        let (passage, step) = ladder.practised();
        let own = STEPS[step].playing;
        let one = READ_BY.into_iter().find(|playing| has(*playing));
        let Some(playing) = Some(own).filter(|own| has(*own)).or(one) else {
            return;
        };
        let passage = &ladder.climbs()[passage];
        let Some(warm) = Self::warm_up(&notes, playing) else {
            return;
        };
        let asked = Asked {
            warm,
            notes,
            measures: passage.measures.clone(),
            passage: passage.id.clone(),
            step,
            playing,
        };
        let transport = ready.transport.clone();
        transport.update(cx, Transport::pause);
        self.open_notes(asked, cx);
    }

    /// The notes asked before the piece was opened again go on where they were, on its new score.
    fn back_to_notes(&mut self, mut asked: Asked, cx: &mut Context<Self>) {
        let State::Ready(Ready {
            score: Some(score),
            timeline,
            ..
        }) = &self.state
        else {
            return;
        };
        let score = score.read(cx).score();
        let notes: Vec<Read> = warm_up::notes(timeline, score, asked.measures.clone()).collect();
        let Some(mut warm) = asked.warm.engraved_again(&asked.notes, &notes) else {
            return;
        };
        let now = Instant::now();
        // One just found was about to give way.
        warm.advance(now);
        warm.plug(self.keyboard(cx), now);
        let ended = warm.over().then(|| warm.counted());
        (asked.warm, asked.notes) = (warm, notes);
        self.open_notes(asked, cx);
        if let Some(counted) = ended {
            self.show_bars_read(counted, cx);
        }
    }

    /// The page of the notes over the piece, its score on theirs.
    fn open_notes(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let quiet = match asked.playing {
            Playing::Right => Some(Hand::Left),
            Playing::Left => Some(Hand::Right),
            Playing::Both | Playing::Listen => None,
        };
        self.ask_notes(asked, cx);
        if let State::Ready(Ready {
            score: Some(score), ..
        }) = &self.state
        {
            score.update(cx, |score, cx| {
                score.set_strip(true, cx);
                score.set_quiet(quiet, cx);
                score.reveal(cx);
            });
        }
    }

    /// Those of `notes` that `playing` plays, from the first.
    fn warm_up(notes: &[Read], playing: Playing) -> Option<WarmUp> {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        WarmUp::new(notes, playing, seed, Instant::now())
    }

    /// Asks these notes.
    fn ask_notes(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let Asked {
            mut warm,
            notes,
            measures,
            passage,
            step,
            playing,
        } = asked;
        if !self.keyboard(cx) {
            warm.hold(false, Instant::now());
        }
        self.warmed += 1;
        let zoom = match (&self.warming, &self.state) {
            (Some(before), _) => before.zoom,
            (None, State::Ready(ready)) => {
                let score = ready.score.as_ref();
                score.map_or(1., |score| score.read(cx).zoom())
            }
            _ => 1.,
        };
        self.warming = Some(Warming {
            warm,
            notes,
            measures,
            passage,
            step,
            playing,
            turn: self.warmed,
            zoom,
            bars: Vec::new(),
            _next: None,
        });
        self.show_reading(cx);
    }

    /// The score lights the note asked; it is played again once there is none.
    fn show_reading(&self, cx: &mut Context<Self>) {
        if let State::Ready(Ready {
            score: Some(score), ..
        }) = &self.state
        {
            let warm = self.warming.as_ref().map(|warming| &warming.warm);
            score.update(cx, |score, cx| {
                let reading = warm.map(|warm| notes_view::reading(warm, score.score()));
                score.set_reading(reading, cx);
            });
        }
        cx.notify();
    }

    /// A key struck while the notes are asked.
    fn read_key(&mut self, played: Played, cx: &mut Context<Self>) {
        let Some(warming) = &mut self.warming else {
            return;
        };
        if warming.warm.strike(played.key, played.at).is_none() {
            return;
        }
        if warming.warm.status() == Status::Right {
            let turn = warming.turn;
            warming._next = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FOUND).await;
                this.update(cx, |this, cx| this.next_note(turn, cx)).ok();
            }));
        }
        self.show_reading(cx);
    }

    /// The note found gives way to the next one, or to the end.
    fn next_note(&mut self, turn: u64, cx: &mut Context<Self>) {
        let Some(warming) = self.warming.as_mut().filter(|on| on.turn == turn) else {
            return;
        };
        warming.warm.advance(Instant::now());
        self.note_left(cx);
    }

    /// A note gave way: the next one is asked, or they are over. The result is kept then, if each was
    /// asked on a keyboard, and the bars of those that took longer are shown.
    fn note_left(&mut self, cx: &mut Context<Self>) {
        let keyboard = self.keyboard(cx);
        let Some(warming) = &mut self.warming else {
            return;
        };
        if !keyboard {
            warming.warm.hold(false, Instant::now());
        }
        if warming.warm.over() {
            let counted = warming.warm.counted();
            let outcome = warming.warm.outcome();
            let of = (warming.passage.clone(), hand_id(warming.playing));
            self.show_bars_read(counted, cx);
            if counted {
                let best = Best {
                    right: outcome.right,
                    of: outcome.of,
                };
                self.keep_reading(of, best, cx);
            }
        }
        self.show_reading(cx);
    }

    /// The bars of the notes just read, those that took longer marked when they `counted`.
    fn show_bars_read(&mut self, counted: bool, cx: &mut Context<Self>) {
        let (
            Some(warming),
            State::Ready(Ready {
                score: Some(score), ..
            }),
        ) = (&mut self.warming, &self.state)
        else {
            return;
        };
        let score = score.read(cx).score().clone();
        let went = |mark| warming.warm.went(mark);
        let longer = went(Mark::Missed).chain(went(Mark::Slow));
        let longer = longer.filter(|_| counted);
        let heads: Vec<_> = longer
            .filter_map(|note| score.head(&note.element))
            .collect();
        let lines = Excerpt::lines("notes", &score, warming.measures.clone(), &heads);
        warming.bars = lines
            .into_iter()
            .map(|line| {
                let view = cx.new(|_| ExcerptView::named("The bars of the notes you read"));
                (Arc::new(line), view)
            })
            .collect();
    }

    /// The notes are about to be left: once the last is found they are over, and kept, without waiting
    /// for it to give way.
    fn end_if_all_found(&mut self, cx: &mut Context<Self>) {
        if let Some(warming) = &self.warming
            && warming.warm.all_found()
        {
            self.next_note(warming.turn, cx);
        }
    }

    /// A result on the notes of a passage: kept off the main thread, with those that failed before. It is
    /// in the piece's progress once it is saved.
    fn keep_reading(&mut self, of: (String, &'static str), best: Best, cx: &mut Context<Self>) {
        let at = progress::now_ms();
        let waiting = self.readings.entry(of.clone()).or_insert((best, at));
        if best.beats(waiting.0) {
            *waiting = (best, at);
        }
        let (Some((_, piece)), Some(store)) = (&self.opening.library, self.store.clone()) else {
            self.progress.read(&of.0, of.1, best);
            return;
        };
        let (id, readings) = (piece.id.clone(), self.readings.clone());
        let number = self.next_save(Unsaved::WarmUp);
        self.save(
            Unsaved::WarmUp,
            move || {
                let read = readings
                    .iter()
                    .map(|(of, (best, at))| (of, *best, Some(*at)));
                let kept = store.keep_readings_at(&id, read.collect());
                // This one refused is said, though others were kept: they are heard with the next.
                let kept = kept.and_then(|kept| match kept.contains_key(&of) {
                    true => Ok((readings, kept)),
                    false => Err(progress::unknown_shape()),
                });
                Some((number, kept))
            },
            move |this, (readings, kept)| {
                this.readings
                    .retain(|of, best| readings.get(of) != Some(&*best));
                for ((passage, hand), kept) in kept {
                    // Another window may have read better.
                    this.progress.read(&passage, hand, kept.best);
                }
            },
            cx,
        );
    }

    /// What the page of the notes asks.
    fn on_notes(&mut self, want: Want, cx: &mut Context<Self>) {
        let Some(warming) = &mut self.warming else {
            return;
        };
        match want {
            Want::Back => self.leave_notes(cx),
            Want::Connect => self.go_to(Open::Piano, cx),
            Want::Show => {
                warming.warm.show();
                self.show_reading(cx);
            }
            Want::Next if warming.warm.over() => {}
            Want::Next => {
                warming.warm.go_on(Instant::now());
                self.note_left(cx);
            }
            Want::Play => {
                let (passage, step) = (warming.passage.clone(), warming.step);
                self.leave_notes(cx);
                self.play_part(&passage, step, cx);
            }
            Want::Again => {
                let mut asked = warming.asked();
                if let Some(warm) = Self::warm_up(&asked.notes, asked.playing) {
                    asked.warm = warm;
                    self.ask_notes(asked, cx);
                }
            }
        }
    }

    /// Plays the part whose notes were read: the one the guide is on, unless the piece was opened again
    /// since, which puts the guide back where the player stands.
    fn play_part(&mut self, passage: &str, step: usize, cx: &mut Context<Self>) {
        let rail = match &self.state {
            State::Ready(ready) => ready.rail.clone().filter(|rail| rail.read(cx).shown()),
            _ => None,
        };
        let elsewhere = rail.and_then(|rail| {
            let ladder = rail.read(cx).coach().ladder();
            let at = ladder.climbs().iter().position(|it| it.id == passage)?;
            (at != ladder.practised().0).then_some((rail, at))
        });
        match elsewhere {
            Some((rail, at)) => rail.update(cx, |rail, cx| {
                rail.look(Some(at), cx);
                rail.practise(step, cx);
            }),
            None => self.play_or_pause(cx),
        }
    }

    /// Back to the piece and its ladder as they were.
    fn leave_notes(&mut self, cx: &mut Context<Self>) {
        self.end_if_all_found(cx);
        let Some(warming) = self.warming.take() else {
            return;
        };
        let (strip, quiet) = (self.view == View::Both, self.music.quiet);
        if let State::Ready(Ready {
            score: Some(score), ..
        }) = &self.state
        {
            score.update(cx, |score, cx| {
                score.set_zoom(warming.zoom, cx);
                score.set_strip(strip, cx);
                score.set_quiet(quiet, cx);
                score.reveal(cx);
            });
        }
        self.tell_music(cx);
        self.show_reading(cx);
    }

    /// What the page of the notes is on.
    fn notes_now<'a>(&self, warming: &'a Warming, cx: &App) -> notes_view::Now<'a> {
        notes_view::Now {
            warm: &warming.warm,
            piano: self.keyboard(cx),
            names: self.settings.note_names,
        }
    }

    /// What the judge said so far, to the rail: it hears what is new.
    fn tell_rail(&self, cx: &mut Context<Self>) {
        let State::Ready(Ready {
            rail: Some(rail),
            transport,
            ..
        }) = &self.state
        else {
            return;
        };
        let rail = rail.clone();
        transport.update(cx, |transport, cx| {
            if let Some((run, judgements, over)) = transport.judged() {
                rail.update(cx, |rail, cx| rail.follow(run, judgements, over, cx));
            }
        });
    }

    fn on_ask(&mut self, ask: &Ask, cx: &mut Context<Self>) {
        if matches!(ask, Ask::Drive(_) | Ask::Hear(_) | Ask::Whole) {
            // The run starts with the notes of its own step, not with those of the step before.
            self.tell_aid(cx);
        }
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.clone();
        if let (Ask::Drive(_) | Ask::Hear(_), Some(rail)) = (ask, &ready.rail) {
            let ladder = rail.read(cx).coach().ladder();
            let (passage, step) = ladder.practised();
            let step = sessions::Step {
                passage: ladder.climbs()[passage].id.clone(),
                step: step as u32,
            };
            transport.update(cx, |transport, _| transport.set_step(Some(step)));
        }
        match ask {
            Ask::Drive(drive) => transport.update(cx, |transport, cx| transport.drive(drive, cx)),
            Ask::Hear(drive) => transport.update(cx, |transport, cx| transport.hear(drive, cx)),
            Ask::Pause => transport.update(cx, Transport::pause),
            Ask::Keep { passage, step } => {
                let passed = self.progress.ladder.get(passage);
                let again = passed.is_some_and(|passed| passed.contains(step));
                let saved = self.keep_step(passage, *step, cx);
                if let (false, Some(bars)) = (again, self.bars_of(passage, cx)) {
                    let what = What::StepPassed { bars, step: *step };
                    self.announce(Moment::now(), what, Some(saved), cx);
                }
            }
            Ask::Whole => transport.update(cx, Transport::play_whole),
            Ask::Leave => transport.update(cx, Transport::leave_ladder),
        }
    }

    /// Space, or the play button: what the ladder waits to start, the whole piece once an exercise is
    /// learned, else play or pause.
    fn play_or_pause(&mut self, cx: &mut Context<Self>) {
        if self.learned(cx) {
            self.on_passed(OnPassed::GoOn, cx);
            return;
        }
        if self.editing() {
            // Done with it, and it plays.
            self.held_up = true;
            self.close(cx);
            return;
        }
        if self.choosing {
            // Nothing to play until a bar is chosen.
            self.open(Panel::Bars, cx);
            return;
        }
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.clone();
        let started = ready
            .rail
            .clone()
            .is_some_and(|rail| rail.update(cx, |rail, cx| rail.play(cx)));
        if !started {
            transport.update(cx, |transport, cx| transport.toggle(cx));
        }
    }

    /// The number of the save of `what` about to be asked for.
    fn next_save(&self, what: Unsaved) -> u64 {
        let mut asked = self.asked.get();
        asked[what as usize] += 1;
        self.asked.set(asked);
        asked[what as usize]
    }

    /// Saves something with `write`, off the main thread, then hands what it says to `saved`; a
    /// failure is said in the header, as `what`, or in a toast once the screen is gone. The saves
    /// may be heard in any order: an older one changes nothing of what a newer one said. The app
    /// quitting waits for it, once its window is gone (`last_writes.rs`).
    fn save<T: Send + 'static>(
        &mut self,
        what: Unsaved,
        write: impl FnOnce() -> Written<T> + Send + 'static,
        saved: impl FnOnce(&mut Self, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        let (asked, heard) = (self.asked.clone(), self.heard.clone());
        let title = self.title.clone();
        let library = self.opening.library.as_ref();
        let from = library.cloned();
        // Closed once written, whatever came of it.
        let (writing, over) = async_channel::bounded::<()>(1);
        if let Some((_, piece)) = &from {
            let saves = &mut cx.default_global::<OnTheirWay>().0;
            saves.retain(|(_, _, over)| !over.is_closed());
            saves.push((piece.id.clone(), what, over.clone()));
        }
        let quit = App::on_app_quit(cx, move |_| {
            let over = over.clone();
            async move {
                over.recv().await.ok();
            }
        });
        #[cfg(test)]
        let held = self.held.clone();
        let write = async move {
            let _writing = writing;
            #[cfg(test)]
            tests::let_go(held).await;
            let (number, written) = write()?;
            let written = written.map_err(|error| {
                eprintln!("gamme: {what:?} not saved: {error}");
                // As it is now: the repository may have been removed since the piece was opened.
                let anew = from.map_or(Anew::Add, |(library, piece)| Anew::of(&library, &piece));
                (error, anew)
            });
            Some((number, written))
        };
        let written = last_writes::spawn(write, cx);
        cx.spawn(async move |this, cx| {
            let _quit = quit;
            let Ok(Some((number, written))) = written.recv().await else {
                return;
            };
            let mut highest = heard.get();
            let newest = number > highest[what as usize];
            highest[what as usize] = highest[what as usize].max(number);
            heard.set(highest);

            // A toast stays: a save still on its way may yet write what this one did not, but for
            // a run, which no other one writes.
            let last = what == Unsaved::Run || number == asked.get()[what as usize];
            let once_left = match &written {
                Err((error, anew)) if last => Some(what.said_once_left(error, anew)),
                _ => None,
            };
            let shown = this.update(cx, |this, cx| {
                match written {
                    Ok(value) => {
                        saved(this, value);
                        let settled = match what {
                            // They say themselves whether one is left to save.
                            Unsaved::Step => this.steps.is_empty(),
                            Unsaved::WarmUp => this.readings.is_empty(),
                            _ => newest,
                        };
                        if settled {
                            this.saved(what);
                        }
                    }
                    Err((error, anew)) => {
                        let left = match what {
                            Unsaved::Step => !this.steps.is_empty(),
                            Unsaved::WarmUp => !this.readings.is_empty(),
                            _ => true,
                        };
                        if newest && left {
                            this.saved(what);
                            let said = (what, what.said(&error, &anew).into());
                            match what {
                                // The least of them: the last one is what the header says.
                                Unsaved::Played => this.unsaved.insert(0, said),
                                _ => this.unsaved.push(said),
                            }
                        }
                    }
                }
                cx.notify();
            });
            if let (Err(_), Some(said)) = (shown, once_left) {
                cx.update(|cx| {
                    let failure = Toast::failure("Not saved: ").quoted_title(&title);
                    toast(failure.detail(said), cx);
                });
            }
        })
        .detach();
    }

    /// The header no longer says that `what` is not saved: one more is.
    fn saved(&mut self, what: Unsaved) {
        self.unsaved.retain(|(unsaved, _)| *unsaved != what);
    }

    /// The bars of the passage `id`, as they are announced.
    fn bars_of(&self, id: &str, cx: &App) -> Option<events::Bars> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let mut passages = ready.passages.iter().flatten();
        let measures = &passages.find(|passage| passage.id() == id)?.measures;
        let names = ready.transport.read(cx).names();
        let last = measures.end.saturating_sub(1);
        Some(events::Bars::of(names, measures.start, last))
    }

    /// A step passed: in the piece's progress, and kept off the main thread. What it gives says that it
    /// is saved.
    fn keep_step(&mut self, passage: &str, step: u32, cx: &mut Context<Self>) -> Receiver<()> {
        self.progress.pass_step(passage, step);
        let passed = self.steps.entry((passage.to_owned(), step));
        passed.or_insert_with(progress::now_ms);
        self.keep_steps(cx)
    }

    /// Keeps the steps passed that are not saved yet, those that failed before included. What it gives
    /// says that they are.
    fn keep_steps(&mut self, cx: &mut Context<Self>) -> Receiver<()> {
        let (written, saved) = channel();
        let (Some((_, piece)), Some(store)) = (&self.opening.library, self.store.clone()) else {
            return saved;
        };
        if self.steps.is_empty() {
            return saved;
        }
        let (id, steps) = (piece.id.clone(), self.steps.clone());
        let number = self.next_save(Unsaved::Step);
        self.save(
            Unsaved::Step,
            move || {
                let passed = steps.iter().map(|(step, at)| (step, Some(*at)));
                let kept = store.pass_steps_at(&id, passed);
                if kept.is_ok() {
                    written.send(()).ok();
                }
                Some((number, kept.map(|()| steps)))
            },
            |this, kept| this.steps.retain(|step, _| !kept.contains_key(step)),
            cx,
        );
        saved
    }

    /// A run ended: added to the piece's progress, and kept off the main thread. What it did to
    /// the progress kept (a new best) is what its end says, once it is; none for a file that is not
    /// a piece of the library, which keeps nothing. What it gives says that it is saved.
    fn keep_run(
        &mut self,
        summary: &Summary,
        over: &sessions::Over,
        cx: &mut Context<Self>,
    ) -> Option<Receiver<()>> {
        self.outcome = None;
        self.runs += 1;
        let (_, piece) = self.opening.library.as_ref()?;
        let (written, saved) = channel();
        let id = piece.id.clone();
        let run = Run::of(summary, over.at);
        let how = over.how.clone();
        self.progress.add(run.clone());
        let Some(store) = self.store.clone() else {
            self.saved(Unsaved::Run);
            let said = "This run was not saved: Gamme found no home folder to keep it in.";
            self.unsaved.push((Unsaved::Run, said.into()));
            return Some(saved);
        };
        let ended = self.runs;
        let number = self.next_save(Unsaved::Run);
        self.save(
            Unsaved::Run,
            move || {
                let kept = store.record_played(&id, run, how.as_ref());
                if kept.is_ok() {
                    written.send(()).ok();
                }
                Some((number, kept))
            },
            move |this, outcome| {
                // Another may have ended while this one was written.
                if this.runs == ended {
                    this.outcome = Some(outcome);
                }
            },
            cx,
        );
        self.keep_steps(cx);
        Some(saved)
    }

    /// The hands played, the wait and the speed, kept with the piece, off the main thread: only the
    /// latest choice, whatever came between.
    fn keep_practice(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let number = self.next_save(Unsaved::Practice);
        let Some((library, piece)) = &mut self.opening.library else {
            return;
        };
        // What opens it again on this screen (its hands changed) starts with it too.
        piece.practice = Some(choice);
        let (library, id) = (library.clone(), piece.id.clone());
        library.give_practice(&id, choice);
        self.kept.wants(number);
        let kept = self.kept.clone();
        self.save(
            Unsaved::Practice,
            move || kept.write_given(|| library.keep_practice(&id)),
            |_, ()| {},
            cx,
        );
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        if ready.score.is_none() || view == self.view {
            return;
        }
        self.view = view;
        if let Some(score) = &ready.score {
            score.update(cx, |score, cx| {
                score.set_strip(view == View::Both, cx);
                score.reveal(cx);
            });
        }
        self.tell_aid(cx);
        cx.notify();
    }

    /// [`PlayScreen::give_hand`], once a step passed since the last tick is kept, which the ladder
    /// says in an event: the one made again starts from there.
    fn set_hand(&mut self, part: usize, hand: PartHand, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        if ready.timeline.hands().get(part) == Some(&hand) {
            return;
        }
        if let Some(rail) = ready.rail.clone() {
            rail.update(cx, |rail, cx| rail.catch_up(cx));
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| this.give_hand(part, hand, cx))
                .ok();
        });
    }

    /// Gives part `part` to `hand`, if it is another's: the piece is paused at the same place, on the
    /// same output, its ladder made again, and the choice kept with the piece. Nothing here waits
    /// for the disk nor for the sound.
    fn give_hand(&mut self, part: usize, hand: PartHand, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let mut hands = ready.timeline.hands();
        match hands.get_mut(part) {
            Some(slot) if *slot != hand => *slot = hand,
            _ => return,
        }
        let transport = ready.transport.clone();
        let (timeline, names) = transport.update(cx, |transport, cx| {
            transport.give_hands(&hands, cx);
            let timeline = transport.player().timeline.clone();
            (timeline, transport.names().to_vec())
        });
        let rail = self.make_rail(&ready.passages, &timeline, &names, cx);
        let rail_heard = Self::hear_rail(rail.as_ref(), &transport, cx);
        if let State::Ready(ready) = &mut self.state {
            ready.timeline = timeline;
            ready.rail = rail;
            ready._rail = rail_heard;
        }
        // Other notes are his: its tab takes the exercise up with them.
        self.leave_the_exercise();
        self.tell_hands(cx);
        self.plan_hands(cx);
        self.place_ladder(cx);
        if std::mem::take(&mut self.hands_unfit)
            && let State::Ready(Ready {
                score: Some(score), ..
            }) = &self.state
        {
            // What the panel said leaves its room to the score.
            score.update(cx, |score, cx| score.reveal(cx));
        }
        if let Some((library, piece)) = &self.opening.library {
            let (library, id) = (library.clone(), piece.id.clone());
            library.give_hands(&id, hands);
            let number = self.next_save(Unsaved::Hands);
            self.hands_kept.wants(number);
            let kept = self.hands_kept.clone();
            self.save(
                Unsaved::Hands,
                move || kept.write_given(|| library.keep_hands(&id)),
                |_, ()| {},
                cx,
            );
        }
        cx.notify();
    }

    /// Whether the header has it that the last time played is not saved.
    fn played_unsaved(&self) -> bool {
        self.unsaved
            .iter()
            .any(|(what, _)| *what == Unsaved::Played)
    }

    /// The first time the piece plays, the library hears of it, and what a crash left of the
    /// piece's metadata goes. Only another window in the way is said, since the player can close it,
    /// and then whatever keeps the next try from being written.
    fn mark_played(&mut self, cx: &mut Context<Self>) {
        let Some((library, piece)) = &self.opening.library else {
            return;
        };
        self.marked = true;
        let file = library.file(piece);
        let (library, id) = (library.clone(), piece.id.clone());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let number = self.next_save(Unsaved::Played);
        let again = self.played_unsaved();
        self.save(
            Unsaved::Played,
            move || {
                if let Some(folder) = file.parent() {
                    config::remove_abandoned(folder, config::writer_of_metadata);
                }
                let marked = library.mark_played(&id, now);
                if let Err(error) = &marked
                    && error.kind() != io::ErrorKind::TimedOut
                    && !again
                {
                    eprintln!("gamme: the piece was not marked played: {error}");
                    return None;
                }
                Some((number, marked))
            },
            |_, ()| {},
            cx,
        );
    }

    /// Keeps the run that ended or the step passed since the transport's last tick, or the notes
    /// whose last was just found, before this screen goes.
    fn look_at_the_end(&mut self, cx: &mut Context<Self>) {
        self.end_if_all_found(cx);
        if let State::Ready(ready) = &self.state {
            ready.transport.update(cx, Transport::leave);
        }
        self.tell_rail(cx);
    }

    /// The saves of this piece not written yet, those of a screen it was open on before too: each closes
    /// once it is, whatever came of it. A file out of the library has none.
    pub fn saving(&self, cx: &App) -> Vec<async_channel::Receiver<()>> {
        let (Some((_, piece)), Some(saves)) =
            (&self.opening.library, cx.try_global::<OnTheirWay>())
        else {
            return Vec::new();
        };
        let own = saves.0.iter().filter(|(of, _, _)| *of == piece.id);
        own.map(|(_, _, over)| over.clone())
            .filter(|over| !over.is_closed())
            .collect()
    }

    /// Asks for the way back, what just ended kept first: the window drops this screen as it
    /// hears it.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.look_at_the_end(cx);
        cx.emit(Back);
    }

    /// Asks for another page, to come back from: the piece is paused meanwhile, as he left it.
    fn go_to(&mut self, page: Open, cx: &mut Context<Self>) {
        self.with_transport(Transport::pause, cx);
        self.away = true;
        cx.emit(page);
    }

    /// Back from that page, which may have changed the settings: what it changed last may not be written
    /// yet. The piece is there meanwhile.
    pub fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resume(window, cx);
        let kept = settings::kept(cx);
        cx.spawn(async move |this, cx| {
            let (kept, _) = kept.await;
            this.update(cx, |this, cx| this.take_settings(kept, cx))
                .ok();
        })
        .detach();
    }

    /// The piano and the keyboard are his again: the settings' calibration takes the piano for itself.
    fn resume(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.away = false;
        self.back_at = Some(Instant::now());
        self.played_since = false;
        if let Some(warming) = &mut self.warming
            && !warming.warm.held()
        {
            // The time he was away is not the note's.
            warming.warm.hold(true, Instant::now());
        }
        self._attached = self.midi_in.attach(self.struck.clone());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Notes that the piece plays, once he is back.
    fn see_playing(&mut self, cx: &App) {
        if let State::Ready(ready) = &self.state
            && self.back_at.is_some()
            && ready.transport.read(cx).player().wants_to_play()
        {
            self.played_since = true;
        }
    }

    /// The names of the notes change where they are; what the piece's player and its judge were made
    /// with has it opened again, but not under a run he started since he is back: the next way back, or
    /// the next opening, does it then.
    fn take_settings(&mut self, mut settings: Settings, cx: &mut Context<Self>) {
        // Away again already: they are read anew on the way back.
        if self.away {
            return;
        }
        let by = |settings: &Settings| {
            let (piano, output) = (settings.piano.clone(), settings.midi_out.clone());
            (piano, output, settings.touch, settings.latency_ms)
        };
        self.see_playing(cx);
        let mut anew = by(&self.settings) != by(&settings);
        if anew && self.played_since {
            // Still told apart from the new ones by the next way back.
            let used = &self.settings;
            settings.piano.clone_from(&used.piano);
            settings.midi_out.clone_from(&used.midi_out);
            settings.touch = used.touch;
            settings.latency_ms = used.latency_ms;
            anew = false;
        }
        self.settings = settings;
        cx.notify();
        let State::Ready(ready) = &self.state else {
            return;
        };
        if !anew {
            return;
        }
        let guided = self.laddered(cx);
        let practice = ready.transport.read(cx).practice();
        // An exercise does not outlive the run it is of: what he had chosen before it is back.
        let (free, at) = match practice.before() {
            Some(before) => {
                let free = Free {
                    choice: before.choice,
                    heard: before.heard,
                    looped: before.repeat.as_ref().and_then(|it| it.passages.alone()),
                    plays: false,
                };
                self.opening.repeat = before.repeat;
                (free, 0.)
            }
            None => {
                let free = Free {
                    choice: practice.choice(),
                    heard: practice.heard(),
                    looped: practice.repeat().and_then(|it| it.passages.alone()),
                    plays: false,
                };
                self.opening.repeat = practice.repeat().cloned();
                (free, ready.clock.position_ms())
            }
        };
        // What ended is kept first, as when he leaves.
        self.look_at_the_end(cx);
        self.opening.play = false;
        self.opening.at = if guided { 0. } else { at };
        self.opening.view = self.view;
        self.opening.way = None;
        self.opening.again = (!guided).then_some(free);
        self.opening.notes = self.warming.as_ref().map(Warming::asked);
        cx.emit(Open::Again);
    }

    /// What it was opened with, to be opened again.
    pub fn opening(&self) -> Opening {
        self.opening.clone()
    }

    #[cfg(test)]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whether it goes back to the piece's page rather than home.
    pub fn set_from_page(&mut self, from_page: bool) {
        self.from_page = from_page;
    }

    /// The way back's name, and where it goes.
    fn back_words(&self, cx: &App) -> (&'static str, &'static str) {
        match self.from_page {
            _ if self.exercising(cx) => ("Your results", "Back to the end of the piece"),
            true => ("The piece", "Back to the page of the piece"),
            false => ("Home", "Back to the home page"),
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            match () {
                () if self.warming.is_some() => self.leave_notes(cx),
                () if self.end_main(cx).is_some() => self.leave(cx),
                () if self.panel.is_some() || self.hands_open => self.close(cx),
                // No bar chosen: he gives it up.
                () if self.choosing => self.stop_repeating(cx),
                () => self.go_back(cx),
            }
            return;
        }
        let State::Ready(ready) = &self.state else {
            return;
        };
        if let Some(main) = self.end_main(cx) {
            // Held down as the piece ends, it asks for nothing.
            if key == "space" && !event.is_held {
                self.on_end(main, cx);
            }
            return;
        }
        // The pause between two steps takes Space alone: what is under it does not move.
        if self.warming.is_none() && self.pausing(cx) && key != "space" {
            return;
        }
        let transport = ready.transport.clone();
        let score = ready.score.clone();
        let held = &event.keystroke.modifiers;
        let chorded = held.control || held.alt || held.platform;
        if let Some(warming) = &self.warming {
            if key != "space" {
                if let Some(score) = score {
                    score.update(cx, |score, cx| score.zoom_key(key, cx));
                }
            } else if !event.is_held {
                // The main button, where there is one: held down, it would go through the notes.
                if warming.warm.over() {
                    self.on_notes(Want::Play, cx);
                } else if notes_view::is_shown(self.notes_now(warming, cx)) {
                    self.on_notes(Want::Next, cx);
                }
            }
            return;
        }
        match key {
            "space" => self.play_or_pause(cx),
            "left" | "right" => {
                // An exercise is held in its bars, as a step of the guide is.
                let held = self.prepared(cx).map(|given| given.set.measures);
                transport.update(cx, |transport, cx| {
                    let player = transport.player();
                    let at = player.clock.measure(&player.timeline);
                    match (key, held) {
                        ("left", Some((first, _))) if at <= first => {
                            player.seek_measure(first);
                        }
                        ("right", Some((_, last))) if at >= last => {}
                        ("left", _) => transport.previous_measure(cx),
                        _ => transport.next_measure(cx),
                    }
                    cx.notify();
                });
            }
            // A letter with Ctrl, Alt or Super is another shortcut's (the desktop's), not ours.
            "v" if !chorded => self.set_view(self.view.next(), cx),
            "n" if !chorded => self.bring_back(window, cx),
            // The ladder leads them, or the exercise.
            "h" | "w" | "a" | "b" | "l" if self.laddered(cx) || self.exercising(cx) => {}
            "l" if !chorded => self.stop_repeating(cx),
            "h" | "w" | "a" | "b" if !chorded => transport.update(cx, |transport, cx| match key {
                "h" => {
                    let next = transport.practice().choice().playing.next();
                    transport.set_playing(next, cx);
                }
                "w" => {
                    let wait = !transport.practice().choice().wait;
                    transport.set_wait(wait, cx);
                }
                "a" => transport.set_a(cx),
                _ => transport.set_b(cx),
            }),
            _ => {
                // The score zooms only where it is shown.
                let shown = score.filter(|_| self.view != View::Falling);
                if let Some(score) = shown {
                    score.update(cx, |score, cx| score.zoom_key(key, cx));
                }
            }
        }
    }

    // ---- What the controls ask.

    /// What the controls call.
    fn asked(cx: &Context<Self>) -> OnAct {
        let this = cx.entity().downgrade();
        Rc::new(move |act, window, cx| {
            this.update(cx, |this, cx| this.act(act, window, cx)).ok();
        })
    }

    fn act(&mut self, act: Act, _: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Back => self.go_back(cx),
            Act::Guide => self.be_guided(cx),
            Act::Exercise => self.take_up_the_exercise(cx),
            // The same: he repeats them until he stops.
            Act::Choose if self.prepared(cx).is_some() => {
                self.close(cx);
                self.leave_the_exercise();
                self.with_transport(|transport, cx| transport.set_goal(Goal::NoEnd, cx), cx);
            }
            // The bars stay: they are his from now on.
            Act::Choose if self.exercising(cx) => {
                self.close(cx);
                self.with_transport(Transport::take_over, cx);
            }
            Act::Choose => self.out_of_the_guide(|_, _| {}, cx),
            Act::Open(panel) if self.panel == Some(panel) => self.close(cx),
            Act::Open(panel) => self.open(panel, cx),
            Act::Close => self.close(cx),
            Act::StopRepeating => self.stop_repeating(cx),
            Act::Repeat(edit) => self.edit_repeat(edit, cx),
            Act::Piano => self.go_to(Open::Piano, cx),
            Act::Connect => self.go_to(Open::Connect, cx),
            Act::Play => self.press_play(cx),
            Act::Hands(playing) => self.out_of_the_guide(
                move |this, cx| this.with_transport(|t, cx| t.set_playing(playing, cx), cx),
                cx,
            ),
            // Its own speed is what a step teaches: another one is his own choice.
            Act::Speed(speed) => self.out_of_the_guide(
                move |this, cx| this.with_transport(|t, cx| t.set_speed(speed, cx), cx),
                cx,
            ),
        }
        cx.notify();
    }

    fn with_transport(
        &self,
        what: impl FnOnce(&mut Transport, &mut Context<Transport>),
        cx: &mut Context<Self>,
    ) {
        if let State::Ready(ready) = &self.state {
            ready.transport.clone().update(cx, what);
        }
    }

    /// Whether what he repeats is open to be changed.
    fn editing(&self) -> bool {
        let edits = |panel| matches!(panel, Panel::Bars | Panel::Rounds | Panel::Passage(_));
        self.panel.is_some_and(edits)
    }

    /// Opens `panel` over the piece, in the place of what was. The music stops while what he repeats is
    /// changed there.
    fn open(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.panel.is_some() {
            self.close(cx);
        }
        self.panel = Some(panel);
        (self.look, self.changed) = (None, false);
        let State::Ready(ready) = &self.state else {
            return;
        };
        if !self.editing() {
            return;
        }
        let transport = ready.transport.clone();
        transport.update(cx, |transport, cx| {
            if transport.player().wants_to_play() {
                self.held_up = true;
                transport.pause(cx);
            }
            let Panel::Passage(at) = panel else {
                return;
            };
            // Its music is shown, whatever was played.
            let passages = transport.practice().spans();
            let first = passages.as_slice().get(at).map(|&(first, _)| first);
            if let Some(first) = first.filter(|_| transport.passage_now() != Some(at)) {
                transport.stand_at(first, cx);
            }
        });
        cx.notify();
    }

    /// Closes what is open over the piece. The music goes on where it was stopped for it, from the start of
    /// the passage changed.
    fn close(&mut self, cx: &mut Context<Self>) {
        let panel = self.panel.take();
        let plays = std::mem::take(&mut self.held_up);
        let changed = std::mem::take(&mut self.changed);
        self.with_transport(
            |transport, cx| {
                let repeat = transport.practice().repeat().cloned();
                let passages = repeat.as_ref().map_or(&[][..], |it| it.passages.as_slice());
                let empty = passages.is_empty();
                if let Some(Panel::Passage(at)) = panel
                    && changed
                    && let Some(&(first, _)) = passages.get(at)
                {
                    transport.edit(repeat, Some(first), cx);
                }
                if plays && !empty && !transport.player().wants_to_play() {
                    transport.toggle(cx);
                }
            },
            cx,
        );
        self.show_hands(false, cx);
        if let State::Ready(Ready {
            rail: Some(rail), ..
        }) = &self.state
        {
            rail.update(cx, |rail, cx| rail.look(None, cx));
        }
        cx.notify();
    }

    /// Whether the bars repeated are an exercise he was given: he is guided, though the ladder does not
    /// lead.
    fn exercising(&self, cx: &App) -> bool {
        match &self.state {
            State::Ready(ready) => ready.transport.read(cx).practice().exercising(),
            _ => false,
        }
    }

    /// The exercise the piece was opened for, while he is in it. Once he changed what it sets, what he
    /// plays is his own, the same settings again too: only its tab takes him back, its rounds then counted
    /// from nothing, so that all three are of the exercise. Without a piano, nothing can be done of it.
    fn prepared(&self, cx: &App) -> Option<&Given> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let keyboard = ready.transport.read(cx).practice().keyboard();
        self.given(cx).filter(|_| keyboard)
    }

    /// [`prepared`](Self::prepared), a piano there or not: once it is done, its page stays when the piano
    /// goes.
    fn given(&self, cx: &App) -> Option<&Given> {
        let given = self.opening.exercise.as_deref().filter(|it| it.is_on)?;
        self.is_set(given, cx).then_some(given)
    }

    /// Whether what is played is what `given` sets: its bars, its hand, its speed and its wait, until 3
    /// times in a row without a mistake.
    fn is_set(&self, given: &Given, cx: &App) -> bool {
        let State::Ready(ready) = &self.state else {
            return false;
        };
        let practice = ready.transport.read(cx).practice();
        !self.laddered(cx)
            && practice.choice() == given.set.choice()
            && practice.repeat() == Some(&given.set.repeat())
    }

    /// He is out of the exercise, until its tab takes him back.
    fn leave_the_exercise(&mut self) {
        if let Some(given) = &mut self.opening.exercise {
            given.is_on = false;
        }
    }

    /// Whether the bars of the exercise are what goes round, however he plays them: the hands, the wait and
    /// the speed are then not his choice for the piece.
    fn is_on_its_bars(&self, cx: &App) -> bool {
        let (Some(given), State::Ready(ready)) = (&self.opening.exercise, &self.state) else {
            return false;
        };
        let repeat = ready.transport.read(cx).practice().repeat();
        repeat.is_some_and(|repeat| repeat.passages == given.set.repeat().passages)
    }

    /// Back to the exercise he was given, whatever he plays: all of it as it was prepared, from its first
    /// bar. The guide keeps its place.
    fn take_up_the_exercise(&mut self, cx: &mut Context<Self>) {
        if self.prepared(cx).is_some() {
            self.close(cx);
            return;
        }
        let (Some(given), State::Ready(ready)) = (&self.opening.exercise, &self.state) else {
            return;
        };
        let (set, id, hand) = (given.set, given.exercise.id.clone(), given.exercise.hand());
        // The parts may have been given to other hands since.
        let bars = set.measures.0..=set.measures.1;
        let has_notes = ready.timeline.notes().iter().any(|note| {
            bars.contains(&(note.measure as usize)) && warm_up::plays(set.playing, note.hand)
        });
        if !has_notes {
            let words = format!("{hand}: nothing to play in the bars of the exercise any more.");
            self.say(words, None, cx);
            return;
        }
        // Only listened to so far, it starts now.
        if let Some(offers) = offers::current(cx) {
            let kept = offers.read(cx).kept();
            if kept.iter().any(|it| it.id == id && it.started.is_none()) {
                let change = Change::Started(exercises::now());
                offers.update(cx, |offers, cx| offers.mark(&id, change, cx));
            }
        }
        (self.held_up, self.message) = (false, None);
        self.out_of_the_guide(
            move |this, cx| {
                this.with_transport(
                    |transport, cx| {
                        transport.set_playing(set.playing, cx);
                        transport.set_wait(set.wait, cx);
                        transport.set_speed(set.speed, cx);
                        transport.edit(Some(set.repeat()), Some(set.measures.0), cx);
                        // As when it is opened: nothing sounds before the first key.
                        if set.wait && !transport.player().wants_to_play() {
                            transport.toggle(cx);
                        }
                    },
                    cx,
                );
                if let Some(given) = &mut this.opening.exercise {
                    given.is_on = true;
                }
                this.music.framed.clear();
                this.tell_music(cx);
            },
            cx,
        );
    }

    /// What became of the exercise is kept as it is played: that it is done, once, and the sessions its
    /// notes are in. He is out of it once what it sets was changed.
    fn tell_exercise(&mut self, cx: &mut Context<Self>) {
        let given = self.opening.exercise.as_ref();
        if given.is_some_and(|given| given.is_on && !self.is_set(given, cx)) {
            self.leave_the_exercise();
        }
        let learned = self.learned(cx);
        let is_over = learned && !self.was_learned;
        self.was_learned = learned;
        let Some(given) = self.prepared(cx) else {
            return;
        };
        let id = given.exercise.id.clone();
        let offers = offers::current(cx);
        let kept = offers.as_ref().map(|offers| offers.read(cx).kept());
        let kept = kept.unwrap_or_default();
        if is_over {
            let is_offered =
                |it: &Exercise| kept.iter().any(|of| of.id == it.id && of.is_offered());
            let mut others = given.others.iter();
            let then = others.find(|(it, _)| is_offered(it)).cloned();
            let is_first = kept.iter().any(|it| it.id == id && it.finished.is_none());
            self.then = then;
            let library = self.opening.library.as_ref().map(|(library, _)| library);
            let bars = self.then.as_ref().zip(library);
            let bars = bars.map(|((exercise, piece), library)| (exercise, piece, library));
            self.then_bars.update(cx, |view, cx| view.show(bars, cx));
            if let Some(offers) = offers.as_ref().filter(|_| is_first) {
                let change = Change::Finished(exercises::now());
                offers.update(cx, |offers, cx| offers.mark(&id, change, cx));
            }
        }
        let (State::Ready(ready), Some(offers)) = (&self.state, offers) else {
            return;
        };
        // There is none before something is played, and it may be another after a long pause.
        let transport = ready.transport.read(cx);
        let judged = transport.judged().map_or(0, |(_, said, _)| said.len());
        let before = std::mem::replace(&mut self.judged, judged);
        let asked = self.session_asked;
        if judged > 0
            && judged != before
            && asked.is_none_or(|asked| asked.elapsed() >= ASKED_AGAIN)
            && let Some(session) = transport.session()
        {
            offers.read(cx).played_in(&id, session);
            self.session_asked = Some(Instant::now());
        }
    }

    /// The way back: out of an exercise, to the end it was started from; from the end of a repeat of his, to
    /// its bars; else out of the piece.
    fn go_back(&mut self, cx: &mut Context<Self>) {
        match self.exercising(cx) {
            false if self.learned(cx) => self.on_passed(OnPassed::Stop, cx),
            true => {
                self.close(cx);
                self.with_transport(Transport::leave_exercise, cx);
            }
            false => self.leave(cx),
        }
    }

    /// Back in the guide, where it was left; an exercise is guided already.
    fn be_guided(&mut self, cx: &mut Context<Self>) {
        let laddered = self.laddered(cx) || self.exercising(cx);
        if !laddered {
            (self.held_up, self.message) = (false, None);
        }
        self.close(cx);
        if let State::Ready(Ready {
            rail: Some(rail), ..
        }) = &self.state
            && !laddered
        {
            let start = rail.clone().update(cx, |rail, cx| {
                rail.come_back(cx);
                rail.start()
            });
            self.with_transport(|transport, cx| transport.stand_at(start, cx), cx);
        }
    }

    /// Does `then` once the guide is left, if it leads: it says so in an event, heard first.
    fn out_of_the_guide(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.close(cx);
        if !self.laddered(cx) {
            then(self, cx);
            return;
        }
        // The guide put the music at its part, and played nothing: his piece starts at its start.
        let mut unplayed = false;
        if let State::Ready(ready) = &self.state
            && let Some(rail) = ready.rail.clone()
        {
            let there = (ready.clock.position_ms() - self.part_start(ready, cx)).abs() < 1.;
            unplayed = there && rail.read(cx).coach().mode() == Mode::Opening;
            rail.update(cx, |rail, cx| rail.leave(cx));
        }
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                this.with_transport(
                    |transport, cx| {
                        // His own loop has its own start.
                        if unplayed && transport.practice().spans().is_empty() {
                            transport.stand_at(0, cx);
                        }
                    },
                    cx,
                );
                then(this, cx);
                cx.notify();
            })
            .ok();
        });
    }

    /// The play button: at a step that waits, it plays the part for him to hear; elsewhere it does
    /// what Space does.
    fn press_play(&mut self, cx: &mut Context<Self>) {
        if self.hears_first(cx)
            && let State::Ready(Ready {
                rail: Some(rail), ..
            }) = &self.state
        {
            rail.clone().update(cx, |rail, cx| rail.hear_first(cx));
            return;
        }
        self.play_or_pause(cx);
    }

    /// Whether the play button offers to hear the step first: it waits for him, on a piano.
    fn hears_first(&self, cx: &App) -> bool {
        let State::Ready(ready) = &self.state else {
            return false;
        };
        let practice = ready.transport.read(cx).practice();
        self.step(cx).is_some_and(|step| STEPS[step].wait)
            && !practice.played_for_him()
            && !self.resting(cx)
    }

    /// These bars again and again, until he stops them.
    fn repeat(&mut self, bars: (usize, usize), cx: &mut Context<Self>) {
        self.with_transport(|transport, cx| transport.repeat(bars, cx), cx);
        // The score took its frame away as the bars were let go.
        self.music.framed.clear();
        self.tell_music(cx);
    }

    /// What he repeats is given up: the whole piece is back, and the repeat offered again for a moment. An
    /// exercise is left for the end it came from.
    fn stop_repeating(&mut self, cx: &mut Context<Self>) {
        (self.panel, self.held_up, self.changed) = (None, false, false);
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.clone();
        let library = self.opening.library.as_ref();
        let his = library.and_then(|(_, piece)| piece.practice);
        let his = his.filter(|_| self.is_on_its_bars(cx));
        let stopped = transport.update(cx, Transport::stop_repeating);
        if let Some(repeat) = stopped {
            // The hands, the wait and the speed of an exercise go with its bars.
            if let Some(his) = his {
                transport.update(cx, |transport, cx| {
                    transport.set_playing(his.playing, cx);
                    transport.set_wait(his.wait, cx);
                    transport.set_speed(his.speed, cx);
                });
            }
            let bars = repeat.passages.words(transport.read(cx).names());
            let offer = format!("Repeat {bars} again");
            self.say("The whole piece is back.", Some((offer, repeat)), cx);
        }
        cx.notify();
    }

    /// Says `words` over the notes for a moment, and offers another repeat.
    fn say(
        &mut self,
        words: impl Into<SharedString>,
        offer: Option<(String, Repeat)>,
        cx: &mut Context<Self>,
    ) {
        self.messages += 1;
        let number = self.messages;
        self.message = Some(Said {
            words: words.into(),
            offer: offer.map(|(words, repeat)| (words.into(), repeat)),
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MESSAGE_SHOWN).await;
            this.update(cx, |this, cx| {
                if this.messages == number {
                    this.message = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// What he repeats is changed, at once.
    fn edit_repeat(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let transport = ready.transport.clone();
        let bars = ready.timeline.measure_count();
        let repeat = transport.read(cx).practice().repeat().cloned();
        let change = |repeat: Repeat, from: Option<usize>, cx: &mut Context<Self>| {
            transport.update(cx, |transport, cx| transport.edit(Some(repeat), from, cx));
        };
        match (edit, repeat) {
            (Edit::Choose, _) => {
                self.message = None;
                transport.update(cx, Transport::choose_bars);
                self.open(Panel::Bars, cx);
            }
            (Edit::Again, _) => {
                if let Some((_, repeat)) = self.message.take().and_then(|said| said.offer) {
                    change(repeat, None, cx);
                }
            }
            (Edit::Look(bar), _) => self.look = Some(bar),
            (_, None) => {}
            (Edit::TakeOut(at), Some(before)) => {
                let Some(&gone) = before.passages.as_slice().get(at) else {
                    return;
                };
                let left = Repeat {
                    passages: before.passages.without(at),
                    ..before
                };
                let gone = Passages::of([gone]).words(transport.read(cx).names());
                let said = format!("{} taken out.", run_end::capitalised(&gone));
                // The passage was changed: what is left goes on from where it is.
                self.changed = false;
                change(left, None, cx);
                if self.panel.is_some() {
                    self.close(cx);
                }
                self.say(said, Some(("Put it back".to_owned(), before)), cx);
            }
            (Edit::Move(at, edge, later), Some(before)) => {
                let Some((passages, at)) = before.passages.moved(at, edge, later, bars) else {
                    return;
                };
                let (first, last) = passages.as_slice()[at];
                let shown = match edge {
                    Edge::From => first,
                    Edge::To => last,
                };
                (self.panel, self.changed) = (Some(Panel::Passage(at)), true);
                change(Repeat { passages, ..before }, Some(shown), cx);
            }
            (Edit::Bar(bar), Some(before)) => {
                self.look = Some(bar);
                // Past the most there can be, the grid says why.
                if let Some(passages) = before.passages.toggled(bar) {
                    change(Repeat { passages, ..before }, None, cx);
                }
            }
            (Edit::Until(goal), Some(_)) => {
                if let Goal::Rounds(count) = goal {
                    self.rounds = count;
                }
                transport.update(cx, |transport, cx| transport.set_goal(goal, cx));
            }
        }
        cx.notify();
    }

    /// The hands of the parts are shown, to be changed, or no more.
    fn show_hands(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.hands_open == shown {
            return;
        }
        self.hands_open = shown;
        let whole_under = shown.then_some(LOW);
        // The score has another height: the cursor may be out of it.
        if let State::Ready(Ready {
            score: Some(score), ..
        }) = &self.state
        {
            score.update(cx, |score, cx| {
                score.set_whole_under(whole_under, cx);
                score.reveal(cx);
            });
        }
        cx.notify();
    }

    /// A line of "More".
    fn on_more(&mut self, what: More, window: &Window, cx: &mut Context<Self>) {
        let stays = matches!(
            what,
            More::Wait | More::BringBack | More::Show(_) | More::Effects | More::Hands
        );
        if !stays {
            self.panel = None;
        }
        match what {
            More::Wait => self.with_transport(
                |transport, cx| {
                    let wait = !transport.practice().choice().wait;
                    transport.set_wait(wait, cx);
                },
                cx,
            ),
            More::Repeat => self.edit_repeat(Edit::Choose, cx),
            More::Rework => self.with_transport(Transport::rework, cx),
            More::LearnNotes => self.learn_notes(cx),
            More::BringBack => self.bring_back(window, cx),
            More::MixedUp => self.show_hands(true, cx),
            More::Effects => {
                let on = !effects::current(cx).on();
                settings::keep_effects(self.config.clone(), on, cx);
            }
            More::Hands => {
                self.settings.hands = !self.settings.hands;
                settings::keep_hands(self.config.clone(), self.settings.hands, cx);
            }
            More::Help => self.go_to(Open::Help, cx),
            More::Show(at) => self.set_view(View::ALL[at], cx),
        }
        cx.notify();
    }

    fn on_steps(&mut self, what: OnSteps, cx: &mut Context<Self>) {
        let State::Ready(Ready {
            rail: Some(rail), ..
        }) = &self.state
        else {
            return;
        };
        let rail = rail.clone();
        match what {
            OnSteps::Close => self.close(cx),
            OnSteps::Look(passage) => rail.update(cx, |rail, cx| rail.look(Some(passage), cx)),
            OnSteps::Play(step) => {
                self.panel = None;
                rail.update(cx, |rail, cx| rail.practise(step, cx));
            }
        }
        cx.notify();
    }

    /// What the page of the end asks.
    fn on_end(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Practise => self.with_transport(Transport::rework, cx),
            Do::Again => self.with_transport(Transport::play_again, cx),
            Do::AtSpeed(speed) => self.with_transport(|t, cx| t.play_again_at(speed, cx), cx),
            Do::Hear(hands) => self.with_transport(|t, cx| t.play_again_with(hands, cx), cx),
            Do::Finish => self.leave(cx),
            Do::Piano => self.go_to(Open::Piano, cx),
            Do::Connect => self.go_to(Open::Connect, cx),
        }
        cx.notify();
    }

    fn on_passed(&mut self, what: OnPassed, cx: &mut Context<Self>) {
        if self.exercising(cx) {
            match what {
                OnPassed::GoOn => self.with_transport(Transport::play_again, cx),
                OnPassed::Again => self.with_transport(Transport::exercise_again, cx),
                OnPassed::Stop => self.go_back(cx),
            }
            cx.notify();
            return;
        }
        if self.learned(cx) && self.given(cx).is_some() {
            match what {
                OnPassed::GoOn => self.go_on_from_the_exercise(cx),
                OnPassed::Again => self.with_transport(Transport::exercise_again, cx),
                OnPassed::Stop => self.leave(cx),
            }
            cx.notify();
            return;
        }
        if self.learned(cx) {
            // A repeat of his is over.
            match what {
                OnPassed::GoOn => self.with_transport(Transport::play_again, cx),
                OnPassed::Again => self.with_transport(Transport::exercise_again, cx),
                OnPassed::Stop => self.with_transport(
                    |transport, cx| {
                        let repeat = transport.practice().repeat().cloned();
                        transport.edit(repeat, None, cx);
                    },
                    cx,
                ),
            }
            cx.notify();
            return;
        }
        let State::Ready(Ready {
            rail: Some(rail), ..
        }) = &self.state
        else {
            return;
        };
        let rail = rail.clone();
        match what {
            OnPassed::GoOn => self.play_or_pause(cx),
            OnPassed::Again => rail.update(cx, |rail, cx| rail.play_again(cx)),
            OnPassed::Stop => self.leave(cx),
        }
    }

    /// The next exercise, or the piece he had stopped in. What just ended is kept first, as when he leaves.
    fn go_on_from_the_exercise(&mut self, cx: &mut Context<Self>) {
        let instead = self.opening.exercise.as_ref();
        let instead = instead.and_then(|given| given.instead.as_ref());
        let then = match (&self.then, instead) {
            (Some(next), _) => Then::Exercise(Box::new(next.clone())),
            (None, Some(instead)) => Then::CarryOn(Box::new(instead.piece.clone())),
            (None, None) => Then::Choose,
        };
        self.look_at_the_end(cx);
        cx.emit(then);
    }

    // ---- What is shown.

    /// The notes of `playing` struck together from `from` on, the lowest first, as they are named.
    fn asked_from(
        &self,
        ready: &Ready,
        playing: Playing,
        from: f64,
        cx: &App,
    ) -> (f64, Vec<Press>) {
        let notes = ready.timeline.notes();
        let first = notes.partition_point(|note| note.on_ms < from - SLACK_MS);
        let mut his = (first..)
            .zip(&notes[first..])
            .filter(|(_, note)| warm_up::plays(playing, note.hand))
            .peekable();
        let Some(on_ms) = his.peek().map(|(_, note)| note.on_ms) else {
            return (from, Vec::new());
        };
        let score = ready.score.as_ref().map(|score| score.read(cx).score());
        let names = self.settings.note_names;
        let mut keys: Vec<Press> = his
            .take_while(|(_, note)| note.on_ms - on_ms <= TOGETHER_MS)
            .map(|(index, note)| {
                // As it is written, where there is a score.
                let written = score
                    .and_then(|score| score.reading(ready.timeline.element(note)?))
                    .and_then(|written| Pitch::of(written.letter, written.alter, note.key));
                Press {
                    name: match written {
                        Some(pitch) => pitch.name(names),
                        None => spelling::key_name(note.key, names),
                    },
                    key: note.key,
                    hand: note.hand,
                    finger: match self.fingering() {
                        Some(plan) => plan.fingering().finger(index).map(|it| it.number()),
                        None => ready.timeline.finger(note),
                    },
                }
            })
            .collect();
        keys.sort_by_key(|press| press.key);
        keys.dedup_by_key(|press| press.key);
        (on_ms, keys)
    }

    /// The plan of the hands, while they are shown: the fingers it suggests are said too.
    fn fingering(&self) -> Option<&Plan> {
        self.hands
            .plan()
            .filter(|_| self.settings.hands)
            .map(|plan| &**plan)
    }

    /// The keys to press now, and when they are in the piece: the chord the clock owes, or the first
    /// of the step that waits to start.
    fn keys_now(&self, ready: &Ready, cx: &App) -> (f64, Vec<Press>) {
        let player = ready.transport.read(cx).player();
        let playing = self.hands_now(ready, cx);
        // Before a step starts, what the clock waits for is his own choice, not the guide's.
        let practice = ready.transport.read(cx).practice();
        if (practice.led().is_some() || !self.laddered(cx))
            && let Some(owed) = player.clock.owed_at(Instant::now())
            && let Some(chord) = player.chords.get(owed.wait, owed.index)
        {
            return self.asked_from(ready, playing, chord.on_ms, cx);
        }
        self.asked_from(ready, playing, self.part_start(ready, cx), cx)
    }

    /// Where the guide's part starts, or the exercise, in ms; 0 out of them.
    fn part_start(&self, ready: &Ready, cx: &App) -> f64 {
        if let Some(given) = self.prepared(cx) {
            let start = ready.timeline.measure_start_ms(given.set.measures.0);
            return start.unwrap_or(0.);
        }
        let Some(rail) = ready.rail.as_ref().map(|rail| rail.read(cx)) else {
            return 0.;
        };
        let ladder = rail.coach().ladder();
        let first = ladder.climbs()[ladder.practised().0].measures.start;
        ready.timeline.measure_start_ms(first).unwrap_or(0.)
    }

    /// What the sentence is made from, and the wrong key struck last while it is said.
    fn now(&self, ready: &Ready, window: &Window, cx: &App) -> (Now, Option<u8>) {
        let transport = ready.transport.read(cx);
        let practice = transport.practice();
        let clock = &transport.player().clock;
        let judged = transport.judged();
        let said = judged.map_or(&[][..], |(_, said, _)| said);
        let step = self.step(cx);
        let waits = match step {
            Some(step) => STEPS[step].wait,
            None => practice.choice().wait && practice.can_wait(),
        };
        let asks = waits && !practice.played_for_him();
        let (at, keys) = match asks {
            true => self.keys_now(ready, cx),
            false => (0., Vec::new()),
        };
        let wrong = match asks {
            // Until a right one is struck.
            true => said
                .last()
                .filter(|last| last.grade == Grade::Wrong)
                .map(|last| last.key),
            false => self
                .wrong
                .filter(|(_, since)| since.elapsed() < WRONG_SHOWN)
                .map(|(key, _)| key),
        };
        let guided = ready.rail.as_ref().zip(step).map(|(rail, step)| {
            let rail = rail.read(cx);
            let coach = rail.coach();
            let (first, _) =
                self.asked_from(ready, STEPS[step].playing, self.part_start(ready, cx), cx);
            // A mistake was made in the time before, and the part starts again.
            let after = matches!(coach.said(), Some(Came::Fault { .. })) && coach.lost() == 0;
            Guided {
                waits,
                // Only where he sees them fade.
                fades: self.offers_back(ready, window, cx),
                whole: rail.whole_next(),
                first: self.progress.ladder.is_empty() && said.is_empty() && step == 0,
                again: (after && (at - first).abs() < 1.).then(|| rail.first_bar()),
                fault: rail.fault().filter(|_| !waits),
                exercise: false,
            }
        });
        let fault = transport.rounds().and_then(|rounds| {
            let (grade, measure) = rounds.fault?;
            Some(rail::fault_words(
                grade,
                measure as usize,
                transport.names(),
            ))
        });
        // An exercise is said as a step of the guide is.
        let guided = guided.or_else(|| {
            self.prepared(cx).map(|_| Guided {
                waits,
                exercise: true,
                fault: fault.clone().filter(|_| !waits),
                ..Guided::default()
            })
        });
        let plays = transport.player().wants_to_play();
        let has = |hand| ready.timeline.notes().iter().any(|note| note.hand == hand);
        let (came, going) = match asks {
            true => self.moves_now(ready, at, cx),
            false => (None, None),
        };
        let now = Now {
            piano: practice.keyboard(),
            playing: self.hands_now(ready, cx),
            guided,
            plays,
            hearing: practice.hearing(),
            alone: step.is_none() && practice.heard().is_some(),
            keys,
            wrong: wrong.map(|key| spelling::key_name(key, self.settings.note_names)),
            repeating: self.repeating(transport),
            missed_most: practice.exercising(),
            tries: practice.exercising() || practice.goal() == Some(Goal::Clean),
            fault,
            waits,
            ready: step.is_none() && !plays && clock.position_ms() < 1.,
            two_hands: has(Hand::Right) && has(Hand::Left),
            put: self.put_now(),
            came,
            going,
        };
        (now, wrong)
    }

    /// Where to put the hands laid on the keys at this frame, before anything is played.
    fn put_now(&self) -> Vec<Put> {
        let names = self.settings.note_names;
        let laid = self.hands_over.iter().flat_map(|over| &over.laid);
        let put = laid.map(|placed| Put {
            hand: placed.hand,
            low: (
                placed.low.0,
                spelling::key_name(placed.low.1, names),
                placed.low.1,
            ),
            high: spelling::key_name(placed.high.1, names),
            neighbours: placed.neighbours,
        });
        put.collect()
    }

    /// How a hand came to the keys asked at `at`, and where one goes next, while the hands are shown.
    fn moves_now(&self, ready: &Ready, at: f64, cx: &App) -> (Option<Move>, Option<Going>) {
        let over = self.hands_over.as_ref();
        let Some((over, plan)) = over.and_then(|over| Some((over, over.plan.as_ref()?))) else {
            return (None, None);
        };
        let stretches = self.stretches(ready, cx);
        let within = hand_view::said_ahead(&ready.timeline, at);
        let hands = || hand_view::hands(over.playing);
        let came = hands().find_map(|hand| plan.came(hand, at, &stretches));
        let names = self.settings.note_names;
        let going = hands().find_map(|hand| plan.to_come(hand, at, within, &stretches));
        let going = going.map(|(by, last)| Going {
            by,
            key: spelling::key_name(by.key, names),
            after: spelling::key_name(last, names),
        });
        (came, going)
    }

    /// The bars that go round, chosen or to rework: "bars 6 and 7"; none while the guide leads.
    fn repeating(&self, transport: &Transport) -> Option<String> {
        let practice = transport.practice();
        if practice.led().is_some() {
            return None;
        }
        let names = transport.names();
        if let Some(plan) = practice.reworking() {
            let measures = run_end::measures_text(&plan.measures, names);
            return Some(measures.replacen("measure", "bar", 1));
        }
        let passages = &practice.repeat()?.passages;
        (!passages.is_empty()).then(|| passages.words(names))
    }

    /// The title of what he repeats, in which he changes it; none while the guide leads, or gave him an
    /// exercise, nor in one prepared for him.
    fn title_shown(&self, ready: &Ready, cx: &App) -> Option<play_view::Title> {
        if self.prepared(cx).is_some() {
            return None;
        }
        let transport = ready.transport.read(cx);
        let practice = transport.practice();
        let repeat = practice.repeat().filter(|_| !self.laddered(cx))?;
        let goal = practice.goal()?;
        let clean = transport.rounds().map_or(0, |rounds| rounds.clean);
        let names = transport.names();
        let name = |at| run_end::measure_name(at, names);
        let passages = &repeat.passages;
        let words = |&passage: &(usize, usize)| {
            let words = Passages::of([passage]).words(names);
            SharedString::from(run_end::capitalised(&words))
        };
        let edited = match self.panel {
            Some(Panel::Passage(at)) => passages.as_slice().get(at).map(|passage| (at, *passage)),
            _ => None,
        };
        let bars = ready.timeline.measure_count();
        Some(play_view::Title {
            passages: passages.as_slice().iter().map(words).collect(),
            now: transport.passage_now(),
            scroll: self.passages.clone(),
            stands: goal.stands(transport.rounds_over(), clean),
            clean: (goal == Goal::Clean).then_some(clean),
            edited: edited.map(|(at, (first, last))| play_view::Edited {
                at,
                from: name(first),
                to: name(last),
                bars: last + 1 - first,
                can: [
                    (Edge::From, false),
                    (Edge::From, true),
                    (Edge::To, false),
                    (Edge::To, true),
                ]
                .map(|(edge, later)| passages.can_move(at, edge, later, bars)),
            }),
        })
    }

    /// The points and the row, where something is counted.
    fn figures(&self, ready: &Ready, cx: &App) -> Option<Figures> {
        let transport = ready.transport.read(cx);
        // Before the first step there is no judge when he chose to listen: he has no point yet.
        let to_play = self.laddered(cx) && !transport.practice().played_for_him();
        let counted = transport.counted();
        let counted = counted.or_else(|| to_play.then(|| transport.earned()))?;
        let whole = !self.laddered(cx) && transport.practice().spans().is_empty();
        let speed = transport.best_speed().filter(|_| whole);
        let best = speed.map(|speed| match self.progress.best.get(&speed) {
            Some(&best) => play_view::Best::Of(best),
            None => play_view::Best::None,
        });
        Some(Figures {
            points: counted.points,
            bonus: counted.bonus,
            row: counted.row,
            longest: counted.longest,
            whole: best,
            speed: speed.unwrap_or_default(),
        })
    }

    /// What could not be saved, under the sentence.
    fn unsaved_line(&self, cx: &App) -> Option<AnyElement> {
        let (said, whole) = self.unsaved_words(cx)?;
        Some(Self::unsaved_shown(said, whole, cx))
    }

    /// What could not be saved, on the page of `end`: the run before anything else, for the page is
    /// about it. A piece heard has no run, and one out of the library keeps none.
    fn unsaved_at(&self, end: &End, cx: &App) -> Option<AnyElement> {
        let of_a_run = |(what, _): &&(Unsaved, SharedString)| *what == Unsaved::Run;
        let said = match end {
            End::Played(_) if self.opening.library.is_none() => {
                Some("This piece is not in your library: nothing is kept of it.".into())
            }
            End::Played(_) => {
                let run = self.unsaved.iter().find(of_a_run);
                run.or(self.unsaved.last()).map(|(_, said)| said.clone())
            }
            End::Heard { .. } => {
                let other = self.unsaved.iter().rfind(|said| !of_a_run(said));
                other.map(|(_, said)| said.clone())
            }
        };
        let (said, whole) = Self::whole_or_not(said, cx)?;
        Some(Self::unsaved_shown(said, whole, cx))
    }

    fn unsaved_shown(said: SharedString, whole: bool, cx: &App) -> AnyElement {
        let p = palette(cx);
        div()
            .id("play-unsaved")
            .aria_label(said.clone())
            .max_w_full()
            .mt(space::XS)
            .ui_text()
            .when(!whole, |line| line.line_clamp(2).text_ellipsis())
            .text_color(p.text)
            .child(said)
            .test_support()
            .into_any_element()
    }

    /// What is not saved, the last of it.
    fn unsaved_words(&self, cx: &App) -> Option<(SharedString, bool)> {
        Self::whole_or_not(self.unsaved.last().map(|(_, said)| said.clone()), cx)
    }

    /// `said` of what is not saved of the piece, before the day's minutes, which are tried again; and
    /// whether it is said whole however many lines that takes: an address in it is one long word.
    fn whole_or_not(said: Option<SharedString>, cx: &App) -> Option<(SharedString, bool)> {
        let minutes = daily::current(cx).and_then(|daily| daily.read(cx).unsaved().cloned());
        let said = said.or(minutes)?;
        let long = |word: &str| word.chars().count() > Anew::NAME;
        let whole = said.split(' ').any(long);
        Some((said, whole))
    }

    fn coach_shown(&self, ready: &Ready, now: &Now, cx: &App) -> play_view::Coach {
        let mut said = instruction::say(now);
        let title = self.title_shown(ready, cx);
        if let Some(title) = &title {
            match (&title.edited, &now.repeating) {
                (Some(edited), _) => {
                    said.line = match edited.bars {
                        1 => "Only this bar.".to_owned(),
                        bars => format!("{bars} bars in a row."),
                    };
                    said.title = instruction::changing(&edited.from, &edited.to);
                }
                (None, Some(bars)) => said.title = instruction::repeating(bars),
                (None, None) => {
                    let music = ready.score.is_some() && self.view != View::Falling;
                    said = instruction::choosing(music);
                }
            }
        }
        let counts = now.piano && !now.hearing;
        // Neither is what play gives once every part is learned: the whole piece, out of the guide.
        let whole = now.guided.as_ref().is_some_and(|guided| guided.whole);
        let step = self.step(cx).filter(|_| !whole);
        let tries = ready.rail.as_ref().filter(|_| counts && step.is_some());
        let tries = tries.map(|rail| {
            let ladder = rail.read(cx).coach().ladder();
            let bars = ladder.climbs()[ladder.practised().0].measures.len();
            (ladder.clean(), bars)
        });
        // Or of the bars repeated.
        let transport = ready.transport.read(cx);
        let tries = tries.or_else(|| {
            let rounds = transport.rounds().filter(|_| counts)?;
            let spans = transport.practice().spans();
            let bars = spans
                .as_slice()
                .iter()
                .map(|(first, last)| last + 1 - first);
            Some((rounds.clean, bars.sum()))
        });
        let practice = transport.practice();
        // One end chosen is given up as an exercise is.
        let half = practice.half_loop().is_some();
        let free = now.guided.is_none() && title.is_none();
        play_view::Coach {
            said,
            // Those of a repeat of his are in its own row.
            tries: tries.filter(|_| title.is_none()),
            step,
            why: self.prepared(cx).is_some(),
            repeating: free && (now.repeating.is_some() || half),
            change: practice.exercising(),
            offers_repeat: free && now.repeating.is_none() && !half,
            title,
            figures: self.figures(ready, cx),
            // The pause between two steps hides this one, and says it itself.
            unsaved: self.unsaved_line(cx).filter(|_| !self.pausing(cx)),
        }
    }

    fn bar_shown(&self, ready: &Ready, now: &Now, cx: &App) -> play_view::Bar {
        let transport = ready.transport.read(cx);
        let clock = &transport.player().clock;
        let at = clock.position_ms();
        let measure = ready.timeline.measure_at(at);
        let name = match transport.names().get(measure) {
            Some(name) => name.to_string(),
            None => (measure + 1).to_string(),
        };
        let first = self.hears_first(cx);
        let word = match () {
            () if first => Some("Hear it first"),
            () if now.guided.is_some() && !now.piano && !now.plays => Some("Play it for me"),
            () if now.ready => Some("Start"),
            () => None,
        };
        play_view::Bar {
            playing: now.plays && !first,
            word,
            soft: first,
            at: (name, ready.written),
            gone: (at / ready.timeline.duration_ms().max(1.)) as f32,
            // To listen is what he chose, with a piano.
            hands: match now.alone && now.piano {
                true => Playing::Listen,
                false => now.playing,
            },
            guided: now.guided.is_some(),
            exercise: now.guided.as_ref().is_some_and(|guided| guided.exercise),
            piano: now.piano,
            speed: match self.step(cx) {
                Some(step) => STEPS[step].speed,
                None => clock.speed().percent(),
            },
        }
    }

    /// The hands that have to move away for the keys asked now, and from when to when in the piece
    /// that is said: since the notes before.
    fn strayed_now(
        &self,
        ready: &Ready,
        now: &Now,
        cx: &App,
    ) -> (Vec<Strayed>, Option<(f64, f64)>) {
        if now.keys.is_empty() {
            return (Vec::new(), None);
        }
        let (at, _) = self.keys_now(ready, cx);
        // Since the start of the bars that go round, where they do.
        let spans = self.goes_round(ready, cx);
        let starts = spans.as_slice().iter();
        let from = starts
            .filter_map(|&(first, _)| ready.timeline.measure_start_ms(first))
            .filter(|start| *start <= at + SLACK_MS)
            .fold(0., f64::max);
        let strayed = [Hand::Right, Hand::Left]
            .into_iter()
            .filter_map(|hand| strayed(&ready.timeline, &now.keys, hand, (from, at)))
            .collect();
        let notes = ready.timeline.notes();
        let end = notes.partition_point(|note| note.on_ms < at - SLACK_MS);
        let mut before = notes[..end].iter().rev();
        let before = before.find(|note| warm_up::plays(now.playing, note.hand));
        let since = before.map_or(from, |note| note.on_ms.max(from));
        // The first of the round to come is asked before this one is over.
        let to_come = ready.clock.position_ms() <= at + SLACK_MS;
        (strayed, to_come.then_some((since, at)))
    }

    /// What is said on the falling notes: the names, the bars, a wrong key beside the right one, and a
    /// hand that has to move away.
    fn guide_on_the_notes(&self, ready: &Ready, now: &Now, wrong: Option<u8>, cx: &App) -> Guide {
        let (strayed, said_ms) = self.strayed_now(ready, now, cx);
        // Of keys asked together, the one he is the most likely to look for elsewhere.
        let away = strayed.first();
        let right = away.and_then(|away| now.keys.iter().find(|key| key.key == away.key));
        let bubbles: Arc<[Bubble]> = match (wrong, right.or(now.keys.first())) {
            (Some(wrong), Some(right)) if wrong != right.key => {
                let line: Option<SharedString> = match away {
                    Some(away) => Some(away.said().into()),
                    None => right.finger.and_then(|n| {
                        let finger = instruction::finger(right.hand, n)?;
                        Some(format!("{finger} ({n})").into())
                    }),
                };
                // Each on its own side, so that neither hides the other's key.
                let after = wrong > right.key;
                let here = Bubble {
                    key: right.key,
                    title: format!("{} is here", right.name).into(),
                    line,
                    of: Of::Hand(right.hand),
                    before: after,
                };
                let name = now.wrong.clone().unwrap_or_default();
                let struck = Bubble {
                    key: wrong,
                    title: format!("You pressed {name}").into(),
                    line: None,
                    of: Of::Wrong,
                    before: !after,
                };
                [here, struck].into()
            }
            _ => {
                let away = strayed.iter().map(|away| Bubble {
                    key: away.key,
                    title: away.said().into(),
                    line: None,
                    of: Of::Hand(away.hand),
                    // Where the hand comes from.
                    before: away.higher,
                });
                away.collect()
            }
        };
        Guide {
            quiet: self.quiet(ready, cx),
            silent: Self::silent(ready, cx),
            names: self.settings.names_on_keys(),
            bars: Some(ready.bars.clone()),
            bubbles,
            said_ms,
            passage: self.passage_name(ready, cx).is_some(),
            beams: true,
            spans: self.goes_round(ready, cx),
            change: (!cx.reduce_motion()).then(|| {
                let change = ready.transport.read(cx).passage();
                change.map_or_else(Default::default, |change| change.look(ready.clock.now()))
            }),
            hands: self
                .hands_over
                .clone()
                .map(|over| HandsOver { wrong, ..over }),
            worked: self.worked.clone(),
        }
    }

    /// The name of the passage that just came, and how strong it is.
    fn passage_name(&self, ready: &Ready, cx: &App) -> Option<(SharedString, f32)> {
        let change = ready.transport.read(cx).passage()?;
        change.name(ready.clock.now())
    }

    /// That name over the music, `low` or at its top, in the room the bubbles leave it.
    fn passage_named(&self, ready: &Ready, low: bool, cx: &App) -> Option<AnyElement> {
        let top = if self.message.is_some() {
            UNDER_A_MESSAGE
        } else {
            space::SM
        };
        let (name, strength) = self.passage_name(ready, cx)?;
        let strength = if cx.reduce_motion() { 1. } else { strength };
        let p = palette(cx);
        let chip = div()
            .id("play-passage")
            .aria_label(name.clone())
            .px(space::MD)
            .py(space::XS)
            .rounded_full()
            .border_1()
            .border_color(p.acc)
            .bg(p.card)
            .ui_text()
            .semibold()
            .text_color(p.text)
            .opacity(strength)
            .child(name)
            .test_support();
        let line = div().absolute().left_0().w_full().flex().justify_center();
        let line = match low {
            true => line.bottom(space::SM),
            false => line.top(top),
        };
        Some(line.child(chip).into_any_element())
    }

    /// What is said of what he repeats, over the top of the notes: the keys are far under it.
    fn message_shown(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let said = self.message.as_ref()?;
        let mut message = Message::new("play-message", said.words.clone());
        if let Some((words, _)) = &said.offer {
            let act = Self::asked(cx);
            message = message.action(words.clone(), move |window, cx| {
                act(Act::Repeat(Edit::Again), window, cx);
            });
        }
        let line = div().absolute().top(space::SM).left_0().w_full();
        let line = line.flex().justify_center().child(message);
        Some(line.into_any_element())
    }

    /// The music of the bar looked at in the grid of the bars, with those around it, its passage framed: cut
    /// again when that is another one.
    fn look_at_the_bar(&mut self, window: &Window, cx: &mut Context<Self>) {
        let State::Ready(ready) = &self.state else {
            return;
        };
        let score = ready
            .score
            .as_ref()
            .filter(|_| self.panel == Some(Panel::Bars));
        let Some(score) = score.map(|score| score.read(cx).score().clone()) else {
            self.looked = None;
            return;
        };
        let practice = ready.transport.read(cx).practice();
        let passages = practice.repeat().map(|repeat| &repeat.passages);
        let first = passages.and_then(|it| Some(it.as_slice().first()?.0));
        let bar = self.look.or(first).unwrap_or(0);
        let within = passages.and_then(|it| Some(it.as_slice()[it.at(bar)?]));
        let (first, last) = within.unwrap_or((bar, bar));
        let bars = Bars(first, last);
        if self.looked.as_ref().is_none_or(|(of, _)| *of != bars) {
            let all: Vec<usize> = (first..=last).collect();
            let lines = Excerpt::around("chosen", &score, &all);
            // Of a long passage, the line the bar is on.
            let line = lines.into_iter().find(|it| it.measures.contains(&bar));
            self.looked = Some((bars, line.map(Arc::new)));
        } else if let Some((_, Some(line))) = &self.looked
            && !line.measures.contains(&bar)
        {
            self.looked = None;
            return self.look_at_the_bar(window, cx);
        }
        let line = self.looked.as_ref().and_then(|(_, line)| line.clone());
        let air = crate::display::Air::of(window);
        let wide = (f32::from(window.viewport_size().width) - 100.).min(640.);
        let room = (wide, air.pick(play_panels::LOOK));
        self.look_music.update(cx, |view, _| view.show(line, room));
    }

    /// The bars that go round as it plays: those of the guide's step before it starts too.
    fn goes_round(&self, ready: &Ready, cx: &App) -> Spans {
        let practice = ready.transport.read(cx).practice();
        let rail = ready.rail.as_ref().map(|rail| rail.read(cx));
        match rail.filter(|rail| rail.shown() && practice.led().is_none()) {
            Some(rail) if rail.whole_next() => Spans::NONE,
            Some(rail) => {
                let ladder = rail.coach().ladder();
                let measures = &ladder.climbs()[ladder.practised().0].measures;
                Spans::of([(measures.start, measures.end.saturating_sub(1))])
            }
            None => practice.spans(),
        }
    }

    /// What "More" holds now.
    fn offers(&self, ready: &Ready, window: &Window, cx: &App) -> Offers {
        let transport = ready.transport.read(cx);
        let practice = transport.practice();
        let guided = self.laddered(cx);
        let exercise = practice.exercising();
        let reads = guided && self.to_read(ready, cx).next().is_some();
        Offers {
            wait: (!guided && practice.can_wait()).then(|| practice.choice().wait),
            // Once he repeats some, the title is where they are changed.
            repeat: !guided && !exercise && practice.repeat().is_none(),
            // It plays out of the guide.
            rework: transport
                .rework_at_hand()
                .filter(|_| !guided)
                .map(|plan| plan.speed),
            learn_notes: reads,
            brought_back: self
                .offers_back(ready, window, cx)
                .then_some(self.brought_back),
            show: ready.score.as_ref().map(|_| self.view.index()),
            // A score without a note has no part to give.
            // Other hands are another piece to play: the run the exercise is of would be gone.
            mixed_up: !exercise && !ready.timeline.parts().is_empty(),
            // They are of the keys he presses.
            effects: (practice.keyboard() && practice.playing() != Playing::Listen)
                .then(|| effects::current(cx).on()),
            hands: (self.view != View::Score
                && !self.crowded(ready, window)
                && self.hands_now(ready, cx) != Playing::Listen)
                .then_some(self.settings.hands),
        }
    }

    /// What is open over the piece.
    fn panel_shown(
        &self,
        ready: &Ready,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let act = Self::asked(cx);
        let close = {
            let act = act.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| act(Act::Close, window, cx))
        };
        let this = cx.entity().downgrade();
        let practice = ready.transport.read(cx).practice();
        let piano = practice.keyboard();
        Some(match self.panel? {
            Panel::Steps => {
                let steps = ready.rail.as_ref()?.read(cx).steps();
                let on = Rc::new(move |what, _: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.on_steps(what, cx)).ok();
                });
                play_panels::steps(steps, on, window, cx)
            }
            Panel::Why => {
                let exercise = &self.prepared(cx)?.exercise;
                let (facts, why) = (exercise.facts(), shown(&exercise.why));
                play_panels::why(facts, &why, close, window, cx)
            }
            Panel::More => {
                let offers = self.offers(ready, window, cx);
                let on = Rc::new(move |what, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.on_more(what, window, cx))
                        .ok();
                });
                play_panels::more(&offers, on, close, window, cx)
            }
            Panel::Hands => {
                let on = Rc::new(move |hands, window: &mut Window, cx: &mut App| {
                    let asks = match hands {
                        Some(playing) => Act::Hands(playing),
                        None => Act::Close,
                    };
                    act(asks, window, cx)
                });
                let exercise = self.prepared(cx).is_some();
                play_panels::hands(piano, exercise, on, close, window, cx)
            }
            Panel::Speed => {
                let speed = match self.step(cx) {
                    Some(step) => STEPS[step].speed,
                    None => ready.clock.speed().percent(),
                };
                let on = Rc::new(move |speed, window: &mut Window, cx: &mut App| {
                    act(Act::Speed(speed), window, cx)
                });
                play_panels::speeds(speed, on, close, window, cx)
            }
            Panel::Bars => {
                let passages = &practice.repeat()?.passages;
                let names = ready.transport.read(cx).names();
                let bars = (0..ready.timeline.measure_count()).map(|at| {
                    let whole = run_end::measure_name(at, names);
                    let name = names.get(at).filter(|name| !name.is_empty()).cloned();
                    let again = name.as_ref().and_then(|name| {
                        let time = whole.strip_prefix::<&str>(name.as_ref())?;
                        time.strip_prefix(" (")?.strip_suffix(')')
                    });
                    play_panels::Bar {
                        time: again.map(|time| time.to_owned().into()),
                        name: name.unwrap_or_else(|| (at + 1).to_string().into()),
                        whole,
                        on: passages.at(at).is_some(),
                    }
                });
                let look = self.looked.as_ref().map(|&(Bars(first, last), _)| {
                    let words = Passages::of([(first, last)]).words(names);
                    let music = self.look_music.clone().into_any_element();
                    (run_end::capitalised(&words).into(), music)
                });
                let bars = play_panels::Bars {
                    bars: bars.collect(),
                    full: passages.full().then_some(FULL),
                    look,
                };
                let on = Rc::new(move |what, window: &mut Window, cx: &mut App| {
                    let edit = match what {
                        OnBar::Click(bar) => Edit::Bar(bar),
                        OnBar::Look(bar) => Edit::Look(bar),
                    };
                    act(Act::Repeat(edit), window, cx)
                });
                play_panels::bars(bars, on, close, window, cx)
            }
            Panel::Rounds => {
                let goal = practice.goal()?;
                let count = match goal {
                    Goal::Rounds(count) => count,
                    _ => self.rounds,
                };
                let judged = practice.can_be_judged();
                let on = Rc::new(move |goal, window: &mut Window, cx: &mut App| {
                    act(Act::Repeat(Edit::Until(goal)), window, cx)
                });
                play_panels::rounds(goal, count, judged, on, close, window, cx)
            }
            // It is in the title.
            Panel::Passage(_) => return None,
        })
    }

    /// The pause between two steps, over the piece.
    fn passed_shown(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        if let Some(earned) = ready.transport.read(cx).learned() {
            if let Some(given) = self.given(cx) {
                return Some(self.exercise_done_shown(ready, given, earned, window, cx));
            }
            return self.learned_shown(ready, earned, window, cx);
        }
        let rail = ready.rail.as_ref()?.read(cx);
        let words = rail.passed()?;
        let ladder = rail.coach().ladder();
        let (passage, _) = ladder.standing();
        let transport = ready.transport.read(cx);
        let (points, longest) = (transport.step_points(), transport.earned().longest);
        let music = words.next.as_ref().and(ready.score.as_ref()).map(|score| {
            let known = self.next_bars.as_ref().filter(|(of, _)| *of == passage);
            match known {
                Some((_, bars)) => bars.clone(),
                None => {
                    let measures = ladder.climbs()[passage].measures.clone();
                    let bars = Excerpt::of("next", score.read(cx).score(), measures);
                    bars.map(Arc::new)
                }
            }
        });
        let room = crate::display::Air::of(window).pick(NEXT_MUSIC);
        let music = music.map(|bars| {
            self.next_bars = Some((passage, bars.clone()));
            self.next_music.update(cx, |view, _| view.show(bars, room));
            self.next_music.clone().into_any_element()
        });
        let this = cx.entity().downgrade();
        let on = Rc::new(move |what, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.on_passed(what, cx)).ok();
        });
        let passed = play_panels::Passed {
            title: words.title,
            line: words.line,
            done: Done::Clean,
            counted: true,
            points,
            longest,
            go_on: match words.next.is_some() {
                true => "Go on",
                false => "Play the whole piece",
            },
            next: words.next,
            music,
            again: words.again,
            stop: "Stop for today",
        };
        Some(play_panels::passed(passed, on, window, cx))
    }

    /// The page of the exercise `given` once it is done, which gave `earned`: what comes next is another one,
    /// or the piece he had stopped in.
    fn exercise_done_shown(
        &self,
        ready: &Ready,
        given: &Given,
        earned: Counted,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let exercise = &given.exercise;
        let id = self.opening.library.as_ref().map(|(_, piece)| &*piece.id);
        let id = id.unwrap_or_default();
        let mut music = None;
        let (next, go_on) = match (&self.then, &given.instead) {
            (Some((next, piece)), _) => {
                let bars = self.then_bars.read(cx);
                if piece.kind.engraved() && (bars.drawn().is_some() || !bars.is_known()) {
                    music = Some(bars.drawn());
                }
                let title = format!("Next exercise: {}", piece.shown_title());
                (Some((title, next.facts())), "Start the next exercise")
            }
            (None, Some(instead)) => {
                let bars = self.stopped_at(ready, instead, cx);
                music = bars.map(|bars| Some(Arc::new(bars)));
                let (title, more, button) = instead.words(id);
                (Some((title, more)), button)
            }
            (None, None) => (None, "Choose a piece"),
        };
        let room = crate::display::Air::of(window).pick(NEXT_MUSIC);
        let music = music.map(|bars| {
            self.next_music.update(cx, |view, _| view.show(bars, room));
            self.next_music.clone().into_any_element()
        });
        let facts = exercise_card::lower(&exercise.facts());
        let passed = play_panels::Passed {
            title: "Exercise done".to_owned(),
            line: format!("{}: {facts}.", self.piece_title()),
            done: Done::Clean,
            counted: true,
            points: earned.points,
            longest: earned.longest,
            next,
            music,
            go_on,
            again: "Play the exercise again".to_owned(),
            stop: "Stop for today",
        };
        play_panels::passed(passed, self.on_a_pause(cx), window, cx)
    }

    /// The piece's title as it is said.
    fn piece_title(&self) -> String {
        match &self.opening.library {
            Some((_, piece)) => piece.shown_title(),
            None => self.title.to_string(),
        }
    }

    /// The bars where the guide stands, when he had stopped in this very piece.
    fn stopped_at(&self, ready: &Ready, instead: &Instead, cx: &App) -> Option<Excerpt> {
        let (_, piece) = self.opening.library.as_ref()?;
        if instead.piece.id != piece.id || instead.learnt {
            return None;
        }
        let ladder = ready.rail.as_ref()?.read(cx).coach().ladder();
        let measures = ladder.climbs()[ladder.standing().0].measures.clone();
        Excerpt::of("next", ready.score.as_ref()?.read(cx).score(), measures)
    }

    /// The page of an exercise learned, or of a repeat that is over, which gave `earned`, over the piece.
    fn learned_shown(
        &self,
        ready: &Ready,
        earned: Counted,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let transport = ready.transport.read(cx);
        let bars = self.repeating(transport)?;
        let practice = transport.practice();
        let counted = transport.counted().is_some();
        if let Some(goal) = practice.goal() {
            let bars = run_end::capitalised(&bars);
            let (title, line, done, again) = match goal {
                Goal::Rounds(count) => {
                    let s = if count == 1 { "" } else { "s" };
                    let title = format!("{count} round{s} done");
                    let again = format!("{count} more round{s}");
                    (title, format!("{bars}."), Done::Rounds(count), again)
                }
                _ => (
                    "Learned".to_owned(),
                    format!("{bars}, {CLEAN_RUNS} rounds in a row without a mistake."),
                    Done::Clean,
                    "Once more".to_owned(),
                ),
            };
            let passed = play_panels::Passed {
                title,
                line,
                done,
                counted,
                points: earned.points,
                longest: earned.longest,
                next: None,
                music: None,
                go_on: "Play the whole piece",
                again,
                stop: "Change the bars",
            };
            return Some(play_panels::passed(passed, self.on_a_pause(cx), window, cx));
        }
        let one = practice.reworking()?.measures.len() == 1;
        let speed = end_page::at_speed(ready.clock.speed().percent());
        let passed = play_panels::Passed {
            title: format!("{} learned", run_end::capitalised(&bars)),
            line: format!("Where you missed the most, {speed}."),
            done: Done::Clean,
            counted: true,
            points: earned.points,
            longest: earned.longest,
            next: None,
            music: None,
            go_on: "Play it all again",
            again: match one {
                true => "Practise it once more",
                false => "Practise them once more",
            }
            .to_owned(),
            stop: "Back to your results",
        };
        Some(play_panels::passed(passed, self.on_a_pause(cx), window, cx))
    }

    /// What the buttons of a pause call.
    fn on_a_pause(&self, cx: &Context<Self>) -> play_panels::On<OnPassed> {
        let this = cx.entity().downgrade();
        Rc::new(move |what, _, cx| {
            this.update(cx, |this, cx| this.on_passed(what, cx)).ok();
        })
    }

    /// What the sound or a loop half made has to say, over the bottom row; nothing while all is well.
    fn status_line(&self, ready: &Ready, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let status = ready.transport.read(cx).status()?;
        let words = SharedString::from(status.words);
        let cancel = status.cancel.then(|| {
            Button::quiet("transport-cancel-download", "Cancel").on_click(
                cx.listener(|this, _, _, cx| this.with_transport(Transport::cancel_download, cx)),
            )
        });
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::MD)
                .px(px(28.))
                .py(space::XS)
                .border_t_1()
                .border_color(p.line)
                .child(
                    div()
                        .id("transport-sound")
                        .aria_label(words.clone())
                        .flex_1()
                        .min_w_0()
                        .ui_text()
                        .text_color(p.mute)
                        .child(words)
                        .test_support(),
                )
                .children(cancel)
                .into_any_element(),
        )
    }

    /// The piece being played, and what stands around it.
    fn play_body(
        &self,
        ready: &Ready,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let act = Self::asked(cx);
        let (said, wrong) = self.now(ready, window, cx);
        let top = play_view::Top {
            back: self.back_words(cx),
            title: self.title.clone(),
            guided: ready
                .rail
                .as_ref()
                .map(|_| self.laddered(cx) || self.exercising(cx)),
            // Without a piano, it can only be listened to.
            exercise: self
                .opening
                .exercise
                .as_ref()
                .filter(|_| said.piano)
                .map(|_| self.prepared(cx).is_some()),
        };
        let top = play_view::top(top, &act, window, cx);
        let coach = play_view::coach(self.coach_shown(ready, &said, cx), &act, window, cx);
        let bar = play_view::bar(self.bar_shown(ready, &said, cx), &act, window, cx);
        let low = Self::low(ready, window);
        let hands = self.hands_open.then(|| self.hands(ready, low, window, cx));
        let flashes = ready.transport.read(cx).flashes().borrow().clone();
        let strength = self.strength(ready, self.view, self.brought_back, cx);
        let first = said.guided.as_ref().is_some_and(|guided| guided.first);
        let numbered = || {
            let from = self.part_start(ready, cx);
            let (_, keys) = self.asked_from(ready, said.playing, from, cx);
            keys.iter().any(|key| key.finger.is_some())
        };
        let strip = ready.score.as_ref().filter(|_| self.view == View::Both);
        let strip = strip.map_or(px(0.), |score| score.read(cx).strip_height(window));
        let roomy = window.viewport_size().height - strip >= FINGERS_ROOM;
        // The hands say it better.
        let fingers = self.hands_over.is_none() && first && roomy;
        let fingers = fingers && (said.piano || !said.plays) && numbered();
        // By the window alone: the score never changes size with what is said over it.
        let left = play_view::music_room(window) - NOTES_LEAST;
        let strip = ready.score.clone().filter(|_| self.view == View::Both);
        let strip = strip.filter(|_| !self.crowded(ready, window));
        let strip = strip.map(|score| {
            let high = score.read(cx).strip_within(left, window);
            score.update(cx, |score, _| score.give(Some(high)));
            let strip = div().h(high).child(score);
            // The parts' hands take their room from the score too.
            match self.hands_open {
                true => strip.min_h_0(),
                false => strip.flex_none(),
            }
        });
        let least = if self.hands_open { NOTES_LEAST } else { 0. };
        let notes = || {
            let guide = self.guide_on_the_notes(ready, &said, wrong, cx);
            div()
                .id("play-notes")
                .relative()
                .flex_1()
                .min_h(px(least))
                .border_t_1()
                .border_color(p.line)
                .child(faded(
                    ready.timeline.clone(),
                    ready.keyboard,
                    ready.clock.position_ms(),
                    strength,
                    self.lights.clone(),
                    flashes.clone(),
                    now,
                    guide,
                    &p,
                ))
                .children(fingers.then(|| play_view::fingers(cx)))
                .children(self.passage_named(ready, false, cx))
                .children(self.message_shown(cx))
                .test_support()
        };
        let body = div().flex_1().min_h_0().flex().flex_col();
        let body = match (strip, self.view, ready.score.clone()) {
            (Some(strip), ..) => body.child(strip).child(notes()),
            (None, View::Both | View::Score, Some(score)) => {
                let named = self.passage_named(ready, true, cx);
                let alone = div().relative().flex_1().min_h_0();
                let said = self.message_shown(cx);
                body.child(alone.child(score).children(named).children(said))
            }
            _ => body.child(notes()),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(top)
            .child(coach)
            .children(hands)
            .child(body)
            .children(self.status_line(ready, cx))
            .child(bar)
            .children(self.panel_shown(ready, window, cx))
            .into_any_element()
    }

    /// The header of the screen while its piece is opened, or could not be.
    fn header(&self, cx: &mut Context<Self>) -> PageHeader {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let (label, whole) = self.back_words(cx);
        let back = Button::quiet("play-back", label)
            .leading(Icon::Previous)
            .tooltip(format!("{whole} (Escape)"))
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.leave(cx)).ok();
            });
        let file = self
            .opening
            .piece
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let status = match &self.state {
            State::Loading if self.opening.engraved() => "Engraving…",
            State::Loading => "Reading…",
            State::Failed(_) | State::Ready(_) => "Not opened",
        };
        // What is not saved takes the place of the status, which gives way to a second line of it.
        let below = match self.unsaved_words(cx) {
            Some((said, whole)) => div().w_full().child(
                div()
                    .id("play-unsaved")
                    .aria_label(said.clone())
                    .ui_text()
                    .line_height(relative(1.5))
                    .when(!whole, |line| line.line_clamp(2).text_ellipsis())
                    .text_color(p.text)
                    .child(said)
                    .test_support(),
            ),
            None => div().ui_text().text_color(p.mute).child(status),
        };
        PageHeader::new("play-header", self.title.clone())
            // In a row of its own, the button keeps its size rather than the header's width.
            .crumb(div().w_full().flex().items_center().child(back))
            .path(file)
            .below(below)
    }

    /// The page of the notes: the one asked, on the score over the keyboard, then their end.
    fn notes_shown(
        &self,
        ready: &Ready,
        warming: &Warming,
        now: Instant,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity().downgrade();
        let ask: notes_view::Ask = Rc::new(move |want, _, cx| {
            this.update(cx, |this, cx| this.on_notes(want, cx)).ok();
        });
        let on = self.notes_now(warming, cx);
        let air = crate::display::Air::of(window);
        if warming.warm.over() {
            let room = air.pick(NEXT_MUSIC);
            let bars = warming.bars.iter().map(|(line, view)| {
                view.update(cx, |view, _| view.show(Some(line.clone()), room));
                view.clone()
            });
            let bars: Vec<_> = bars.collect();
            let bars = div().flex().flex_col().gap(space::LG).children(bars);
            return notes_view::end(on, bars.into_any_element(), &ask, window, cx);
        }
        let p = palette(cx);
        let marks = notes_view::marks(on, &p);
        let keys = falling::keys(
            ready.keyboard,
            marks,
            self.lights.clone(),
            on.names,
            now,
            &p,
        );
        let keys = div()
            .id("notes-keys")
            .flex_none()
            .h(px(air.pick(NOTES_KEYS)))
            .child(keys)
            .test_support();
        if let Some(score) = &ready.score {
            score.update(cx, |score, _| score.give(None));
        }
        let sheet = div().size_full().children(ready.score.clone());
        let (sheet, keys) = (sheet.into_any_element(), keys.into_any_element());
        notes_view::question(on, sheet, keys, &ask, window, cx)
    }

    /// One line per part (a staff, a MIDI file's track): its name, and the hand that plays it. For a
    /// piece of many parts, the lines scroll: the piece keeps its room. In a `low` window the parts
    /// stand side by side, alone.
    fn hands(&self, ready: &Ready, low: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let rows = ready
            .timeline
            .parts()
            .iter()
            .enumerate()
            .map(|(index, part)| {
                let chosen = match part.hand {
                    PartHand::Right => 0,
                    PartHand::Left => 1,
                    PartHand::Split => 2,
                };
                let this = this.clone();
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(
                        div()
                            .map(|name| match low {
                                true => name.flex_none(),
                                false => name.flex_1().min_w_0(),
                            })
                            .ui_text()
                            .text_color(p.text)
                            .child(part.name.clone()),
                    )
                    .child(
                        Segmented::new(
                            ElementId::Name(format!("play-hand-{index}").into()),
                            format!("Hand of {}", part.name),
                            [("right", "Right"), ("left", "Left"), ("split", "Both")],
                            chosen,
                        )
                        .on_choose(move |choice, _, cx| {
                            let hand = [PartHand::Right, PartHand::Left, PartHand::Split][choice];
                            this.update(cx, |screen, cx| screen.set_hand(index, hand, cx))
                                .ok();
                        }),
                    )
            });
        let unfit = self.hands_unfit.then(|| {
            div()
                .id("play-hands-unfit")
                .aria_label(HANDS_UNFIT)
                .ui_text()
                .text_color(p.text)
                .child(HANDS_UNFIT)
                .test_support()
        });
        let words = match low {
            true => "Which hand plays each part.",
            false => "Which hand plays each part. \u{201c}Both\u{201d} splits it at the middle C.",
        };
        let what = div()
            .flex()
            .items_center()
            .gap(space::MD)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ui_text()
                    .text_color(p.mute)
                    .child(words),
            )
            .child(
                Button::secondary("play-hands-done", "Done").on_click(cx.listener(
                    |screen, _, _, cx| {
                        screen.show_hands(false, cx);
                    },
                )),
            );
        div()
            .flex_none()
            .px(space::XXL)
            .py(if low { space::SM } else { space::LG })
            .flex()
            .flex_col()
            .gap(space::SM)
            .border_b_1()
            .border_color(p.line)
            .children(unfit)
            .child(what)
            .child(
                div()
                    .id("play-hand-rows")
                    .max_h(window.viewport_size().height * HANDS_SHARE)
                    .overflow_y_scroll()
                    .flex()
                    .map(|rows| match low {
                        true => rows.flex_wrap().gap_x(space::XL),
                        false => rows.flex_col(),
                    })
                    .gap_y(space::SM)
                    .children(rows)
                    .test_support(),
            )
    }
}

impl Render for PlayScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = Instant::now();
        if let State::Ready(ready) = &self.state {
            let playing = ready.clock.playing();
            ready
                .transport
                .update(cx, |transport, _| transport.look_at_the_passage());
            let transport = ready.transport.read(cx);
            // The judgements fade out on a piece paused too, and a passage takes its place.
            let fading = transport.flashes().borrow().any(now);
            let change = transport.passage();
            let changing = change.is_some_and(|change| change.shows(ready.clock.now()));
            if playing || fading || changing {
                window.request_animation_frame();
            }
            if playing && !self.marked {
                self.mark_played(cx);
            } else if !playing && self.played_unsaved() {
                // Tried again when he plays again.
                self.marked = false;
            }
        }
        let passed = match self.warming.is_none() {
            true => self.passed_shown(window, cx),
            false => None,
        };
        let screen = div()
            .id("play")
            .relative()
            .size_full()
            .bg(p.bg)
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key));
        if let Some(end) = self.end_shown(cx) {
            return screen.child(end);
        }
        if self.warming.is_none() {
            self.move_hands(window, cx);
            self.look_at_the_bar(window, cx);
        }
        if let (State::Ready(ready), None) = (&self.state, &self.warming) {
            let body = self.play_body(ready, now, window, cx);
            let unsaved = self.unsaved_line(cx).filter(|_| passed.is_some());
            let unsaved = unsaved.map(|line| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .px(px(28.))
                    .pb(space::SM)
                    .bg(p.bg)
                    .flex()
                    .justify_center()
                    .text_center()
                    .child(line)
            });
            return screen.child(body).children(passed).children(unsaved);
        }
        if let (State::Ready(ready), Some(warming)) = (&self.state, &self.warming) {
            return screen.child(self.notes_shown(ready, warming, now, window, cx));
        }
        // The piece is being opened, or could not be.
        let header = self.header(cx);
        let body = match &self.state {
            State::Failed(error) => div()
                .flex_1()
                .p(space::XXL)
                .child(EmptyLine::new("play-failed", icons::MUSIC, error.clone()))
                .into_any_element(),
            _ => div()
                .flex_1()
                .p(space::XXL)
                .child(Skeleton::new("play-skeleton").w(px(640.)).h(px(320.)))
                .into_any_element(),
        };
        screen
            .child(
                div()
                    .flex_none()
                    .px(space::XXL)
                    .pt(space::XL)
                    .pb(space::LG)
                    .border_b_1()
                    .border_color(p.line)
                    .child(header),
            )
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
    }
}

impl PlayScreen {
    /// The end on screen: of the run that ended last, or of the piece heard without a piano. None while
    /// the guide leads, which has its own, nor over the notes learned one by one.
    fn end(&self, cx: &App) -> Option<End> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        if self.warming.is_some() || self.laddered(cx) {
            return None;
        }
        let transport = ready.transport.read(cx);
        if let Some((summary, true)) = transport.end() {
            let today = daily::current(cx).and_then(|daily| daily.read(cx).today());
            let kept = self.outcome.as_ref();
            let played =
                end_page::Played::of(summary, transport.names(), kept, self.progress.stars, today);
            return Some(End::Played(Box::new(played)));
        }
        let heard = transport.heard()?;
        let has = |hand| ready.timeline.notes().iter().any(|note| note.hand == hand);
        Some(End::Heard {
            heard,
            both: has(Hand::Right) && has(Hand::Left),
        })
    }

    /// What the main button of the end on screen asks; none without an end.
    fn end_main(&self, cx: &App) -> Option<Do> {
        self.end(cx).map(|end| end.main())
    }

    /// The page of the end, in the place of the piece.
    fn end_shown(&self, cx: &mut Context<Self>) -> Option<EndPage> {
        let end = self.end(cx)?;
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let hardest = match ready.transport.read(cx).end() {
            Some((summary, true)) => summary.rework.as_ref().map(|plan| plan.measures.clone()),
            _ => None,
        };
        let bars = ready.score.clone().zip(hardest).map(|(score, hardest)| {
            Rc::new(move |cx: &App| Excerpt::around("end", score.read(cx).score(), &hardest))
                as end_page::Bars
        });
        let this = cx.entity().downgrade();
        let on = move |what, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.on_end(what, cx)).ok();
        };
        let unsaved = self.unsaved_at(&end, cx);
        let page = EndPage::new(end, self.back_words(cx).0, on)
            .bars(bars)
            .unsaved(unsaved);
        Some(page)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::any::Any;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use gpui_design_system::color::hex;
    use gpui_design_system::{Identity, Theme, ToastStack, palette, space};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Bounds, ElementId, Entity, Modifiers, MouseButton, Pixels, ScrollDelta,
        ScrollWheelEvent, SharedString, TestAppContext, VisualTestContext, WeakEntity, point, px,
        size,
    };

    use super::{
        Anew, Back, ClockHead, HANDS_UNFIT as UNFIT, Kept, Loaded, MESSAGE_SHOWN, MakePlayer,
        NOTES_LEAST, Open, Opening, PlayScreen, State, Strayed, Then, Unsaved, View, kept_progress,
    };
    use crate::aid;
    use crate::clock::{Clock, Wait};
    use crate::coach::Mode;
    use crate::config::{self, Settings};
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::effects;
    use crate::end_page::Do;
    use crate::engraver::{Engraved, Engraver};
    use crate::events::testing::{Heard, NEVER};
    use crate::exercise_card::{Given, Instead};
    use crate::exercises::testing::{exercise as prepared_on, piece as listed_piece};
    use crate::exercises::{self, Exercise};
    use crate::falling::{
        self, PASSAGE_ROOM, fingers_written, hands_written, key_fill, key_names_written, note_fill,
    };
    use crate::hand_view;
    use crate::instruction::Press;
    use crate::judge::Grade;
    use crate::last_writes;
    use crate::library::{self, Library, Piece};
    use crate::midi_in::{MidiIn, Pedal, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::offers::{self, Offers};
    use crate::piano::{self, Hands, Renderer, Sink};
    use crate::piece_file::Kind;
    use crate::player::{Audio, Player, Sound};
    use crate::practice::{Choice, Playing};
    use crate::progress::{Best, Run, Store};
    use crate::rail::Rail;
    use crate::repeat::{FULL, Goal, MOST_PASSAGES, Passages, Repeat};
    use crate::repositories::Needs;
    use crate::score::Score;
    use crate::score_view::{LitInk, Playhead as _, ScoreView};
    use crate::screens::Screens;
    use crate::screens::testing::at_home;
    use crate::sessions;
    use crate::settings::testing::hold_writes;
    use crate::shelf::{Play, Shelf};
    use crate::soundfont::{Error, Fetcher, Progress, SMALL_PIANO};
    use crate::spelling::{self, NoteNames};
    use crate::timeline::{Hand, Note, PartHand, Timeline};
    use crate::transport::testing::{held_until, hold_for, hold_nothing};
    use crate::transport::{Counted, Transport, unwritten};
    use crate::updates::Updates;
    use crate::warm_up::{self, FOUND, Read, Status, WarmUp};
    use crate::way::Way;
    use crate::{passages, piano_here, play_view, theme};

    /// A save held by its test waits here.
    pub(super) async fn let_go(held: Option<async_channel::Receiver<()>>) {
        if let Some(held) = held {
            held.recv().await.ok();
        }
    }

    /// No sound and no download: the tests move the clock themselves.
    struct Nothing;

    impl Audio for Nothing {
        fn open(
            &self,
            _: &Path,
            _: &Timeline,
            _: &Clock,
            _: &Hands,
            _: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            Err("no output".into())
        }
    }

    impl Fetcher for Nothing {
        fn fetch(&self, _: &str, _: &Path, _: &Progress) -> Result<(), Error> {
            Err(Error::Cancelled)
        }
    }

    /// Players on `audio`, with no download, their data in `data`.
    fn players(data: std::path::PathBuf, audio: Arc<dyn Audio>) -> MakePlayer {
        Box::new(move |timeline, _| {
            Some(Player::new(
                timeline,
                data.clone(),
                SMALL_PIANO,
                Arc::new(Nothing),
                audio.clone(),
            ))
        })
    }

    /// The piece's keys as they sound, and all those struck so far.
    #[derive(Clone, Default)]
    struct Ringing {
        ringing: Vec<u8>,
        struck: Vec<u8>,
    }

    impl Sink for Ringing {
        fn note_on(&mut self, key: u8, _: u8) {
            self.ringing.push(key);
            self.struck.push(key);
        }
        fn note_off(&mut self, key: u8) {
            self.ringing.retain(|ringing| *ringing != key);
        }
        fn release_all(&mut self) {
            self.ringing.clear();
        }
        fn live_on(&mut self, _: u8, _: u8) {}
        fn live_off(&mut self, _: u8) {}
        fn live_pedal(&mut self, _: u8) {}
        fn render(&mut self, _: &mut [f32], _: &mut [f32]) {}
    }

    /// An output without its device: the callback's logic, rendered when the test asks for it.
    #[derive(Default)]
    struct Deviceless {
        opens: AtomicU32,
        renderer: Mutex<Option<Renderer<Ringing>>>,
    }

    impl Deviceless {
        /// One buffer of `ms` milliseconds more.
        fn render(&self, ms: usize) -> Ringing {
            let mut renderer = self.renderer.lock().unwrap();
            let renderer = renderer.as_mut().expect("the output is open");
            renderer.render(&mut vec![0.; ms], &mut vec![0.; ms]);
            renderer.sink().clone()
        }
    }

    impl Audio for Deviceless {
        fn open(
            &self,
            _: &Path,
            timeline: &Timeline,
            clock: &Clock,
            hands: &Hands,
            _: &Arc<AtomicBool>,
        ) -> Result<Box<dyn Any>, String> {
            self.opens.fetch_add(1, Relaxed);
            *self.renderer.lock().unwrap() = Some(Renderer::new(
                Ringing::default(),
                piano::events(timeline),
                clock.clone(),
                hands.clone(),
                1_000,
            ));
            Ok(Box::new(()))
        }

        fn needs_soundfont(&self) -> bool {
            false
        }
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// A file engraved, Verovio's resources in a folder of its own.
    fn engraved(file: &Path) -> Engraved {
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        engraver.engrave(file).unwrap()
    }

    /// How long a measure of [`piece`] lasts, in ms.
    const MEASURE: f64 = 2000.;

    /// `measures` measures, each hand a note on their second, third and fourth beats.
    fn piece(measures: usize) -> Timeline {
        let notes = (0..measures * 4)
            .filter(|beat| beat % 4 != 0)
            .flat_map(|beat| [(Hand::Right, 72), (Hand::Left, 48)].map(|hand| (beat, hand)))
            .map(|(beat, (hand, key))| Note {
                key: key + (beat % 4) as u8,
                velocity: 90,
                on_ms: beat as f64 * 500.,
                off_ms: beat as f64 * 500. + 400.,
                hand,
                part: 0,
                measure: 0,
                element: None,
            })
            .collect();
        let starts = (0..measures).map(|m| m as f64 * MEASURE).collect();
        Timeline::new(notes, starts, measures as f64 * MEASURE)
    }

    /// [`piece`], each hand on a track of its own: its parts can be given to other hands.
    fn piece_in_parts(measures: usize) -> Timeline {
        // 480 ticks a beat, of 500 ms; each delta on two bytes.
        let delta = |ticks: u16| [0x80 | (ticks >> 7) as u8, (ticks & 0x7f) as u8];
        let mut file = b"MThd\0\0\0\x06\0\x01\0\x02\x01\xe0".to_vec();
        for key in [72, 48] {
            let mut track = Vec::new();
            let mut wait = 0;
            for beat in 0..measures * 4 {
                if beat % 4 == 0 {
                    wait += 480;
                    continue;
                }
                let key = key + (beat % 4) as u8;
                track.extend(delta(wait));
                track.extend([0x90, key, 90]);
                track.extend(delta(384));
                track.extend([0x80, key, 0]);
                wait = 96;
            }
            track.extend(delta(wait));
            track.extend([0xff, 0x2f, 0]);
            file.extend(b"MTrk");
            file.extend((track.len() as u32).to_be_bytes());
            file.extend(track);
        }
        Timeline::from_smf(&file).unwrap()
    }

    /// MIDI in with a piano plugged in and listened to, or with none.
    fn piano(there: bool) -> MidiIn {
        let keyboards: &[&str] = if there { &["Keys:Keys 1 20:0"] } else { &[] };
        let midi_in = MidiIn::start(Arc::new(FakePorts::new(&[], keyboards)), || None);
        let started = Instant::now();
        while midi_in.listening_to_any() != there {
            assert!(started.elapsed() < Duration::from_secs(10), "no keyboard");
            std::thread::sleep(Duration::from_millis(5));
        }
        midi_in
    }

    thread_local! {
        /// Where [`Table::recorded`] records, but in the folder of its piece.
        static SESSIONS: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    }

    /// A piece opened on the play screen, and the one who plays it.
    struct Table<'a> {
        screen: Entity<PlayScreen>,
        store: Store,
        id: String,
        cx: &'a mut VisualTestContext,
        home: tempfile::TempDir,
    }

    fn dressed(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
    }

    impl<'a> Table<'a> {
        /// [`piece`], of 8 measures. The first steps of each passage passed as `passed` says;
        /// `listed` whether the piece is one of the library.
        fn open(cx: &'a mut TestAppContext, passed: &[(&str, u32)], listed: bool) -> Self {
            Self::open_on(cx, passed, listed, piece(8))
        }

        /// [`Table::open`], of another piece.
        fn open_on(
            cx: &'a mut TestAppContext,
            passed: &[(&str, u32)],
            listed: bool,
            timeline: Timeline,
        ) -> Self {
            dressed(cx);
            let home = tempfile::tempdir().unwrap();
            let library = Library::at(home.path().join("library"));
            let tune = fixture("a-tune.mid");
            let mut listing = library.import(&tune).unwrap();
            // What the player chose for himself.
            listing.practice = Some(Choice {
                playing: Playing::Left,
                wait: false,
                speed: 100,
            });
            let id = listing.id.clone();
            let store = Store::at(&home.path().join("state"));
            for &(passage, steps) in passed {
                for step in 0..steps {
                    store.pass_step(&id, passage, step).unwrap();
                }
            }
            let opening = match listed {
                true => Opening::piece(library, listing),
                false => Opening::file(tune),
            };
            let loaded = Loaded {
                score: None,
                passages: Arc::new(passages::of_midi(&timeline)),
                timeline,
                unfit: false,
                file: String::new(),
                written: Vec::new(),
            };
            Self::seat(cx, home, opening, id, loaded, Arc::new(Nothing))
        }

        /// A fixture imported and opened from the library, these steps of its passages passed.
        fn open_fixture(cx: &'a mut TestAppContext, file: &str, passed: &[(&str, &[u32])]) -> Self {
            dressed(cx);
            let home = tempfile::tempdir().unwrap();
            let library = Library::at(home.path().join("library"));
            let id = library.import(&fixture(file)).unwrap().id;
            let store = Store::at(&home.path().join("state"));
            for &(passage, steps) in passed {
                for &step in steps {
                    store.pass_step(&id, passage, step).unwrap();
                }
            }
            Self::reopen(cx, home)
        }

        /// The piece of the library in `home`, as it was left there.
        fn reopen(cx: &'a mut TestAppContext, home: tempfile::TempDir) -> Self {
            Self::reopen_on(cx, home, Arc::new(Nothing))
        }

        fn reopen_on(
            cx: &'a mut TestAppContext,
            home: tempfile::TempDir,
            audio: Arc<dyn Audio>,
        ) -> Self {
            let library = Library::at(home.path().join("library"));
            let piece = library.list().remove(0);
            let id = piece.id.clone();
            let opening = Opening::piece(library, piece);
            let hands = opening.hands();
            let loaded = match opening.engraved() {
                true => Loaded::engraved(engraved(&opening.piece), hands.as_deref()),
                false => super::load(&opening.piece, false, hands.as_deref(), &Default::default()),
            };
            let loaded = loaded.unwrap();
            Self::seat(cx, home, opening, id, loaded, audio)
        }

        fn seat(
            cx: &'a mut TestAppContext,
            home: tempfile::TempDir,
            opening: Opening,
            id: String,
            loaded: Loaded,
            audio: Arc<dyn Audio>,
        ) -> Self {
            let store = Store::at(&home.path().join("state"));
            let (kept, data) = (store.clone(), home.path().join("data"));
            let progress = store.load(&id);
            // Without a piano nothing is judged: he has one, until a test unplugs it.
            let midi_in = piano(true);
            let (screen, cx) = cx.add_window_view(move |window, cx| {
                let players = players(data, audio);
                let mut screen =
                    PlayScreen::loading(opening, Some(kept), players, &midi_in, window, cx);
                screen.progress = progress;
                screen.ready(loaded, 0., false, cx);
                screen
            });
            cx.simulate_resize(size(px(1100.), px(760.)));
            cx.run_until_parked();
            Self {
                screen,
                store,
                id,
                cx,
                home,
            }
        }

        fn sessions(&self) -> sessions::Store {
            let elsewhere = SESSIONS.with_borrow(Clone::clone);
            let here = || self.home.path().join("data/sessions");
            sessions::Store::at(elsewhere.unwrap_or_else(here))
        }

        /// What is played from now on is recorded, by a thread of its own as in the window.
        fn recorded(self) -> Self {
            self.cx.executor().allow_parking();
            let store = self.sessions();
            self.screen.update(self.cx, |screen, cx| {
                screen.sessions = Some(store);
                screen.record("aa".into(), Vec::new(), cx);
            });
            self
        }

        /// The sessions recorded of the piece, which is no more from now on.
        fn sessions_played(&mut self) -> Vec<sessions::Session> {
            let transport = self.transport();
            transport.update(self.cx, |t, _| t.stop_recording());
            let store = self.sessions();
            let past = store.past(&self.id, None, |ms| ms).unwrap();
            let past = past.sessions.iter();
            past.map(|it| store.session(&self.id, &it.name).unwrap())
                .collect()
        }

        /// The piece left: what it kept is in the folder.
        fn leave(self) -> tempfile::TempDir {
            self.home
        }

        /// The hand of each part, as the piece is played.
        fn hands(&mut self) -> Vec<PartHand> {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| t.player().timeline.hands())
        }

        /// What the library keeps of the hands.
        fn hands_kept(&self) -> Option<Vec<PartHand>> {
            let library = Library::at(self.home.path().join("library"));
            library.list().remove(0).hands
        }

        /// Whether the piece's file on the disk has hands, whatever is on its way there.
        fn hands_on_disk(&self) -> bool {
            let piece = self.home.path().join("library").join(&self.id);
            let text = std::fs::read_to_string(piece.join("piece.json")).unwrap();
            text.contains("\"hands\"")
        }

        /// How many of the right hand's falling notes the window paints on white keys: nothing else is
        /// filled as they are.
        fn notes_painted(&mut self) -> usize {
            let note = note_fill(hex(theme::ACCENT));
            let quads = self.cx.update(|window, _| window.painted_quads());
            quads.iter().filter(|quad| quad.background == note).count()
        }

        /// The hands on the keys, shown or not, as "More" has it.
        fn show_the_hands(&mut self, shown: bool) {
            self.screen.update(self.cx, |screen, cx| {
                screen.settings.hands = shown;
                cx.notify();
            });
            self.settle();
        }

        fn resize(&mut self, width: f32, height: f32) {
            self.cx.simulate_resize(size(px(width), px(height)));
            self.settle();
        }

        /// Whether a hand is drawn before playing in a window of `size`, its keys then at least as high
        /// as it needs: 102 px on white keys of 36. Its numbers are there either way.
        fn hand_at_rest(&mut self, size: (f32, f32)) -> bool {
            self.resize(size.0, size.1);
            self.screen.read_with(self.cx, |screen, _| {
                let board = screen.hands_board.get().expect("the keys are painted");
                let drawn = &screen
                    .hands_over
                    .as_ref()
                    .expect("the hands are shown")
                    .drawn;
                assert!(!drawn.is_empty(), "{size:?}");
                let mut seen = false;
                for hand in drawn {
                    assert!(!hand.frame.numbers.is_empty(), "{size:?}: no number");
                    if hand.frame.hand > 0. {
                        seen = true;
                        let needs = 102. * board.white / 36.;
                        assert!(board.tall >= needs, "{size:?}: keys of {}", board.tall);
                    }
                }
                seen
            })
        }

        /// The output is open.
        fn sounds(&mut self) {
            let transport = self.transport();
            let started = Instant::now();
            while transport.read_with(self.cx, |t, _| t.player().sound()) != Sound::Ready {
                assert!(started.elapsed() < Duration::from_secs(10), "no output");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn score_view(&mut self) -> Entity<ScoreView> {
            self.screen.read_with(self.cx, |screen, _| {
                let State::Ready(ready) = &screen.state else {
                    panic!("the piece is there");
                };
                ready.score.clone().expect("the piece has a score")
            })
        }

        fn transport(&mut self) -> Entity<Transport> {
            self.screen.read_with(self.cx, |screen, _| {
                let State::Ready(ready) = &screen.state else {
                    panic!("the piece is there");
                };
                ready.transport.clone()
            })
        }

        fn rail(&mut self) -> Option<Entity<Rail>> {
            self.screen.read_with(self.cx, |screen, _| {
                let State::Ready(ready) = &screen.state else {
                    panic!("the piece is there");
                };
                ready.rail.clone()
            })
        }

        fn clock(&mut self) -> Clock {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| t.player().clock.clone())
        }

        /// What is played now: the hands, the speed, the measures the ladder loops.
        fn played(&mut self) -> (Playing, u32, Option<(usize, usize)>) {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| {
                let practice = t.practice();
                let speed = t.player().clock.speed().percent();
                (practice.playing(), speed, practice.led())
            })
        }

        /// The clean runs in a row.
        fn clean(&mut self) -> u32 {
            let rail = self.rail().unwrap();
            rail.read_with(self.cx, |rail, _| rail.coach().ladder().clean())
        }

        fn says(&mut self, words: &str) -> bool {
            self.cx
                .update(|window, _| window.try_find_by_label(words).is_some())
        }

        fn has(&mut self, id: &'static str) -> bool {
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        /// What `id` says.
        fn label(&mut self, id: &'static str) -> String {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let found = window.try_find(id).unwrap_or_else(|| panic!("no {id}"));
                found.label().unwrap_or_default().to_owned()
            })
        }

        /// The guide leads from there: the part, by its bars, then what the screen says of the step.
        fn stands_at(&mut self, bars: &str, step: usize, hands: &str, speed: &str) {
            let rail = self.rail().unwrap();
            let part = rail.read_with(self.cx, |rail, _| {
                let ladder = rail.coach().ladder();
                ladder.climbs()[ladder.practised().0].id.clone()
            });
            assert_eq!(part, bars);
            assert_eq!(self.label("play-step"), format!("Step {step} of 8"));
            assert_eq!(self.label("transport-hands"), format!("Guided: {hands}"));
            let said = self.label("transport-speed");
            assert!(said.ends_with(speed), "{said}");
        }

        /// "More" is opened, `what` is done there, and it is closed. The list alone: Escape, or a click
        /// beside it, closes what is open under it too.
        fn in_more<R>(&mut self, what: impl FnOnce(&mut Self) -> R) -> R {
            self.click("play-more");
            assert!(self.has("play-more-list"));
            let done = what(self);
            self.shut();
            done
        }

        /// The list or the page open over the piece is put away, and nothing else.
        fn shut(&mut self) {
            self.screen.update(self.cx, |screen, cx| {
                screen.panel = None;
                cx.notify();
            });
            self.cx.run_until_parked();
        }

        /// A line of "More" is clicked.
        fn more(&mut self, line: &'static str) {
            self.in_more(|table| table.click(line));
        }

        /// Whether "More" has this line now.
        fn offers(&mut self, line: &'static str) -> bool {
            self.in_more(|table| table.has(line))
        }

        /// Back from another page.
        fn come_back(&mut self) {
            let screen = self.screen.clone();
            self.cx
                .update(|window, cx| screen.update(cx, |screen, cx| screen.resume(window, cx)));
            self.cx.run_until_parked();
        }

        /// Another MIDI output is chosen over the piece, which is opened again: engraved anew.
        fn opened_again(self) -> Self {
            let opening = self.screen.update(self.cx, |screen, cx| {
                let mut settings = screen.settings.clone();
                settings.midi_out = Some("Stage Piano MIDI 1".to_owned());
                screen.take_settings(settings, cx);
                screen.opening()
            });
            self.cx.run_until_parked();
            let loaded = Loaded::engraved(engraved(&opening.piece), opening.hands().as_deref());
            let Table { id, cx, home, .. } = self;
            Self::seat(cx, home, opening, id, loaded.unwrap(), Arc::new(Nothing))
        }

        /// The notes are asked for, one by one.
        fn learn_notes(&mut self) {
            self.more("more-learn-notes");
        }

        /// The hands of the parts are asked for.
        fn show_hands(&mut self) {
            self.more("play-hands");
        }

        fn put_hands_away(&mut self) {
            self.click("play-hands-done");
        }

        /// A step of the part practised is played, from the page of all the steps.
        fn play_step(&mut self, step: usize) {
            self.click("play-step");
            self.click(ElementId::Name(format!("rail-step-{step}").into()));
        }

        /// What the game counted so far; none where nothing is.
        fn counted(&mut self) -> Option<Counted> {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| t.counted())
        }

        fn points(&mut self) -> u64 {
            self.counted().expect("it is counted").points
        }

        /// The bars repeated, once both ends are chosen.
        fn repeated(&mut self) -> Option<(usize, usize)> {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| t.practice().looped())
        }

        /// The window at this size, drawn; for a piece with no page to wait for.
        fn fit(&mut self, width: f32, height: f32) {
            self.cx.simulate_resize(size(px(width), px(height)));
            self.cx.run_until_parked();
        }

        /// The step the guide waits to start is started and played three times without a mistake, each
        /// note as it comes, whatever the piece.
        fn pass_the_step(&mut self) {
            self.press("space");
            let (playing, _, led) = self.played();
            let (first, last) = led.expect("the guide leads");
            let transport = self.transport();
            let timeline = transport.read_with(self.cx, |t, _| t.player().timeline.clone());
            let start = timeline.measure_start_ms(first).unwrap();
            let end = timeline.measure_start_ms(last + 1);
            let end = end.unwrap_or_else(|| timeline.duration_ms());
            let mut due: Vec<(f64, u8)> = timeline
                .notes()
                .iter()
                .filter(|note| warm_up::plays(playing, note.hand))
                .filter(|note| note.on_ms >= start - 1. && note.on_ms < end - 1.)
                .map(|note| (note.on_ms, note.key))
                .collect();
            // Two staves in unison are one key.
            due.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            due.dedup();
            for _ in 0..3 {
                for &(ms, key) in &due {
                    self.go_to(ms);
                    self.strike(key);
                }
                self.tick();
                self.go_to(end + 1.);
                self.tick();
            }
            // Out of the wait, a key read late is still waited for a moment after the end.
            if self.playing() {
                self.go_to(start + 150.);
                self.tick();
            }
        }

        /// A click reaches `id` where it is drawn: its middle is in the window, or in `page`, which
        /// scrolls, once scrolled to it.
        fn in_reach(&mut self, id: impl Into<ElementId>, page: Option<&'static str>) {
            let id = id.into();
            let window = self.cx.update(|window, _| window.viewport_size());
            let window = Bounds::new(point(px(0.), px(0.)), window);
            let room = page.map_or(window, |page| self.bounds(page));
            let far = self.bounds(id.clone()).center().y - room.center().y;
            if page.is_some() {
                self.cx.simulate_event(ScrollWheelEvent {
                    position: room.center(),
                    delta: ScrollDelta::Pixels(point(px(0.), -far)),
                    ..Default::default()
                });
                self.cx.run_until_parked();
            }
            let middle = self.bounds(id.clone()).center();
            assert!(
                window.contains(&middle) && room.contains(&middle),
                "{id:?}: {middle:?} in {room:?}, a window of {window:?}"
            );
        }

        /// How strong the falling notes are drawn.
        fn strength(&mut self) -> f32 {
            self.screen.read_with(self.cx, |screen, cx| {
                let State::Ready(ready) = &screen.state else {
                    panic!("the piece is there");
                };
                screen.strength(ready, screen.view, screen.brought_back, cx)
            })
        }

        /// Whether the run being played was aided, which costs it the third star.
        fn aided(&mut self) -> bool {
            let transport = self.transport();
            transport.read_with(self.cx, |t, _| t.aided())
        }

        fn click(&mut self, id: impl Into<ElementId>) {
            let id = id.into();
            self.cx.update(|window, cx| window.click(id, cx));
            self.cx.run_until_parked();
        }

        fn press(&mut self, key: &str) {
            self.cx.simulate_keystrokes(key);
            self.cx.run_until_parked();
        }

        /// The app quits. Not by the context's own `quit`, which frees it: that is the test's end.
        fn quit(&mut self) {
            // Its bounded wait is a number of steps here, drawn at random: enough for a save.
            self.cx.executor().set_block_on_ticks(1000..=1000);
            self.cx.cx.update(|cx| cx.shutdown());
        }

        /// The transport's tick comes: the judge looks at the clock, and the rail hears it.
        fn tick(&mut self) {
            self.cx.executor().advance_clock(Duration::from_millis(34));
            self.cx.run_until_parked();
        }

        /// The piece plays on to `ms`.
        fn go_to(&mut self, ms: f64) {
            let clock = self.clock();
            let from = clock.snapshot();
            let us = ((ms * 1e3) as u64).saturating_sub(from.position_us);
            assert!(clock.advance(&from, us));
        }

        fn strike(&mut self, key: u8) {
            let played = Played {
                key,
                velocity: 90,
                at: self.clock().now(),
            };
            self.screen
                .update(self.cx, |screen, cx| screen.on_played(played, cx));
        }

        /// The passage the ladder plays, once: each note as it comes, with a wrong key first when
        /// `wrong`, then the loop comes round and the judge says the run over.
        fn run(&mut self, wrong: bool) {
            self.run_on_a_machine_that_stalls(wrong, Duration::ZERO);
        }

        /// [`Table::run`], the machine doing nothing for `stall` of real time before each tick.
        fn run_on_a_machine_that_stalls(&mut self, wrong: bool, stall: Duration) {
            self.run_but_its_last_tick(wrong, stall);
            std::thread::sleep(stall);
            self.tick();
        }

        /// The run is over, and the tick that says so has not come.
        fn run_but_its_last_tick(&mut self, wrong: bool, stall: Duration) {
            self.play_its_notes(wrong);
            std::thread::sleep(stall);
            self.tick();
            let (_, _, led) = self.played();
            let (_, last) = led.expect("the ladder leads");
            let end = (last + 1) as f64 * MEASURE;
            self.go_to(end + 200.);
        }

        /// The notes of the passage, up to its last: the run is not over.
        fn play_its_notes(&mut self, wrong: bool) {
            let (playing, _, led) = self.played();
            let (first, last) = led.expect("the ladder leads");
            for beat in (first * 4..(last + 1) * 4).filter(|beat| beat % 4 != 0) {
                self.go_to(beat as f64 * 500.);
                if wrong && beat == first * 4 + 1 {
                    self.strike(100);
                }
                for (hand, key) in [(Playing::Right, 72), (Playing::Left, 48)] {
                    if playing == Playing::Both || playing == hand {
                        self.strike(key + (beat % 4) as u8);
                    }
                }
            }
        }

        /// The saves asked for from now on write nothing until what this gives is dropped.
        fn hold_saves(&mut self) -> async_channel::Sender<()> {
            let (hold, held) = async_channel::bounded(1);
            self.screen
                .update(self.cx, |screen, _| screen.held = Some(held));
            hold
        }

        /// The piece on the window's own screens, the home screen behind it.
        fn over_home(self) -> OverHome<'a> {
            self.over(false)
        }

        /// [`Table::over_home`], or over the piece's own `page`, which is over it.
        fn over(self, page: bool) -> OverHome<'a> {
            let Table {
                screen,
                store,
                id,
                cx,
                home,
            } = self;
            let library = Library::at(home.path().join("library"));
            let listing = library.list().remove(0);
            let kept = store.clone();
            let shelf = cx.new(|cx| Shelf::with(Some(library), None, Some(kept), cx));
            let updates = cx.new(|cx| Updates::new(None, None, false, cx));
            let ports = Arc::new(FakePorts::new(&["Stage Piano MIDI 1 20:0"], &[]));
            let midi_in = MidiIn::start(ports.clone(), || None);
            let (piece, listed) = (screen.downgrade(), shelf.clone());
            let mut screen = Some(screen);
            let screens = cx.update(|window, cx| {
                window.replace_root(cx, |window, cx| {
                    let mut screens = Screens::with(listed, updates, ports, midi_in, window, cx);
                    if let Some(screen) = screen.take_if(|_| !page) {
                        screens.show(screen, window, cx);
                    }
                    screens
                })
            });
            cx.run_until_parked();
            if let Some(screen) = screen {
                shelf.update(cx, |_, cx| cx.emit(Play(listing)));
                cx.run_until_parked();
                screens.update_in(cx, |screens, window, cx| screens.show(screen, window, cx));
                cx.run_until_parked();
            }
            OverHome {
                piece,
                shelf,
                store,
                id,
                cx,
                _home: home,
            }
        }

        fn playing(&mut self) -> bool {
            self.clock().playing()
        }

        /// A keyboard is plugged in, or out.
        fn plug(&mut self, there: bool) {
            let midi_in = piano(there);
            let transport = self.transport();
            transport.update(self.cx, |t, _| t.listen_to(midi_in));
            self.tick();
        }

        /// The notes under way.
        fn warm(&mut self) -> WarmUp {
            self.screen.read_with(self.cx, |screen, _| {
                let warming = screen.warming.as_ref();
                warming.expect("the notes are asked").warm.clone()
            })
        }

        /// The key of the note asked is struck, `after` it was asked, and the next one comes. Counted
        /// from then, however long the machine took since: a slow one makes no note slow.
        fn find(&mut self, after: Duration) {
            let warm = self.warm();
            let played = Played {
                key: warm.note().key,
                velocity: 90,
                at: warm.asked_at().expect("a piano is there") + after,
            };
            self.screen
                .update(self.cx, |screen, cx| screen.on_played(played, cx));
            self.cx.run_until_parked();
            self.cx.executor().advance_clock(FOUND);
            self.cx.run_until_parked();
        }

        /// The notes to their end, a wrong key first on each note `missed` says, once.
        fn read(&mut self, missed: impl Fn(&Read) -> bool) {
            while !self.warm().over() {
                let warm = self.warm();
                if !warm.again() && missed(warm.note()) {
                    self.strike(127);
                }
                self.find(Duration::ZERO);
            }
        }

        /// What the ladder and the piece stand at.
        fn stands(&mut self) -> String {
            let rail = self.rail().unwrap();
            let ladder = rail.read_with(self.cx, |rail, _| {
                let ladder = rail.coach().ladder();
                let at = (ladder.practised(), ladder.standing(), ladder.clean());
                (rail.coach().mode(), at)
            });
            let transport = self.transport();
            let wait = transport.read_with(self.cx, |t, _| t.practice().choice());
            let view = self.screen.read_with(self.cx, |screen, _| screen.view);
            let at = self.clock().position_ms();
            format!("{:?}", (ladder, self.played(), wait, view, at))
        }

        /// The piece from where it stands to its end without a fault, both hands; `midway` is what
        /// the player does halfway.
        fn play_to_the_end(&mut self, midway: impl FnOnce(&mut Self)) {
            self.press("space");
            self.tick();
            self.play_on(midway);
            self.tick();
            assert!(!self.playing(), "the piece is over");
        }

        /// [`Table::play_to_the_end`] of a piece that plays already, up to its end and before the
        /// tick that sees it.
        fn play_on(&mut self, midway: impl FnOnce(&mut Self)) {
            let transport = self.transport();
            let timeline = transport.read_with(self.cx, |t, _| t.player().timeline.clone());
            let mut due: Vec<(f64, u8)> =
                timeline.notes().iter().map(|n| (n.on_ms, n.key)).collect();
            // Two staves in unison are one key.
            due.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            due.dedup();
            let half = due.len() / 2;
            let mut midway = Some(midway);
            for (at, (ms, key)) in due.into_iter().enumerate() {
                self.go_to(ms);
                self.strike(key);
                if at == half {
                    midway.take().unwrap()(self);
                }
            }
            self.go_to(timeline.duration_ms() + 1.);
        }

        /// The output made ready, or not to be had: the wall clock alone moves the piece then.
        fn prepared(&mut self) {
            let transport = self.transport();
            let started = Instant::now();
            while transport.read_with(self.cx, |t, _| t.player().sound()) == Sound::Preparing {
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "still preparing"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// The piece's progress, as its file is named.
        fn progress_file(&self) -> std::path::PathBuf {
            let name = format!("{}.json", self.id);
            self.home.path().join("state/progress").join(name)
        }

        /// The piece replaced by a fixture engraved, its score over the falling notes.
        fn engrave(&mut self, fixture: &str) -> Arc<Score> {
            let loaded = Loaded::engraved(engraved(&self::fixture(fixture)), None).unwrap();
            let score = loaded.score.clone().unwrap();
            self.screen.update(self.cx, |screen, cx| {
                screen.view = View::Both;
                screen.ready(loaded, 0., false, cx);
                cx.notify();
            });
            self.settle();
            score
        }

        /// Frames enough for the pages to be drawn, to fade in and to follow the cursor.
        fn settle(&mut self) {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(10));
                self.cx.executor().advance_clock(Duration::from_millis(34));
                self.cx.update(|window, _| window.refresh());
                self.cx.run_until_parked();
            }
        }

        fn bounds(&mut self, id: impl Into<ElementId>) -> Bounds<Pixels> {
            let id = id.into();
            self.cx.update(|window, _| {
                let found = window.try_find(id.clone());
                found.unwrap_or_else(|| panic!("no {id:?}")).bounds()
            })
        }

        /// The page played is whole in the `room` left to it, and the cursor is where the score
        /// engraved it, in view. The page's width.
        fn lined_up(&mut self, score: &Score, room: f32) -> f32 {
            let moment = score.at(self.clock().position_ms());
            let cursor = moment.cursor.unwrap();

            let page = self.bounds(("score-page", cursor.page));
            let (left, top) = (f32::from(page.left()), f32::from(page.top()));
            let wide = f32::from(page.size.width);
            assert!(left >= 0. && left + wide <= room, "{page:?} in {room}");
            let k = wide / score.page_size(cursor.page).0;

            let line = self.bounds("score-cursor");
            // The whole system, and 4 px past it at each end.
            let over = f32::from(line.top()) - (top + cursor.top * k);
            assert!(
                (over + 4.).abs() < 1.,
                "{line:?} starts {over} from its system"
            );
            let under = f32::from(line.bottom()) - (top + cursor.bottom * k);
            assert!(
                (under - 4.).abs() < 1.,
                "{line:?} ends {under} from its system"
            );
            // The score has the left edge of a head, the cursor stands on its middle: half a head
            // after it, which is a few pixels.
            let after = f32::from(line.center().x) - (left + cursor.x * k);
            assert!((0. ..12.).contains(&after), "{line:?} is {after} after");
            let view = self.bounds("score-scroll");
            assert!(
                line.top() >= view.top() && line.top() < view.bottom(),
                "{line:?} in {view:?}"
            );
            wide
        }
    }

    /// A piece on the window's screens, which drop it as it is left.
    struct OverHome<'a> {
        piece: WeakEntity<PlayScreen>,
        shelf: Entity<Shelf>,
        store: Store,
        id: String,
        cx: &'a mut VisualTestContext,
        _home: tempfile::TempDir,
    }

    impl OverHome<'_> {
        /// The piece is left by `leave`, and what can be done without another tick is.
        fn left(&mut self, leave: impl FnOnce(&mut Self)) {
            leave(self);
            self.cx.run_until_parked();
            assert!(self.piece.upgrade().is_none(), "the screen is gone");
        }

        fn go_to(&mut self, page: Open) {
            let piece = self.piece.upgrade().unwrap();
            piece.update(self.cx, |screen, cx| screen.go_to(page, cx));
        }

        fn escape(&mut self) {
            self.cx.simulate_keystrokes("escape");
            self.cx.run_until_parked();
        }

        /// Another touch is chosen in the settings, over the piece, then he comes back to it.
        fn press_hard(&mut self) {
            self.choose("settings-touch", "settings-touch-heavy");
        }

        /// The same, of an option of one of the settings.
        fn choose(&mut self, select: &'static str, option: &'static str) {
            // As high as the settings' page, whose rows are reached without scrolling.
            self.cx.simulate_resize(size(px(1_100.), px(4_000.)));
            self.go_to(Open::Connect);
            self.click("connect-settings");
            self.click(select);
            self.click(option);
            self.escape();
            self.escape();
        }

        /// [`OverHome::press_hard`]: the piece is opened again, its first screen gone.
        fn open_again(&mut self) {
            self.left(Self::press_hard);
            assert!(self.has("play-back"), "the piece is opened again");
        }

        /// Clicks once what unfolds or fades in has.
        fn click(&mut self, id: &'static str) {
            self.settle();
            self.cx.update(|window, cx| window.click(id, cx));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.cx.executor().advance_clock(Duration::from_millis(500));
                self.cx.update(|window, _| window.refresh());
                self.cx.run_until_parked();
            }
        }

        fn has(&mut self, id: &'static str) -> bool {
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        fn says(&mut self, words: &str) -> bool {
            self.cx
                .update(|window, _| !window.find_all_by_label(words).is_empty())
        }

        /// The piece's stars, as the home screen has them.
        fn stars(&mut self) -> u8 {
            let id = &self.id;
            self.shelf.read_with(self.cx, |shelf, _| {
                shelf.glances.get(id).map_or(0, |glance| glance.stars)
            })
        }
    }

    /// Guided or not, the pages are whole and as wide as the window lets them, as they are while the notes
    /// are learned one by one. The cursor stays on its notes through all of it, on a piece that was
    /// playing too.
    #[gpui_kit::test]
    fn the_score_takes_the_width_the_window_leaves(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        let score = table.engrave("exercise-in-c.musicxml");
        table.show_the_hands(false);
        let gaps = 2. * f32::from(space::XL);
        for (width, height) in [(1100., 760.), (900., 560.)] {
            table.cx.simulate_resize(size(px(width), px(height)));
            table.settle();
            let whole = |wide: f32| assert!((wide - (width - gaps)).abs() < 1., "{wide}");
            whole(table.lined_up(&score, width));

            table.click("rail-leave");
            // Far enough for another page.
            let far = score.duration() * 0.9;
            table.clock().seek_ms(far);
            table.settle();
            whole(table.lined_up(&score, width));

            // The guide comes back on a piece that plays, which it pauses.
            table.press("space");
            assert!(table.playing());
            table.click("play-guide");
            assert!(!table.playing());
            table.settle();
            whole(table.lined_up(&score, width));

            table.learn_notes();
            table.settle();
            let page = table.bounds(("score-page", 0_usize));
            assert!(
                page.left() >= px(0.) && page.right() <= px(width),
                "{page:?}"
            );
            table.press("escape");
            table.settle();
            whole(table.lined_up(&score, width));
        }
    }

    #[gpui_kit::test]
    fn a_piece_opens_on_the_step_its_progress_says_and_space_plays_it(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 5)], true);
        table.stands_at("5-8", 6, "Both hands", "75 % speed");
        assert!(!table.playing(), "nothing plays by itself");
        // The guide leads: its hands are said, not a switch of the player's.
        assert!(!table.has("transport-hands-right"));
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Both, 75, Some((4, 7))));
        assert!((table.clock().position_ms() - 4. * MEASURE).abs() < MEASURE);
        for key in ["h", "w", "a", "b", "l"] {
            table.press(key);
        }
        assert_eq!(table.played(), (Playing::Both, 75, Some((4, 7))));
        // Then it is the transport's play and pause.
        table.press("space");
        assert!(!table.playing());
    }

    #[gpui_kit::test]
    fn a_new_piece_starts_at_its_first_step(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.stands_at("1-4", 1, "Right hand", "Half speed");
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
    }

    #[gpui_kit::test]
    fn three_clean_runs_in_a_row_pass_the_step_and_a_fault_starts_again(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        table.run(false);
        table.run(false);
        assert_eq!(table.clean(), 2);
        table.run(true);
        assert_eq!(table.clean(), 0);
        assert!(table.says("One mistake, so again from bar 1. Your points stay."));
        for _ in 0..3 {
            assert!(table.playing());
            assert!(table.store.load(&table.id).ladder.is_empty());
            table.run(false);
        }
        // Passed: kept, and paused until he goes on.
        assert!(!table.playing());
        assert!(table.says("Right hand learned"));
        let kept = table.store.load(&table.id).ladder;
        assert_eq!(kept["1-4"].iter().copied().collect::<Vec<_>>(), [0]);
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Left, 50, Some((0, 3))));
        assert_eq!(table.clean(), 0);
    }

    #[gpui_kit::test]
    fn a_passage_learnt_leads_to_the_next_and_earns_no_star(cx: &mut TestAppContext) {
        // The last passage of the first cut: it ends with the piece.
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 7)], true);
        table.press("space");
        assert_eq!(table.played(), (Playing::Both, 100, Some((4, 7))));
        for _ in 0..3 {
            table.run(false);
        }
        assert!(table.says("Bars 5 to 8 learned"));
        assert!(!table.playing());
        // The two joined, both hands and the wait off.
        table.click("rail-go-on");
        assert_eq!(table.played(), (Playing::Both, 50, Some((0, 7))));
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| assert!(t.end().is_none()));
        let kept = table.store.load(&table.id);
        assert_eq!((kept.stars, kept.history.len()), (0, 0));
    }

    /// In the guide, all that is counted of a run with the wait is said on each side of the sentence, and
    /// the piece keeps its room as it comes.
    #[gpui_kit::test]
    fn a_run_with_the_wait_is_said_whole_beside_the_sentence(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 2)], true);
        let transport = table.transport();
        table.press("space");
        assert_eq!(table.played(), (Playing::Both, 50, Some((0, 3))));
        // The piece waits for its first chord, and nothing is judged yet.
        table.go_to(500.);
        table.tick();
        assert!(table.clock().held());
        let sizes = [(1100., 700.), (900., 560.)];
        let empty = sizes.map(|(width, height)| {
            table.resize(width, height);
            assert_eq!(table.label("play-points"), "0 points");
            assert_eq!(table.label("play-row"), "", "no row, and no zero");
            (table.bounds("play-coach"), table.bounds("transport"))
        });
        // The passage but its last chord, which the piece waits for: 22 notes, and a wrong key.
        for beat in (0..15).filter(|beat| beat % 4 != 0) {
            table.go_to(beat as f64 * 500.);
            if beat == 1 {
                table.strike(100);
            }
            for key in [72, 48] {
                table.strike(key + (beat % 4) as u8);
            }
        }
        table.tick();
        for ((width, height), empty) in sizes.into_iter().zip(empty) {
            table.resize(width, height);
            let coach = table.bounds("play-coach");
            assert_eq!(table.label("play-row"), "22 in a row");
            let sentence = table.bounds("play-sentence");
            let (points, row) = (table.bounds("play-points"), table.bounds("play-row"));
            for said in [points, row] {
                assert!(
                    said.left() >= px(0.) && said.right() <= px(width),
                    "{said:?}"
                );
                assert!(said.top() >= coach.top() && said.bottom() <= coach.bottom());
            }
            assert!(points.right() <= sentence.left(), "{width}: {points:?}");
            assert!(row.left() >= sentence.right(), "{width}: {row:?}");
            let now = (coach, table.bounds("transport"));
            assert_eq!(now, empty, "{width}: nothing moves");
        }
        transport.read_with(table.cx, |t, _| {
            let run = t.judged().unwrap().1;
            assert_eq!(run.iter().filter(|said| !said.timed).count(), 23);
        });
    }

    /// The piece goes where these tests send it, however long the machine takes: 600 ms is more
    /// than what is left of the passage after its last note, and than its first note is away.
    #[gpui_kit::test]
    fn a_machine_that_stalls_changes_no_run(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 7)], true);
        table.press("space");
        for clean in 1..=2 {
            table.run_on_a_machine_that_stalls(false, Duration::from_millis(600));
            assert_eq!(table.clean(), clean);
        }
    }

    #[gpui_kit::test]
    fn a_run_left_by_a_seek_does_not_count_and_a_pause_changes_nothing(cx: &mut TestAppContext) {
        // Its fourth step, where the music does not wait: it can be sent on without a key.
        let mut table = Table::open(cx, &[("1-4", 3)], true);
        table.press("space");
        table.run(false);
        // Half a run, then back a measure: left. It stays in the passage.
        table.go_to(2.5 * MEASURE);
        table.press("left");
        table.press("left");
        table.press("left");
        table.press("left");
        assert!(table.clock().position_ms() < MEASURE);
        assert_eq!(table.clean(), 1);
        // Paused and played again where it stood: the run is the same.
        table.go_to(300.);
        table.press("space");
        assert!(!table.playing());
        table.press("space");
        table.run(false);
        assert_eq!(table.clean(), 2);
    }

    #[gpui_kit::test]
    fn he_leaves_the_ladder_for_his_own_settings_and_comes_back(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 4)], true);
        table.press("space");
        table.run(false);
        table.click("rail-leave");
        assert!(!table.playing());
        assert_eq!(table.played(), (Playing::Left, 100, None));
        assert!(!table.has("play-step"));
        assert!(table.has("transport-hands-right") && table.has("transport-speed"));
        // What he plays freely is his.
        table.press("h");
        assert_eq!(table.played().0, Playing::Both);
        table.click("play-guide");
        let rail = table.rail().unwrap();
        rail.read_with(table.cx, |rail, _| {
            assert_eq!(rail.coach().mode(), Mode::Opening);
        });
        table.stands_at("1-4", 5, "Both hands", "60 % speed");
        assert_eq!(table.clean(), 0);
        // The whole piece, with his settings: out of the guide again, where it left the piece.
        table.click("rail-leave");
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Both, 100, None));
        assert!(table.clock().position_ms() < MEASURE);
    }

    #[gpui_kit::test]
    fn an_earlier_step_is_played_again(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 4)], true);
        table.press("space");
        table.play_step(1);
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
        assert!(table.playing());
        table.play_step(5);
        assert_eq!(table.played(), (Playing::Both, 60, Some((0, 3))));
    }

    #[gpui_kit::test]
    fn a_file_out_of_the_library_has_no_ladder(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], false);
        assert!(table.rail().is_none());
        assert!(table.has("transport-hands-right") && !table.has("play-way"));
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played().2, None);
    }

    /// The ticket's piece: three staves, the middle one the left hand's. Once it is given to it,
    /// the left hand alone owes the notes of both, and playing them is enough.
    #[gpui_kit::test]
    fn a_middle_staff_given_to_the_left_hand_is_played_by_it(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        assert_eq!(table.hands(), [Right, Right, Left], "the guess");
        table.click("rail-leave");
        table.show_hands();
        table.click("play-hand-1-left");
        assert_eq!(table.hands(), [Right, Left, Left]);
        assert_eq!(table.hands_kept(), Some(vec![Right, Left, Left]));

        table.press("h");
        table.press("h");
        assert_eq!(table.played(), (Playing::Left, 100, None));
        let transport = table.transport();
        let (chords, timeline) = transport.read_with(table.cx, |t, _| {
            (t.player().chords.clone(), t.player().timeline.clone())
        });
        let chords: Vec<_> = (0..)
            .map_while(|index| chords.get(Wait::Left, index).cloned())
            .collect();
        // Two notes a measure on the middle staff, one on the last staff from measure 5 on.
        assert_eq!(chords.len(), 16);
        assert_eq!(chords[0].keys, [57]);
        assert_eq!(chords[8].keys, [36, 57]);

        table.press("space");
        for chord in &chords {
            table.go_to(chord.on_ms);
            for &key in &chord.keys {
                table.strike(key);
            }
        }
        // Long enough after the last chord for a note not played to be missed.
        table.go_to(chords[15].on_ms + 900.);
        table.tick();
        transport.read_with(table.cx, |t, _| {
            let (_, judgements, _) = t.judged().unwrap();
            assert_eq!(judgements.len(), 20);
            for judgement in judgements {
                assert!(
                    matches!(judgement.grade, Grade::Perfect | Grade::Good),
                    "{judgement:?}"
                );
                let note = timeline.notes()[judgement.note.unwrap()];
                assert_ne!(note.part, 0, "the right hand's is the computer's");
            }
        });
    }

    #[gpui_kit::test]
    fn the_hands_of_the_staves_are_there_when_the_piece_is_opened_again(cx: &mut TestAppContext) {
        use PartHand::{Left, Right, Split};
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.show_hands();
        // One after the other: the last choice of each is the one kept.
        for choice in ["play-hand-1-left", "play-hand-2-right", "play-hand-2-split"] {
            table.click(choice);
        }
        let home = table.leave();
        let mut table = Table::reopen(cx, home);
        assert_eq!(table.hands(), [Right, Left, Split]);
        assert!(table.has("score-scroll"));
    }

    /// Every passage learnt but the piece whole: the player stands where the two are joined. Each
    /// step of the second passage, played again, has its own strength.
    #[gpui_kit::test]
    fn the_notes_fade_with_the_step_played(cx: &mut TestAppContext) {
        let all: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7];
        let passed = [("1-4", all), ("5-8", all)];
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &passed);
        table.cx.simulate_resize(size(px(1100.), px(1400.)));
        table.cx.run_until_parked();
        assert_eq!(table.strength(), aid::of_step(3), "a joined passage");
        for step in 0..8 {
            table.click("play-step");
            table.click("steps-part-1");
            table.click(ElementId::Name(format!("rail-step-{}", step + 1).into()));
            assert!(table.playing());
            assert_eq!(table.strength(), aid::of_step(step), "step {}", step + 1);
            // The notes are brought back only where they fade.
            let fades = aid::of_step(step) < aid::FULL;
            assert_eq!(table.offers("more-bring-back"), fades, "step {}", step + 1);
            // Back to where he stands.
            table.click("play-step");
            table.click("steps-part-2");
            table.click("rail-step-4");
            assert_eq!(table.strength(), aid::of_step(3));
        }
    }

    /// At the last step of a piece whose other steps are all passed.
    fn at_the_last_step(cx: &mut TestAppContext) -> Table<'_> {
        let all: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7];
        let passed = [("1-4", all), ("5-8", all), ("1-8", &all[..7])];
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &passed);
        table.stands_at("1-8", 8, "Both hands", "Full speed");
        table
    }

    /// What the window paints, not what the screen means to.
    #[gpui_kit::test]
    fn no_note_is_painted_at_the_last_step_until_they_are_brought_back(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        let mut notes = || {
            let count = table.notes_painted();
            table.press("n");
            count
        };
        assert_eq!(notes(), 0);
        assert!(notes() > 0, "brought back");
        assert_eq!(notes(), 0, "the fading given back");
    }

    #[gpui_kit::test]
    fn the_notes_are_brought_back_during_a_run_which_is_then_aided(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.press("space");
        table.tick();
        assert_eq!(table.strength(), 0.);
        assert!(!table.aided(), "the score alone");
        table.press("n");
        assert_eq!(table.strength(), aid::FULL);
        assert!(table.playing(), "the run goes on");
        assert!(table.aided());
        // The fading is given back; the run was aided all the same.
        table.more("more-bring-back");
        table.tick();
        assert_eq!(table.strength(), 0.);
        assert!(table.playing() && table.aided());
        // Another run, without them.
        table.play_step(7);
        table.play_step(8);
        table.tick();
        assert!(table.playing() && !table.aided());
        // On a pause too, though they are gone again before it plays on.
        table.press("space");
        table.press("n");
        table.press("n");
        table.press("space");
        table.tick();
        assert_eq!(table.strength(), 0.);
        assert!(table.playing() && table.aided());
    }

    #[gpui_kit::test]
    fn the_score_view_needs_no_note_brought_back(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.press("v");
        table.press("v");
        assert!(!table.offers("more-bring-back"));
        table.press("space");
        table.press("n");
        table.tick();
        assert!(table.playing() && !table.aided());
    }

    /// Alone, the notes have no score to be read instead of them: whole at the last step, seen
    /// so by the run, which is then aided. They are no longer offered back, and the bottom row stays.
    #[gpui_kit::test]
    fn the_falling_notes_alone_are_whole_and_the_run_is_then_aided(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.press("space");
        table.tick();
        assert_eq!(table.strength(), 0.);
        assert!(table.playing() && !table.aided());
        let transport = table.bounds("transport");
        table.press("v");
        assert_eq!(table.strength(), aid::FULL);
        assert!(!table.offers("more-bring-back"));
        assert_eq!(table.bounds("transport"), transport);
        assert!(table.playing() && table.aided());
        table.press("n");
        // Back under the score, they fade again at once; the run was aided all the same.
        table.press("v");
        table.press("v");
        assert_eq!(table.strength(), 0.);
        table.tick();
        assert!(table.playing() && table.aided());
    }

    #[gpui_kit::test]
    fn the_falling_notes_seen_alone_on_a_pause_aid_the_run_too(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.press("space");
        table.tick();
        table.press("space");
        for _ in 0..3 {
            table.press("v");
        }
        table.press("space");
        table.tick();
        assert_eq!(table.strength(), 0.);
        assert!(table.playing() && table.aided());
    }

    /// Off the ladder, both hands the player's, at full speed: the score over the falling notes, and
    /// nothing played yet.
    fn before_a_whole_run(cx: &mut TestAppContext) -> Table<'_> {
        with_both_hands(at_the_last_step(cx))
    }

    /// The guide of `table` left, both hands the player's.
    fn with_both_hands(mut table: Table<'_>) -> Table<'_> {
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Both, cx));
        // The notes, seen whole before the run starts, are no aid to it.
        assert_eq!(table.strength(), aid::FULL);
        table.tick();
        table
    }

    /// The score alone, off the ladder, then the piece from its start to its end without a fault,
    /// both hands at full speed; `midway` is what the player does halfway. The stars it leaves in
    /// the piece's progress.
    fn stars_of_a_whole_run(cx: &mut TestAppContext, midway: impl FnOnce(&mut Table<'_>)) -> u8 {
        let mut table = before_a_whole_run(cx);
        table.press("v");
        table.press("v");
        let transport = table.transport();
        table.play_to_the_end(midway);
        transport.read_with(table.cx, |t, _| {
            let (summary, _) = t.end().expect("the run has its end");
            assert_eq!(summary.feat.speed, 100);
            assert!(summary.feat.whole && !summary.feat.waited);
        });
        let kept = table.store.load(&table.id);
        assert_eq!(kept.history.len(), 1);
        kept.stars
    }

    #[gpui_kit::test]
    fn a_whole_run_on_the_score_alone_earns_the_third_star(cx: &mut TestAppContext) {
        assert_eq!(stars_of_a_whole_run(cx, |_| {}), 3);
    }

    /// How many times the way back was asked for from now on.
    fn backs(table: &mut Table<'_>) -> Rc<Cell<u32>> {
        let backs = Rc::new(Cell::new(0));
        let (heard, screen) = (backs.clone(), table.screen.clone());
        table.cx.update(|_, cx| {
            cx.subscribe(&screen, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
        });
        backs
    }

    /// How many runs are kept of the piece.
    fn runs_kept(table: &Table<'_>) -> usize {
        table.store.load(&table.id).history.len()
    }

    /// A bar with a wrong key: it is what there is to practise.
    #[gpui_kit::test]
    fn the_end_of_a_run_is_a_page_of_its_own_with_what_to_do_next(cx: &mut TestAppContext) {
        let mut table = before_a_whole_run(cx);
        table.press("v");
        table.press("v");
        table.play_to_the_end(|table| table.strike(100));
        for (width, height) in SIZES {
            table.resize(width, height);
            assert_eq!(table.label("end-star-row"), "3 of 3 stars");
            assert!(table.label("end-title").ends_with(" points"));
            assert!(table.label("end-hard-title").ends_with("was the hardest"));
            assert!(!table.has("play-more"), "the piece is not under it");
            for id in ["end-main", "end-second", "end-finish"] {
                table.in_reach(id, Some("play-end"));
            }
        }
        table.click("end-main");
        assert!(table.playing() && !table.has("play-end"));
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            assert!(t.practice().reworking().is_some(), "the hard bars");
        });
        assert_eq!(runs_kept(&table), 1);
    }

    #[gpui_kit::test]
    fn escape_at_the_end_of_a_run_goes_back_and_keeps_it_once(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.tick();
        assert!(table.has("play-end"));
        let backs = backs(&mut table);
        for key in ["v", "left", "w", "b"] {
            table.press(key);
        }
        assert!(table.has("play-end"), "the piece does not move under it");
        table.press("escape");
        assert_eq!((backs.get(), runs_kept(&table)), (1, 1));
    }

    #[gpui_kit::test]
    fn what_is_open_over_the_piece_goes_as_it_ends(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        let backs = backs(&mut table);
        table.play_to_the_end(|table| table.click("play-more"));
        assert!(table.has("play-end") && !table.has("play-more-list"));
        table.press("space");
        assert!(table.playing() && !table.has("play-more-list"));
        table.play_on(|table| table.click("play-more"));
        table.tick();
        let open = |screen: &PlayScreen| screen.panel.is_some() || screen.hands_open;
        assert!(!table.screen.read_with(table.cx, |screen, _| open(screen)));
        table.press("escape");
        assert_eq!(backs.get(), 1);
    }

    /// Space takes the main button: the next star, faster.
    #[gpui_kit::test]
    fn a_clean_run_leads_to_a_faster_one_which_is_another_run(cx: &mut TestAppContext) {
        let mut table = before_a_whole_run(cx);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_speed(50, cx));
        table.play_to_the_end(|_| {});
        assert_eq!(table.label("end-line"), "Your first score at half speed.");
        table.press("space");
        assert!(table.playing() && !table.has("play-end"));
        assert_eq!(table.played().1, 75);
        table.tick();
        table.play_on(|_| {});
        table.tick();
        assert!(table.has("play-end"));
        let kept = table.store.load(&table.id);
        assert_eq!(kept.history.len(), 2);
        assert!(kept.best.contains_key(&50) && kept.best.contains_key(&75));
    }

    #[gpui_kit::test]
    fn a_best_score_is_said_beaten_then_not(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.play_to_the_end(|_| {});
        assert!(table.has("end-new-best"));
        let said = table.label("end-line");
        assert!(said.ends_with("more than your last best, at full speed."));
        table.press("space");
        table.tick();
        table.play_on(|table| table.strike(100));
        table.tick();
        assert!(!table.has("end-new-best"));
        let said = table.label("end-line");
        assert!(
            said.starts_with("Your best at full speed is still "),
            "{said}"
        );
        assert_eq!(runs_kept(&table), 3);
    }

    #[gpui_kit::test]
    fn the_notes_seen_while_it_plays_cost_a_whole_run_its_third_star(cx: &mut TestAppContext) {
        let stars = stars_of_a_whole_run(cx, |table| {
            for _ in 0..3 {
                table.press("v");
            }
        });
        assert_eq!(stars, 2);
    }

    #[gpui_kit::test]
    fn the_notes_seen_on_a_pause_cost_a_whole_run_its_third_star_too(cx: &mut TestAppContext) {
        let stars = stars_of_a_whole_run(cx, |table| {
            table.press("space");
            assert!(!table.playing());
            for _ in 0..3 {
                table.press("v");
            }
            table.press("space");
            assert!(table.playing());
        });
        assert_eq!(stars, 2);
    }

    /// Still there as the piece starts, and gone before a tick comes: they were seen.
    #[gpui_kit::test]
    fn the_notes_seen_for_less_than_a_tick_as_a_run_starts_cost_it_its_third_star(
        cx: &mut TestAppContext,
    ) {
        let mut table = before_a_whole_run(cx);
        // The falling notes alone, one key away from the score alone.
        table.press("v");
        table.press("space");
        table.press("v");
        assert!(table.playing());
        table.play_on(|_| {});
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 2));
        assert!(kept.history[0].aided);
    }

    /// Paused before a tick saw it play, the run began all the same.
    #[gpui_kit::test]
    fn the_notes_seen_on_a_pause_within_a_run_s_first_tick_cost_it_its_third_star(
        cx: &mut TestAppContext,
    ) {
        let mut table = before_a_whole_run(cx);
        table.press("v");
        table.press("v");
        table.press("space");
        table.go_to(20.);
        table.press("space");
        assert!(!table.playing());
        for _ in 0..3 {
            table.press("v");
        }
        table.press("space");
        assert!(table.playing());
        table.play_on(|_| {});
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 2));
        assert!(kept.history[0].aided);
    }

    /// A run on the score alone, without a fault, at its end before the tick that sees it.
    fn at_the_end_of_a_whole_run(cx: &mut TestAppContext) -> Table<'_> {
        played_whole(before_a_whole_run(cx))
    }

    fn played_whole(mut table: Table<'_>) -> Table<'_> {
        table.press("v");
        table.press("v");
        table.press("space");
        table.tick();
        table.prepared();
        table.play_on(|_| {});
        assert!(!table.playing(), "the piece is over");
        assert!(
            table.store.load(&table.id).history.is_empty(),
            "not seen yet"
        );
        table
    }

    /// Over the falling notes the keyboard says it, and the note on the score has its ring alone.
    #[gpui_kit::test]
    fn the_word_of_a_note_is_on_the_score_where_no_keyboard_says_it(cx: &mut TestAppContext) {
        let mut table = before_a_whole_run(cx);
        table.press("space");
        table.tick();
        let transport = table.transport();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        let first = &timeline.notes()[0];
        let later = timeline.notes().iter();
        let later = later.clone().find(|it| it.on_ms > first.on_ms + 1_000.);
        for (note, view, said) in [
            (first, View::Both, false),
            (later.unwrap(), View::Score, true),
        ] {
            while table.screen.read_with(table.cx, |screen, _| screen.view) != view {
                table.press("v");
            }
            table.go_to(note.on_ms);
            table.strike(note.key);
            table.tick();
            let word = ("score-word", 0usize);
            let shown = table.cx.update(|window, _| window.try_find(word).is_some());
            assert_eq!(shown, said, "{view:?}");
        }
    }

    /// Two runs, each with its own stars: the notes seen in the second cost the first nothing.
    #[gpui_kit::test]
    fn a_piece_played_again_within_the_tick_that_ends_it_is_another_run(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.press("space");
        assert!(table.playing());
        // The falling notes, in the second run's first tick.
        table.press("v");
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3));
        assert!(!kept.history[0].aided);
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            assert!(!t.end().unwrap().1, "the piece plays: no end is shown");
        });
        assert!(table.aided());

        table.play_on(|_| {});
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (2, 3));
        assert_eq!(kept.history.iter().filter(|run| run.aided).count(), 1);
    }

    #[gpui_kit::test]
    fn a_piece_sent_back_within_the_tick_that_ends_it_keeps_its_run(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.press("left");
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3));
    }

    /// The loop starts midway and ends with the piece: made, it sends the piece back there.
    #[gpui_kit::test]
    fn a_loop_made_within_the_tick_that_ends_the_piece_keeps_its_run(cx: &mut TestAppContext) {
        let mut table = before_a_whole_run(cx);
        table.press("v");
        table.press("v");
        table.press("space");
        table.tick();
        table.play_on(|table| table.press("a"));
        table.press("b");
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3));
    }

    /// Another judge as the piece plays, then the notes gone before a tick: its run saw them.
    #[gpui_kit::test]
    fn the_notes_seen_for_less_than_a_tick_after_hands_are_chosen_aid_the_run(
        cx: &mut TestAppContext,
    ) {
        let mut table = before_a_whole_run(cx);
        table.press("v");
        table.press("space");
        table.tick();
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Both, cx));
        table.press("v");
        table.tick();
        assert!(table.playing() && table.aided());
    }

    #[gpui_kit::test]
    fn hands_chosen_within_the_tick_that_ends_the_piece_keep_its_run(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.press("h");
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3));
    }

    /// Back to the ladder within the tick that ends a run played freely, then what `next` does there
    /// before that tick: the run is kept.
    fn kept_once_back_to_the_ladder(mut table: Table<'_>, next: impl FnOnce(&mut Table<'_>)) {
        table.click("play-guide");
        next(&mut table);
        table.tick();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3), "the run is lost");
    }

    #[gpui_kit::test]
    fn the_ladder_started_within_the_tick_that_ends_the_piece_keeps_its_run(
        cx: &mut TestAppContext,
    ) {
        kept_once_back_to_the_ladder(at_the_end_of_a_whole_run(cx), |table| {
            table.press("space");
            assert!(table.playing());
            assert!(table.played().2.is_some(), "the ladder leads");
        });
    }

    #[gpui_kit::test]
    fn the_ladder_left_within_the_tick_that_ends_the_piece_keeps_its_run(cx: &mut TestAppContext) {
        kept_once_back_to_the_ladder(at_the_end_of_a_whole_run(cx), |table| {
            table.click("rail-leave");
        });
    }

    /// The guide gives the whole piece once every part is learned.
    #[gpui_kit::test]
    fn the_whole_piece_asked_within_the_tick_that_ends_it_keeps_its_run(cx: &mut TestAppContext) {
        let table = played_whole(with_both_hands(wholly_learnt(cx)));
        kept_once_back_to_the_ladder(table, |table| {
            // The end of that run is over the button already.
            table.press("space");
            assert!(table.playing());
            assert_eq!(table.played().2, None, "out of the guide");
        });
    }

    /// The piece left by `leave`, its screen gone before another tick: its run is kept, once.
    fn kept_once_left(mut table: Table<'_>, leave: impl FnOnce(&mut Table<'_>)) {
        // How many runs had ended as the way back was asked: the window drops the screen there.
        let ended = Rc::new(Cell::new(None));
        let (asked, screen) = (ended.clone(), table.screen.clone());
        let _back = table.cx.update(|_, cx| {
            cx.subscribe(&screen, move |screen, _: &Back, cx| {
                asked.set(Some(screen.read(cx).runs));
            })
        });
        drop(screen);
        leave(&mut table);
        let Table {
            screen,
            store,
            id,
            cx,
            home: _home,
        } = table;
        let left = screen.downgrade();
        cx.update(|window, cx| window.replace_root(cx, |_, cx| ToastStack::new(cx)));
        drop(screen);
        cx.run_until_parked();
        assert!(left.upgrade().is_none(), "the screen is gone");
        assert_eq!(ended.get(), Some(1), "the runs ended as the piece is left");
        let kept = store.load(&id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3), "the run is lost");
    }

    #[gpui_kit::test]
    fn escape_within_the_tick_that_ends_the_piece_keeps_its_run(cx: &mut TestAppContext) {
        kept_once_left(at_the_end_of_a_whole_run(cx), |table| table.press("escape"));
    }

    #[gpui_kit::test]
    fn the_way_back_within_the_tick_that_ends_the_piece_keeps_its_run(cx: &mut TestAppContext) {
        kept_once_left(at_the_end_of_a_whole_run(cx), |table| {
            table.click("play-back")
        });
    }

    #[gpui_kit::test]
    fn a_run_whose_end_was_seen_is_kept_once_when_the_piece_is_left(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.tick();
        // Not by a key: the first Escape is the end's own, which it closes.
        kept_once_left(table, |table| {
            table.screen.update(table.cx, |screen, cx| screen.leave(cx));
        });
    }

    /// The app quits right after: nothing else runs meanwhile.
    #[gpui_kit::test]
    fn the_window_closed_within_the_tick_that_ends_the_piece_keeps_its_run(
        cx: &mut TestAppContext,
    ) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.cx.simulate_close();
        table.quit();
        let kept = table.store.load(&table.id);
        assert_eq!((kept.history.len(), kept.stars), (1, 3), "the run is lost");
    }

    #[gpui_kit::test]
    fn a_run_being_saved_as_the_app_quits_is_kept(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        table.tick();
        let transport = table.transport();
        let summary = transport.read_with(table.cx, |t, _| t.end().unwrap().0.clone());
        table.screen.update(table.cx, |screen, cx| {
            screen.keep_run(&summary, &sessions::Over::unrecorded(), cx)
        });
        table.quit();
        assert_eq!(table.store.load(&table.id).history.len(), 2);
    }

    /// GPUI's own wait is over before the disk answers: the process stays for the run.
    #[gpui_kit::test]
    fn a_run_not_saved_yet_once_the_app_is_gone_is_waited_for(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        let hold = table.hold_saves();
        table.tick();
        table.quit();
        assert!(table.store.load(&table.id).history.is_empty());
        assert!(!last_writes::wait(Duration::ZERO), "the run is lost");
        drop(hold);
        table.cx.run_until_parked();
        assert!(last_writes::wait(Duration::ZERO));
        assert_eq!(table.store.load(&table.id).history.len(), 1);
    }

    /// The piece left by `leave`, its run written only once the home screen has read the stars:
    /// they are the new ones there all the same, with nothing else done.
    fn new_stars_at_home(
        table: Table<'_>,
        hold: async_channel::Sender<()>,
        leave: impl FnOnce(&mut OverHome<'_>),
    ) {
        let mut over = table.over_home();
        over.left(leave);
        assert_eq!(over.stars(), 0, "read before the run is written");
        drop(hold);
        over.cx.run_until_parked();
        assert_eq!(over.store.load(&over.id).stars, 3, "the run is lost");
        assert_eq!(over.stars(), 3, "the home screen has the old stars");
    }

    #[gpui_kit::test]
    fn the_stars_of_a_run_that_ends_as_the_piece_is_left_are_on_the_home_screen(
        cx: &mut TestAppContext,
    ) {
        let mut table = at_the_end_of_a_whole_run(cx);
        let hold = table.hold_saves();
        new_stars_at_home(table, hold, |over| over.cx.simulate_keystrokes("escape"));
    }

    #[gpui_kit::test]
    fn the_stars_of_a_run_whose_end_was_seen_are_on_the_home_screen(cx: &mut TestAppContext) {
        let mut table = at_the_end_of_a_whole_run(cx);
        let hold = table.hold_saves();
        table.tick();
        // Not by a key: the first Escape is the end's own, which it closes.
        new_stars_at_home(table, hold, |over| {
            let piece = over.piece.upgrade().unwrap();
            piece.update(over.cx, |screen, cx| screen.leave(cx));
        });
    }

    /// A whole run is over and not written yet, the piece opened from its `page` or from the home
    /// screen. Another touch is chosen over it, so that it is opened again, and it is left: the run
    /// written then, its stars are there.
    fn new_stars_once_opened_again(cx: &mut TestAppContext, page: bool) {
        let mut table = Table::open(cx, &[], true);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.tick();
        table.prepared();
        table.play_on(|_| {});
        let hold = table.hold_saves();
        table.tick();
        let ended = table.screen.read_with(table.cx, |screen, _| screen.runs);
        assert_eq!(ended, 1, "the run is over");

        let mut over = table.over(page);
        over.open_again();
        over.cx.simulate_keystrokes("escape");
        over.settle();
        assert!(!over.has("play-back"), "and left");
        assert_eq!(over.stars(), 0, "read before the run is written");
        let star = "Whole piece at half speed";
        assert_eq!(over.says(star), page);

        drop(hold);
        over.settle();
        let kept = over.store.load(&over.id);
        assert_eq!(kept.history.len(), 1, "the run is lost");
        assert!(kept.stars > 0, "it earned some");
        assert_eq!(over.stars(), kept.stars, "the old stars are shown");
        assert_eq!(over.says(&format!("{star}, earned")), page);
    }

    #[gpui_kit::test]
    fn the_stars_of_a_run_are_at_home_though_the_piece_was_opened_again(cx: &mut TestAppContext) {
        let test = "the_stars_of_a_run_are_at_home_though_the_piece_was_opened_again";
        if at_home(&format!("play_screen::tests::{test}")) {
            new_stars_once_opened_again(cx, false);
        }
    }

    #[gpui_kit::test]
    fn the_stars_of_a_run_are_on_its_page_though_the_piece_was_opened_again(
        cx: &mut TestAppContext,
    ) {
        let test = "the_stars_of_a_run_are_on_its_page_though_the_piece_was_opened_again";
        if at_home(&format!("play_screen::tests::{test}")) {
            new_stars_once_opened_again(cx, true);
        }
    }

    /// The third clean run of the first step is over, and the tick that says so has not come.
    fn as_a_step_is_passed(cx: &mut TestAppContext) -> Table<'_> {
        let table = to_the_end_of_a_step(Table::open(cx, &[], true));
        assert!(table.store.load(&table.id).ladder.is_empty());
        table
    }

    /// The third clean run of the step `table` stands at is over, and the tick that says so has not
    /// come.
    fn to_the_end_of_a_step(mut table: Table<'_>) -> Table<'_> {
        table.press("space");
        table.run(false);
        table.run(false);
        table.run_but_its_last_tick(false, Duration::ZERO);
        assert_eq!(table.clean(), 2, "not seen yet");
        table
    }

    /// What is announced from now on, to nobody but the test.
    fn announcing(cx: &mut TestAppContext) -> Heard {
        let heard = Heard::new();
        cx.update(|cx| cx.set_global(heard.events.clone()));
        heard
    }

    #[gpui_kit::test]
    fn a_run_played_then_the_window_closed_are_announced_with_their_session(
        cx: &mut TestAppContext,
    ) {
        let heard = announcing(cx);
        let mut table = played_whole(before_a_whole_run(cx).recorded());
        table.cx.simulate_close();
        table.quit();
        let told = heard.finish();
        let names: Vec<_> = told.iter().map(|(name, _)| *name).collect();
        let expected = [
            "PieceOpened",
            "PracticeStarted",
            "RunEnded",
            "PracticeEnded",
        ];
        assert_eq!(names, expected);
        let run = &told[2].1;
        assert_eq!((&run["from_bar"], &run["to_bar"]), (&1.into(), &8.into()));
        assert_eq!(
            (&run["hands"], &run["speed"]),
            (&"both".into(), &100.into())
        );
        assert_eq!(run["accuracy"], 100);
        assert_eq!(told[3].1["reason"], "closed");
        // The session is the one there is on the disk.
        let session = run["session"].as_str().expect("it is recorded");
        let file = table.home.path().join("data/sessions");
        assert!(file.join(format!("{session}.jsonl")).is_file(), "{session}");
        for (name, data) in &told {
            assert_eq!(data["piece"], table.id.as_str(), "{name}");
            let same = data["session"] == session;
            assert_eq!(same, *name != "PieceOpened", "{name}");
        }
    }

    #[gpui_kit::test]
    fn a_step_passed_as_the_piece_is_left_is_announced_once_it_is_saved(cx: &mut TestAppContext) {
        let heard = announcing(cx);
        let mut table = as_a_step_is_passed(cx);
        let hold = table.hold_saves();
        let mut over = table.over_home();
        over.left(|over| over.cx.update(|window, cx| window.click("play-back", cx)));
        // Time enough for one that waits for nothing to be sent.
        std::thread::sleep(Duration::from_millis(200));
        assert!(!heard.so_far().contains(&"StepPassed"), "not saved yet");
        drop(hold);
        over.cx.run_until_parked();
        assert_step_kept(&over.store, &over.id);
        let told = heard.finish();
        let step = &told[2];
        assert_eq!(step.0, "StepPassed");
        assert_eq!(
            (&step.1["from_bar"], &step.1["to_bar"]),
            (&1.into(), &4.into())
        );
        assert_eq!(step.1["step"], 0);
        assert_eq!((told.len(), told[3].0), (4, "PracticeEnded"));
        assert_eq!(told[3].1["reason"], "left");
    }

    #[gpui_kit::test]
    fn bars_repeated_are_a_run_once_they_are_over_not_at_each_turn(cx: &mut TestAppContext) {
        let heard = announcing(cx);
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.press("space");
        for _ in 0..3 {
            round(&mut table, false);
        }
        assert!(table.has("play-passed"));
        table.tick();
        table.quit();
        let told = heard.finish();
        let runs: Vec<_> = told
            .iter()
            .filter(|(name, _)| *name == "RunEnded")
            .collect();
        assert_eq!(runs.len(), 2, "{told:?}");
        // Bars 2, 5 and 8, at half speed.
        let rework = &runs[1].1;
        assert_eq!(
            (&rework["from_bar"], &rework["to_bar"]),
            (&2.into(), &8.into())
        );
        assert_eq!(rework["speed"], 50);
    }

    #[gpui_kit::test]
    fn a_repeat_is_announced_once_its_last_keys_are_heard(cx: &mut TestAppContext) {
        let heard = announcing(cx);
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.press("space");
        for _ in 0..3 {
            round(&mut table, false);
        }
        assert!(table.has("play-passed"));
        let runs = || {
            let told = heard.so_far();
            told.iter().filter(|name| **name == "RunEnded").count()
        };
        // Time enough for one that waits for nothing to be sent.
        std::thread::sleep(Duration::from_millis(200));
        assert!(runs() < 2, "a last key may still come");
        table.cx.executor().advance_clock(super::LATE_KEYS);
        table.cx.run_until_parked();
        let started = Instant::now();
        while runs() < 2 {
            assert!(started.elapsed() < NEVER, "not announced");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Its notes are all played, but the passage is not over.
    #[gpui_kit::test]
    fn a_step_not_passed_yet_is_not_kept_as_the_piece_is_left(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        table.run(false);
        table.run(false);
        table.play_its_notes(false);
        let mut over = table.over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        assert!(over.store.load(&over.id).ladder.is_empty());
    }

    #[gpui_kit::test]
    fn a_run_left_midway_is_not_kept(cx: &mut TestAppContext) {
        let mut table = before_a_whole_run(cx);
        table.press("space");
        table.tick();
        let clock = table.clock();
        let half = table
            .transport()
            .read_with(table.cx, |t, _| t.player().timeline.duration_ms() / 2.);
        table.go_to(half);
        assert!(clock.playing());
        let mut over = table.over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        let kept = over.store.load(&over.id);
        assert_eq!((kept.history.len(), kept.stars), (0, 0));
    }

    fn assert_step_kept(store: &Store, id: &str) {
        let kept = store.load(id).ladder;
        let steps: Vec<u32> = kept.get("1-4").into_iter().flatten().copied().collect();
        assert_eq!(steps, [0], "the step is lost");
    }

    #[gpui_kit::test]
    fn escape_within_the_tick_that_passes_a_step_keeps_it(cx: &mut TestAppContext) {
        let mut over = as_a_step_is_passed(cx).over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        assert_step_kept(&over.store, &over.id);
    }

    #[gpui_kit::test]
    fn the_way_back_within_the_tick_that_passes_a_step_keeps_it(cx: &mut TestAppContext) {
        let mut over = as_a_step_is_passed(cx).over_home();
        over.left(|over| over.cx.update(|window, cx| window.click("play-back", cx)));
        assert_step_kept(&over.store, &over.id);
    }

    #[gpui_kit::test]
    fn the_window_closed_within_the_tick_that_passes_a_step_keeps_it(cx: &mut TestAppContext) {
        let mut table = as_a_step_is_passed(cx);
        table.cx.simulate_close();
        table.quit();
        assert_step_kept(&table.store, &table.id);
    }

    /// The piece is opened again from the home screen while the step is still on its way to the disk
    /// (another window in the way): the ladder does not ask for it again.
    #[gpui_kit::test]
    fn a_piece_opened_again_before_its_step_is_written_knows_it(cx: &mut TestAppContext) {
        let mut table = as_a_step_is_passed(cx);
        let hold = table.hold_saves();
        let mut over = table.over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        let (store, id) = (over.store.clone(), over.id.clone());
        let read = Rc::new(RefCell::new(None));
        let into = read.clone();
        over.cx.update(|_, cx| {
            let progress = kept_progress(Some(store), Some(id), cx);
            cx.spawn(async move |_| *into.borrow_mut() = Some(progress.await))
                .detach();
        });
        over.cx.run_until_parked();
        assert!(over.store.load(&over.id).ladder.is_empty(), "on its way");
        drop(hold);
        over.cx.run_until_parked();
        assert_step_kept(&over.store, &over.id);
        let opened = read.take().expect("the progress is read");
        let step = opened.ladder.get("1-4").is_some_and(|of| of.contains(&0));
        assert!(step, "the ladder asks for a step already passed");
    }

    #[gpui_kit::test]
    fn the_ladder_left_within_the_tick_that_passes_a_step_keeps_it(cx: &mut TestAppContext) {
        let mut table = as_a_step_is_passed(cx);
        table.click("rail-leave");
        table.tick();
        assert!(!table.has("play-step") && !table.playing());
        assert_step_kept(&table.store, &table.id);
    }

    /// The steps are looked at while the run is played, and another one is chosen as it ends.
    #[gpui_kit::test]
    fn another_step_chosen_within_the_tick_that_passes_one_keeps_it(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 1)], true);
        table.press("space");
        table.run(false);
        table.run(false);
        table.play_its_notes(false);
        table.click("play-step");
        table.tick();
        table.go_to(4. * MEASURE + 200.);
        assert_eq!(table.clean(), 2, "not seen yet");
        table.click("rail-step-1");
        table.tick();
        // The step chosen is played, not paused by the one passed.
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
        assert!(table.playing());
        let kept = table.store.load(&table.id).ladder;
        assert!(kept["1-4"].contains(&1), "the step is lost");
    }

    #[gpui_kit::test]
    fn a_hand_changed_within_the_tick_that_passes_a_step_keeps_it(cx: &mut TestAppContext) {
        use PartHand::{Left, Right, Split};
        let table = Table::open_on(cx, &[], true, piece_in_parts(8));
        let mut table = to_the_end_of_a_step(table);
        assert_eq!(table.hands(), [Right, Left]);
        table
            .screen
            .update(table.cx, |screen, cx| screen.set_hand(0, Split, cx));
        table.tick();
        assert_eq!(table.hands(), [Split, Left]);
        assert_step_kept(&table.store, &table.id);
        let rail = table.rail().unwrap();
        let passed = rail.read_with(table.cx, |rail, _| {
            rail.coach().ladder().climbs()[0].passed(0)
        });
        assert!(passed, "the ladder made again asks for it");
    }

    /// The third clean run of the first step has just come to its end: the judge, which still waits
    /// for a key read late, does not say it over yet.
    fn right_after_a_step(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        table.run(false);
        table.run(false);
        table.play_its_notes(false);
        table.tick();
        table.go_to(4. * MEASURE + 5.);
        assert_eq!(table.clean(), 2, "not over yet");
        table
    }

    #[gpui_kit::test]
    fn the_piece_left_right_after_a_run_counts_it(cx: &mut TestAppContext) {
        let mut over = right_after_a_step(cx).over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        assert_step_kept(&over.store, &over.id);
    }

    #[gpui_kit::test]
    fn the_ladder_left_right_after_a_run_counts_it(cx: &mut TestAppContext) {
        let mut table = right_after_a_step(cx);
        table.click("rail-leave");
        table.tick();
        assert_step_kept(&table.store, &table.id);
    }

    /// Its notes are all played, but the passage is not over: left just before its end, by the ladder
    /// or by the piece.
    #[gpui_kit::test]
    fn a_run_left_right_before_its_end_does_not_count(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        for _ in 0..2 {
            table.press("space");
            table.run(false);
            table.run(false);
            table.play_its_notes(false);
            table.go_to(4. * MEASURE - 5.);
            assert_eq!(table.clean(), 2);
            table.click("rail-leave");
            table.tick();
            let kept = table.store.load(&table.id).ladder;
            assert!(kept.is_empty(), "a run not over counts");
            table.click("play-guide");
        }
        table.press("space");
        table.run(false);
        table.run(false);
        table.play_its_notes(false);
        table.go_to(4. * MEASURE - 5.);
        assert_eq!(table.clean(), 2);
        let mut over = table.over_home();
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        assert!(over.store.load(&over.id).ladder.is_empty());
    }

    #[gpui_kit::test]
    fn what_is_played_is_recorded_as_the_game_judged_it(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx).recorded();
        table.press("space");
        table.tick();
        // Both hands on time, then a wrong key, a note left out, and one far too early.
        for (ms, keys) in [(500., [73, 49]), (1_000., [74, 100]), (1_255., [75, 21])] {
            table.go_to(ms);
            for key in keys {
                table.strike(key);
            }
        }
        table.go_to(2_400.);
        table.tick();
        let transport = table.transport();
        let (said, timeline) = transport.read_with(table.cx, |t, _| {
            let said = t.judged().unwrap().1.to_vec();
            (said, t.player().timeline.clone())
        });
        let session = table.sessions_played().pop().unwrap_or_default();
        let told: Vec<_> = said.iter().map(|it| (it.key, Some(it.grade))).collect();
        let notes = &session.notes;
        let kept: Vec<_> = notes.iter().map(|it| (it.key, it.grade)).collect();
        assert_eq!(kept, told);
        for (note, judgement) in notes.iter().zip(&said) {
            let struck = judgement.grade != Grade::Missed;
            assert_eq!(note.velocity, struck.then_some(90));
            if let Some(at) = judgement.note {
                assert_eq!(note.hand, Some(timeline.notes()[at].hand));
                assert_eq!(note.ms, judgement.at_ms.round() as u64);
            }
        }
        // The key struck too early says its note, and whose it is.
        let early: Vec<_> = notes.iter().filter(|it| it.is_early()).collect();
        let early: Vec<_> = early.iter().map(|it| (it.key, it.ms, it.hand)).collect();
        assert_eq!(early, [(75, 1_500, Some(Hand::Right))]);
        let setting = &session.settings.last().unwrap().1;
        assert_eq!((setting.hands, setting.speed), (Playing::Both, 100));
        assert!(setting.piano && !setting.wait && setting.step.is_none());
        let measures: Vec<_> = session.measures.iter().map(|it| it.1).collect();
        assert_eq!(measures, [0, 1]);
    }

    #[gpui_kit::test]
    fn what_a_step_plays_is_recorded_with_the_step(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true).recorded();
        table.press("space");
        table.tick();
        table.play_its_notes(false);
        let (hands, speed, _) = table.played();
        let wait = table.clock().wait() != Wait::Off;
        let session = table.sessions_played().pop().unwrap_or_default();
        let setting = session.settings.last().map(|it| it.1.clone());
        let setting = setting.unwrap_or_default();
        let step = setting.step.as_ref().map(|it| (&*it.passage, it.step));
        assert_eq!(step, Some(("1-4", 0)));
        assert_eq!(setting.looped, [(0, 3)]);
        assert_eq!(
            (setting.hands, setting.speed, setting.wait),
            (hands, speed, wait)
        );
        assert_eq!(session.notes.len(), 12);
        let right = |grade| matches!(grade, Some(Grade::Perfect | Grade::Good));
        assert!(session.notes.iter().all(|it| right(it.grade)));
    }

    /// Struck on two keyboards, a key is let go for each of them.
    #[gpui_kit::test]
    fn a_key_struck_once_and_let_go_twice_is_recorded_once(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx).recorded();
        for velocity in [90, 0, 0] {
            let (key, at) = (60, Instant::now());
            table.screen.update(table.cx, |screen, cx| {
                screen.on_played(Played { key, velocity, at }, cx);
            });
        }
        let sessions = table.sessions_played();
        let notes = sessions.iter().flat_map(|it| &it.notes);
        let notes: Vec<_> = notes.map(|it| (it.key, it.velocity, it.grade)).collect();
        assert_eq!(notes, [(60, Some(90), None)]);
    }

    #[gpui_kit::test]
    fn what_is_heard_without_a_piano_is_recorded_as_such(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx).recorded();
        table.plug(false);
        table.press("space");
        table.tick();
        table.go_to(3_000.);
        table.tick();
        let sessions = table.sessions_played();
        let said = sessions.iter().map(|it| {
            let piano = it.settings.iter().any(|it| it.1.piano);
            (piano, it.notes.len(), it.measures.is_empty())
        });
        assert_eq!(said.collect::<Vec<_>>(), [(false, 0, false)]);
    }

    #[gpui_kit::test]
    fn a_piece_opened_and_left_is_not_recorded(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true).recorded();
        for _ in 0..5 {
            table.tick();
        }
        assert!(table.sessions_played().is_empty());
    }

    /// Another touch is chosen, and Space pressed this many times over the piece before it is written:
    /// the run started goes on, and the piece is opened again by the next way back.
    fn a_run_is_not_thrown_away(cx: &mut TestAppContext, presses: usize) {
        let mut over = off_the_ladder(cx).over_home();
        let hold = over.cx.update(|_, cx| hold_writes(cx));
        over.press_hard();
        for _ in 0..presses {
            over.cx.simulate_keystrokes("space");
            over.cx.executor().advance_clock(Duration::from_millis(100));
            over.cx.run_until_parked();
        }
        let playing = over.piece.upgrade().is_some_and(|piece| {
            piece.read_with(over.cx, |screen, _| match &screen.state {
                State::Ready(ready) => ready.clock.playing(),
                _ => false,
            })
        });
        assert_eq!(playing, presses % 2 == 1);
        drop(hold);
        over.cx.run_until_parked();
        assert!(over.piece.upgrade().is_some(), "the run is thrown away");

        over.left(|over| {
            over.go_to(Open::Help);
            over.settle();
            over.escape();
        });
        assert!(over.has("play-back"), "opened again with the touch");
    }

    #[gpui_kit::test]
    fn a_run_started_before_the_settings_are_written_goes_on(cx: &mut TestAppContext) {
        let test = "a_run_started_before_the_settings_are_written_goes_on";
        if at_home(&format!("play_screen::tests::{test}")) {
            a_run_is_not_thrown_away(cx, 1);
        }
    }

    #[gpui_kit::test]
    fn a_run_paused_before_the_settings_are_written_is_still_there(cx: &mut TestAppContext) {
        let test = "a_run_paused_before_the_settings_are_written_is_still_there";
        if at_home(&format!("play_screen::tests::{test}")) {
            a_run_is_not_thrown_away(cx, 2);
        }
    }

    /// The settings changed over it, a piece is opened again: what was played before is one session, and
    /// the piece opened again, not played yet, makes no other.
    #[gpui_kit::test]
    fn what_was_played_before_the_piece_is_opened_again_is_one_session(cx: &mut TestAppContext) {
        let test = "what_was_played_before_the_piece_is_opened_again_is_one_session";
        if !at_home(&format!("play_screen::tests::{test}")) {
            return;
        }
        let mut table = off_the_ladder(cx).recorded();
        let store = table.sessions();
        table.strike(60);
        let mut over = table.over_home();
        let played = over.cx.update(|_, cx| unwritten(cx));
        over.open_again();
        assert!(all_written(&played), "the session goes on");
        assert_eq!(notes_kept(&store, &over.id), [1], "the note is lost");
        let again = over.cx.update(|_, cx| unwritten(cx));
        over.cx.simulate_keystrokes("escape");
        over.settle();
        assert!(all_written(&again), "the piece opened again goes on");
        assert_eq!(notes_kept(&store, &over.id), [1]);
        // Where the piece opened again records.
        let own = sessions::Store::open().unwrap();
        let nothing: [usize; 0] = [];
        assert_eq!(notes_kept(&own, &over.id), nothing, "a session of nothing");
    }

    /// Waits until the sessions of [`unwritten`] are over and written, however slow the disk is. False
    /// when one is still recorded: its file may be there, and even its notes, written every two seconds.
    fn all_written(sessions: &[async_channel::Receiver<()>]) -> bool {
        assert!(!sessions.is_empty(), "nothing is recorded");
        // Longer than what cannot be written is tried again.
        let until = Instant::now() + Duration::from_secs(10);
        while !sessions.iter().all(|it| it.is_closed()) {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// How many notes each session of `id` has in `store`.
    fn notes_kept(store: &sessions::Store, id: &str) -> Vec<usize> {
        let past = store.past(id, None, |ms| ms).unwrap().sessions;
        let notes = past.iter().map(|it| store.session(id, &it.name));
        notes.map(|it| it.unwrap().notes.len()).collect()
    }

    #[gpui_kit::test]
    fn what_was_just_played_is_written_as_the_piece_is_left(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx).recorded();
        let store = table.sessions();
        table.strike(60);
        let mut over = table.over_home();
        let played = over.cx.update(|_, cx| unwritten(cx));
        over.left(|over| over.cx.simulate_keystrokes("escape"));
        assert!(all_written(&played), "the session goes on");
        assert_eq!(notes_kept(&store, &over.id), [1], "the note is lost");
    }

    #[gpui_kit::test]
    fn what_was_just_played_is_written_as_the_app_quits(cx: &mut TestAppContext) {
        let (folder, turn) = held();
        let mut table = off_the_ladder(cx).recorded();
        table.strike(60);
        let id = table.id.clone();
        assert_eq!(kept_at_the_quit(table.cx, &folder, turn, &id), [1]);
    }

    /// A piece left and the next one, both just played.
    #[gpui_kit::test]
    fn two_sessions_not_written_yet_are_as_the_app_quits(cx: &mut TestAppContext) {
        let (folder, turn) = held();
        let mut table = off_the_ladder(cx).recorded();
        table.strike(60);
        let mut table = table.recorded();
        table.strike(60);
        let id = table.id.clone();
        assert_eq!(kept_at_the_quit(table.cx, &folder, turn, &id), [1, 1]);
    }

    /// A folder for the sessions, another window having its turn there: what is played from now on
    /// is not written until it lets go.
    fn held() -> (tempfile::TempDir, std::fs::File) {
        let folder = tempfile::tempdir().unwrap();
        let turn = std::fs::File::open(folder.path()).unwrap();
        turn.lock().unwrap();
        SESSIONS.set(Some(folder.path().to_owned()));
        (folder, turn)
    }

    /// The app quits, the other window letting go of its turn after three times what GPUI waits: how many
    /// notes each session of `id` has once the process would end.
    fn kept_at_the_quit(
        cx: &mut VisualTestContext,
        folder: &tempfile::TempDir,
        turn: std::fs::File,
        id: &str,
    ) -> Vec<usize> {
        SESSIONS.set(None);
        let store = sessions::Store::at(folder.path().to_owned());
        assert!(store.past(id, None, |ms| ms).unwrap().sessions.is_empty());
        let turn = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            turn.unlock().unwrap();
        });
        // As [`Table::quit`].
        cx.executor().set_block_on_ticks(1000..=1000);
        cx.cx.update(|cx| cx.shutdown());
        last_writes::wait(Duration::from_secs(60));
        let past = store.past(id, None, |ms| ms).unwrap().sessions;
        let notes = past.iter().map(|it| store.session(id, &it.name));
        let notes = notes.map(|it| it.unwrap().notes.len()).collect();
        turn.join().unwrap();
        notes
    }

    /// The piece goes with the window, before the app quits.
    #[gpui_kit::test]
    fn what_was_just_played_is_written_as_the_window_is_closed(cx: &mut TestAppContext) {
        let (folder, turn) = held();
        let mut table = off_the_ladder(cx).recorded();
        table.strike(60);
        table.cx.simulate_close();
        let left = table.transport().downgrade();
        let Table { screen, id, cx, .. } = table;
        cx.update(|window, cx| window.replace_root(cx, |_, cx| ToastStack::new(cx)));
        drop(screen);
        // What was let go is freed as an update ends, not before.
        cx.update(|_, _| {});
        assert!(left.upgrade().is_none(), "the piece is gone");
        assert_eq!(kept_at_the_quit(cx, &folder, turn, &id), [1]);
    }

    /// Struck long before the first note, it is no key of the step: it is played all the same.
    #[gpui_kit::test]
    fn the_key_that_only_starts_a_step_is_recorded(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true).recorded();
        table.strike(73);
        table.cx.run_until_parked();
        assert!(table.playing());
        let sessions = table.sessions_played();
        let notes = sessions.iter().flat_map(|it| &it.notes);
        let notes: Vec<_> = notes.map(|it| (it.key, it.velocity, it.grade)).collect();
        assert_eq!(notes, [(73, Some(90), None)]);
    }

    #[gpui_kit::test]
    fn a_session_knows_the_file_and_the_bars_it_was_played_on(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "round-and-back.musicxml", &[]);
        table.cx.executor().allow_parking();
        let store = table.sessions();
        let file = fixture("round-and-back.musicxml");
        let loaded = super::load_by(&file, true, None, |_, _| Ok(engraved(&file))).unwrap();
        table.screen.update(table.cx, |screen, cx| {
            screen.sessions = Some(store);
            screen.ready(loaded, 0., false, cx);
        });
        let (key, velocity, at) = (60, 90, Instant::now());
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.key(Played { key, velocity, at }, cx));
        let about = table.sessions_played().pop().map(|it| it.about);
        let expected = sessions::About {
            piece: table.id.clone(),
            file: library::sum(&std::fs::read(&file).unwrap()),
            bars: ["1", "2", "1", "2", "3"].map(String::from).into(),
            written: vec![0, 1, 0, 1, 2],
        };
        assert_eq!(about, Some(expected));
    }

    /// Half a minute of sixty-four notes a second, on both hands.
    fn dense() -> Timeline {
        let notes = (0..240_u32).flat_map(|at| {
            let keys = [(Hand::Right, 72), (Hand::Left, 40)];
            let keys = keys.into_iter().flat_map(move |(hand, key)| {
                (0..4_u8).map(move |finger| (hand, key + finger * 2 + (at % 2) as u8))
            });
            keys.map(move |(hand, key)| Note {
                key,
                velocity: 90,
                on_ms: f64::from(at) * 125.,
                off_ms: f64::from(at) * 125. + 100.,
                hand,
                part: 0,
                measure: 0,
                element: None,
            })
        });
        let measures = (0..15).map(|at| f64::from(at) * MEASURE).collect();
        Timeline::new(notes.collect(), measures, 30_000.)
    }

    /// Another window has its turn at the sessions for as long as keys are struck: were one to wait for
    /// the disk, it would until that turn is given up, which is only when no key comes for a minute.
    /// No time is compared: a slow machine only makes the test longer.
    #[gpui_kit::test]
    fn no_key_of_a_dense_piece_waits_for_a_disk_that_hangs(cx: &mut TestAppContext) {
        let (_folder, turn) = held();
        let mut table = Table::open_on(cx, &[], true, dense());
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Both, cx));
        table.cx.run_until_parked();
        table.cx.executor().allow_parking();
        let (struck, keys) = std::sync::mpsc::channel();
        let waited = std::thread::spawn(move || {
            let end = loop {
                if let Err(end) = keys.recv_timeout(Duration::from_secs(60)) {
                    break end;
                }
            };
            turn.unlock().unwrap();
            end == std::sync::mpsc::RecvTimeoutError::Timeout
        });
        // As [`Table::recorded`], but whoever waits for the turn never gives up before it comes.
        let store = table.sessions().waiting(Duration::from_secs(3_600));
        table.screen.update(table.cx, |screen, cx| {
            screen.sessions = Some(store);
            screen.record("aa".into(), Vec::new(), cx);
        });
        table.press("space");
        table.tick();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        let mut took = Vec::new();
        for (at, chord) in timeline.notes().chunks(8).enumerate() {
            table.go_to(chord[0].on_ms);
            for note in chord {
                let began = Instant::now();
                table.strike(note.key);
                took.push(began.elapsed());
                struck.send(()).ok();
            }
            if at == 0 {
                // What is played is written every two seconds: from here on, the recorder is stuck.
                std::thread::sleep(Duration::from_secs(3));
            }
            if at % 16 == 0 {
                table.tick();
            }
        }
        let past = table.sessions().past(&table.id, None, |ms| ms).unwrap();
        drop(struck);
        assert!(!waited.join().unwrap(), "a key waited for the disk");
        assert!(past.sessions.is_empty(), "the disk did not hang");
        // All that was judged is recorded once it can be.
        let said = transport.read_with(table.cx, |t, _| t.judged().unwrap().1.len());
        let sessions = table.sessions_played();
        SESSIONS.set(None);
        let kept: usize = sessions.iter().map(|it| it.notes.len()).sum();
        assert_eq!(kept, said);
        // Only said, past the harness, which keeps what a test that passes prints.
        took.sort_unstable();
        let mean = took.iter().sum::<Duration>() / took.len() as u32;
        let (slow, worst) = (took[took.len() * 99 / 100], took[took.len() - 1]);
        let line = format!(
            "sessions: a key of a dense piece takes {mean:?}, on a disk that hangs \
             (99 % within {slow:?}, at worst {worst:?})\n"
        );
        std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes()).unwrap();
    }

    /// What each key of a few chords of [`dense`] has worked out, all of it handled and the window redrawn,
    /// what is played being recorded: the piece going on, or waiting for the player (`wait`).
    fn work_of_the_keys(cx: &mut TestAppContext, wait: bool) {
        let mut table = Table::open_on(cx, &[], true, dense());
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| {
            t.set_playing(Playing::Both, cx);
            t.set_wait(wait, cx);
        });
        table.cx.run_until_parked();
        let mut table = table.recorded();
        table.press("space");
        table.tick();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        if !wait {
            // Else the notes come down between two keys, and those around are others.
            table.clock().hold_time();
        }
        let mut hands = 0;
        for (at, chord) in timeline.notes().chunks(8).enumerate().take(5) {
            table.go_to(chord[0].on_ms);
            // Until the hands are there, their poses worked out.
            table.settle();
            table.settle();
            let (last, others) = chord.split_last().unwrap();
            let first = falling::work_done();
            assert!(first.fingers > 0, "no finger before the chord {at}");
            hand_view::testing::poses_worked();
            for note in others {
                table.strike(note.key);
                table.cx.run_until_parked();
                let once = falling::Work {
                    paints: 1,
                    fingers: 0,
                };
                let key = format!("the key {} of the chord {at}", note.key);
                assert_eq!(hand_view::testing::poses_worked(), 0, "{key}");
                assert_eq!(falling::work_done(), once, "{key}");
            }
            hands += table.screen.read_with(table.cx, |screen, _| {
                let over = screen.hands_over.as_ref().expect("the hands are shown");
                let drawn = over.drawn.iter();
                drawn.filter(|hand| hand.frame.hand > 0.).count()
            });
            // With the wait, it sends the hands to the next chord.
            table.strike(last.key);
        }
        assert!(hands > 0, "no hand was drawn");
        table.tick();
        let sessions = table.sessions_played();
        let recorded: usize = sessions.iter().map(|it| it.notes.len()).sum();
        assert!(recorded > 0, "nothing was recorded");
    }

    #[gpui_kit::test]
    fn a_key_works_out_no_pose_nor_finger_s_place_again(cx: &mut TestAppContext) {
        work_of_the_keys(cx, false);
    }

    #[gpui_kit::test]
    fn a_key_waited_for_works_out_no_pose_nor_finger_s_place_again(cx: &mut TestAppContext) {
        work_of_the_keys(cx, true);
    }

    /// A piece off its ladder, both hands the player's, whose best score at full speed was 10 when
    /// it was opened.
    fn off_the_ladder(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = Table::open(cx, &[], true);
        table.store.record(&table.id, scored(10)).unwrap();
        let known = table.store.load(&table.id);
        table
            .screen
            .update(table.cx, |screen, _| screen.progress = known);
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Both, cx));
        // It is kept before anything is made to fail.
        table.cx.run_until_parked();
        table
    }

    /// A whole run at full speed that scored `score`, and earned every star.
    fn scored(score: u64) -> Run {
        Run {
            at: 1_700_000_000,
            speed: 100,
            score,
            accuracy: Some(95),
            best_combo: 12,
            stars: 3,
            waited: false,
            aided: false,
            whole: true,
            both: Some(true),
        }
    }

    /// Whether the run played says a new best score, another window having scored `other` since
    /// the piece was opened; and the best score kept.
    fn new_best_after(cx: &mut TestAppContext, other: u64) -> (bool, u64) {
        let mut table = off_the_ladder(cx);
        table.store.record(&table.id, scored(other)).unwrap();
        table.play_to_the_end(|_| {});
        let outcome = table.screen.read_with(table.cx, |screen, _| screen.outcome);
        let kept = table.store.load(&table.id);
        assert_eq!(kept.history.len(), 3);
        (outcome.expect("the run is kept").new_best, kept.best[&100])
    }

    #[gpui_kit::test]
    fn a_run_is_kept_with_its_hands_its_bars_and_its_session(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx).recorded();
        table.play_to_the_end(|_| {});
        table.cx.run_until_parked();
        let progress = table.store.load(&table.id);
        assert_eq!(progress.history.len(), 2);
        let how = progress.how(1);
        let sessions = table.sessions_played();
        assert_eq!(sessions.len(), 1);
        let judged = sessions[0].notes.iter().filter(|it| it.grade.is_some());
        let bars = sessions[0].about.bars_of(judged.map(|it| it.measure));
        assert!(!bars.is_empty());
        let hands = Playing::Both;
        assert_eq!(how, Some(crate::progress::How { hands, bars }));
        let ended: Vec<u64> = sessions[0].runs.iter().map(|(_, ended)| *ended).collect();
        assert_eq!(ended, [progress.history[1].at]);
        assert!(sessions[0].end.is_some());
    }

    #[gpui_kit::test]
    fn a_step_passed_and_notes_read_are_kept_with_their_time(cx: &mut TestAppContext) {
        let before = crate::progress::now_ms();
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.read(|note| note.key > 77);
        table
            .screen
            .update(table.cx, |screen, cx| screen.keep_step("5-8", 0, cx));
        table.cx.run_until_parked();
        let kept = table.store.load(&table.id);
        let then = before..=crate::progress::now_ms();
        let is_then = |at: Option<u64>| at.is_some_and(|at| then.contains(&at));
        assert!(is_then(kept.step_at("5-8", 0)), "the step has its time");
        let read = kept.reading_at("1-4", "right");
        assert!(is_then(read), "the notes have theirs");
    }

    #[gpui_kit::test]
    fn a_run_under_another_window_s_best_is_no_new_best(cx: &mut TestAppContext) {
        assert_eq!(new_best_after(cx, 1_000_000), (false, 1_000_000));
    }

    #[gpui_kit::test]
    fn a_run_over_another_window_s_best_is_a_new_best(cx: &mut TestAppContext) {
        let (new_best, kept) = new_best_after(cx, 20);
        assert!(new_best && kept > 20, "{kept}");
    }

    /// The days of the window opened next, kept in `home`, a goal of `goal` minutes set.
    fn days(home: &Path, goal: u32, cx: &mut TestAppContext) -> (Entity<Daily>, FakeClock) {
        let (store, clock) = (Store::at(home), FakeClock::at(18));
        let given = clock.clock();
        let daily = cx.new(|cx| Daily::new(Some(store), given, || true, cx));
        cx.run_until_parked();
        daily.update(cx, |daily, cx| daily.set_goal(goal, cx));
        cx.run_until_parked();
        cx.update(|cx| daily::share(daily.clone(), cx));
        (daily, clock)
    }

    /// Nothing says so before, on a pause no more than while it plays.
    #[gpui_kit::test]
    fn the_goal_is_said_at_the_end_of_a_run_alone(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (daily, clock) = days(home.path(), 5, cx);
        let mut table = off_the_ladder(cx);
        let strike = |table: &mut Table<'_>, velocity: u8| {
            let at = Instant::now();
            table.screen.update(table.cx, |screen, cx| {
                let key = 21;
                screen.on_played(Played { key, velocity, at }, cx);
            });
        };
        assert!(!table.says("0 of 5 min today"));
        table.press("space");
        table.tick();
        // The goal is reached while the piece plays: nothing says so.
        for _ in 0..30 {
            strike(&mut table, 80);
            strike(&mut table, 0);
            clock.pass(10);
        }
        table.tick();
        let reached = "Goal reached: 5 min today";
        assert!(table.playing() && !table.says(reached));
        let today = daily.read_with(table.cx, |daily, _| daily.today());
        assert!(today.as_ref().unwrap().1);
        table.press("space");
        table.tick();
        assert!(!table.playing() && !table.says(reached));
        // Left open, or its keys let go: none struck, no time.
        for _ in 0..60 {
            strike(&mut table, 0);
            clock.pass(10);
        }
        table.tick();
        let now = daily.read_with(table.cx, |daily, _| daily.today());
        assert_eq!(now, today);
        table.play_to_the_end(|_| {});
        assert!(table.has("end-today"));
    }

    #[gpui_kit::test]
    fn minutes_not_saved_are_said_after_what_the_piece_lost(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (daily, clock) = days(home.path(), 5, cx);
        let newer = r#"{"version":2,"goal":5}"#;
        std::fs::write(home.path().join("progress/daily.json"), newer).unwrap();
        let mut table = off_the_ladder(cx);
        daily.update(table.cx, |daily, cx| {
            daily.open(cx);
            daily.key();
        });
        clock.pass(20);
        table.cx.executor().advance_clock(Duration::from_secs(1));
        table.tick();
        assert!(table.says("Your minutes are not saved yet: update Gamme."));
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![(Unsaved::Run, "This run was not saved.".into())];
            cx.notify();
        });
        table.tick();
        assert!(table.says("This run was not saved."));
    }

    /// A progress file this version does not write.
    const NEWER: &str = r#"{"version":2,"stars":1}"#;

    #[gpui_kit::test]
    fn a_run_not_saved_is_said_and_the_piece_is_played_again(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        let file = table.progress_file();
        std::fs::write(&file, NEWER).unwrap();
        table.play_to_the_end(|_| {});
        assert!(table.has("play-end") && !table.has("end-new-best"));
        assert!(table.says("This run was not saved: update Gamme, then play it again."));
        let transport = table.transport();
        assert!(transport.read_with(table.cx, |t, _| t.end().is_some_and(|(_, shown)| shown)));
        let outcome = table.screen.read_with(table.cx, |screen, _| screen.outcome);
        assert_eq!(outcome, None, "nothing is said of what was not saved");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), NEWER);

        transport.update(table.cx, |t, cx| t.play_again(cx));
        table.tick();
        assert!(table.playing() && table.has("play-unsaved"));
    }

    /// The page is about the run: what is said there is that it is lost, whatever failed after it.
    #[gpui_kit::test]
    fn the_end_says_the_run_is_not_saved_before_anything_else(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.play_to_the_end(|_| {});
        assert!(!table.has("play-unsaved"));
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![
                (Unsaved::Run, "This run was not saved.".into()),
                (Unsaved::Step, "This step is not saved yet.".into()),
            ];
            cx.notify();
        });
        table.tick();
        assert_eq!(table.label("play-unsaved"), "This run was not saved.");
    }

    #[gpui_kit::test]
    fn the_end_of_a_piece_out_of_the_library_says_nothing_is_kept(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], false);
        // A file opens to be listened to: with nothing his to play, no run would end.
        table.click("transport-hands-both");
        table.play_to_the_end(|_| {});
        assert!(table.has("play-end") && !table.has("end-new-best"));
        assert!(table.has("play-unsaved"), "it says so");
        let said = "This piece is not in your library: nothing is kept of it.";
        assert_eq!(table.label("play-unsaved"), said);
    }

    #[gpui_kit::test]
    fn a_run_with_nowhere_to_keep_it_says_so_and_no_best(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table
            .screen
            .update(table.cx, |screen, _| screen.store = None);
        table.play_to_the_end(|_| {});
        assert!(table.has("play-end") && !table.has("end-new-best"));
        let said = table.label("play-unsaved");
        assert!(said.starts_with("This run was not saved"), "{said}");
    }

    #[gpui_kit::test]
    fn a_step_not_saved_is_said_until_one_is_and_the_ladder_goes_on(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 7)], true);
        let file = table.progress_file();
        let before = std::fs::read(&file).unwrap();
        std::fs::write(&file, NEWER).unwrap();
        table.press("space");
        for _ in 0..3 {
            assert!(!table.has("play-unsaved"));
            table.run(false);
        }
        assert!(table.says("Bars 5 to 8 learned"));
        assert!(table.says("This step is not saved yet: update Gamme, then go on."));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), NEWER);

        // He goes on, and what comes next is saved again.
        table.press("space");
        table.run(false);
        assert!(table.playing() && table.has("play-unsaved"));
        assert_eq!(table.clean(), 1);
        std::fs::write(&file, before).unwrap();
        for _ in 0..2 {
            table.run(false);
        }
        let ladder = table.store.load(&table.id).ladder;
        assert!(ladder.contains_key("1-8"));
        assert!(ladder["5-8"].contains(&7), "the one that failed too");
        assert!(!table.has("play-unsaved"));
    }

    #[test]
    fn what_is_not_saved_says_what_to_do_about_it() {
        use std::io::{Error, ErrorKind};
        let ours = |kind| Error::new(kind, "said");
        for (what, error, said) in [
            (
                Unsaved::Run,
                ours(ErrorKind::TimedOut),
                "This run was not saved: close the other Gamme window, then play it again.",
            ),
            (
                Unsaved::Step,
                ours(ErrorKind::Unsupported),
                "This step is not saved yet: update Gamme, then go on.",
            ),
            // No space left, then an operation the disk has not: the system's.
            (
                Unsaved::Hands,
                Error::from_raw_os_error(28),
                "These hands were not saved: check your disk, then change one again.",
            ),
            (
                Unsaved::Run,
                Error::from_raw_os_error(95),
                "This run was not saved: check your disk, then play it again.",
            ),
            (
                Unsaved::Practice,
                Error::from_raw_os_error(28),
                "This practice choice was not saved: check your disk, then choose again.",
            ),
            (
                Unsaved::Step,
                ours(ErrorKind::InvalidData),
                "This step is not saved yet: this piece's progress file is damaged.",
            ),
        ] {
            assert_eq!(what.said(&error, &Anew::Add), said);
            // Where the piece comes from is no matter: its own file is not what failed.
            assert_eq!(what.said(&error, &Anew::Unlisted), said);
        }
    }

    #[gpui_kit::test]
    fn each_kind_not_saved_is_said_until_it_is(cx: &mut TestAppContext) {
        let table = Table::open(cx, &[], true);
        table.screen.update(table.cx, |screen, _| {
            let said = |screen: &PlayScreen| screen.unsaved.last().map(|(what, _)| *what);
            for what in [Unsaved::Hands, Unsaved::Step] {
                screen.unsaved.push((what, "not saved".into()));
            }
            assert_eq!(said(screen), Some(Unsaved::Step));
            screen.saved(Unsaved::Step);
            assert_eq!(said(screen), Some(Unsaved::Hands), "still true");
            screen.saved(Unsaved::Hands);
            assert_eq!(said(screen), None);
        });
    }

    #[gpui_kit::test]
    fn a_damaged_progress_file_is_not_one_of_a_newer_gamme(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        let file = table.progress_file();
        let damaged = r#"{"version":"?","stars":1}"#;
        std::fs::write(&file, damaged).unwrap();
        table.play_to_the_end(|_| {});
        assert!(table.says("This run was not saved: this piece's progress file is damaged."));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
    }

    #[gpui_kit::test]
    fn a_practice_choice_not_saved_is_said_until_one_is(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.cx.run_until_parked();
        assert!(!table.has("play-unsaved"));
        // The piece's metadata is away: nothing can be written in it.
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        let away = table.home.path().join("piece.json");
        std::fs::rename(&metadata, &away).unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add this piece again; its hands and practice \
                 are lost."
        ));
        assert_eq!(table.played().0, Playing::Both.next(), "in use");

        std::fs::rename(&away, &metadata).unwrap();
        table.press("h");
        assert!(!table.has("play-unsaved"));
        let library = Library::at(table.home.path().join("library"));
        let kept = library.list().remove(0).practice.unwrap().playing;
        assert_eq!(kept, Playing::Both.next().next());
    }

    /// What is lost once the piece is added again, and only that.
    #[gpui_kit::test]
    fn a_damaged_piece_says_what_adding_it_again_loses(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.press("h");
        let library = Library::at(table.home.path().join("library"));
        library.set_hands(&table.id, &[PartHand::Left]).unwrap();
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        let text = std::fs::read_to_string(&metadata).unwrap();
        // The title only is damaged, then all of it.
        std::fs::write(&metadata, text.replacen("\"title\"", "\"tit", 1)).unwrap();
        table.press("h");
        assert!(
            table.says(
                "This practice choice was not saved: add this piece again, then choose again."
            )
        );
        let without = text
            .replacen("\"title\"", "\"tit", 1)
            .replacen("\"practice\"", "\"prac", 1);
        std::fs::write(&metadata, without).unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add this piece again; its practice may be lost."
        ));
        std::fs::write(&metadata, "not json").unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add this piece again; its hands and practice may \
             be lost."
        ));
        assert_eq!(std::fs::read_to_string(&metadata).unwrap(), "not json");
    }

    /// The piece on `table` comes from a repository of this name, which is here: its folder.
    fn downloaded_from(table: &mut Table<'_>, name: &str) -> std::path::PathBuf {
        use crate::library::{id_of, sum};
        let address = "https://example.org/etudes/";
        let id = id_of(&sum(address.as_bytes()));
        let folder = table.home.path().join("repositories").join(&id);
        std::fs::create_dir_all(&folder).unwrap();
        let about = format!(r#"{{"address":"{address}","added_at":1,"read_at":null}}"#);
        std::fs::write(folder.join("about.json"), about).unwrap();
        table.screen.update(table.cx, |screen, _| {
            let (_, piece) = screen.opening.library.as_mut().unwrap();
            piece.source = Some(crate::library::Source {
                repository: id,
                repository_name: name.into(),
                key: "1".into(),
                level: Some(1),
                origin: "Written for this list".into(),
                licence: "CC0 1.0".into(),
                credit: None,
                sha256: "0".repeat(64),
            });
        });
        folder
    }

    /// It is not in the list, and what the player does then depends on where it came from.
    #[gpui_kit::test]
    fn a_damaged_piece_that_was_downloaded_is_to_be_downloaded_again(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        downloaded_from(&mut table, "Example Études");
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        std::fs::write(&metadata, "not json").unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: download this piece again; its hands and practice \
             may be lost."
        ));
        std::fs::remove_file(&metadata).unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: download this piece again; its hands and practice \
             are lost."
        ));
    }

    /// The list kept in the folder of a repository, with this one piece in it, its file's sum all of
    /// this digit: [`downloaded_from`]'s is all zeros.
    fn lists(repository: &Path, key: &str, digit: &str) {
        let list = format!(
            r#"{{"format":1,"name":"Example Études","pieces":[{{"id":"{key}","title":"Study",
            "source":"Written for this list","licence":"CC0 1.0","file":"study.mid","bytes":9,
            "sha256":"{}"}}]}}"#,
            digit.repeat(64)
        );
        std::fs::write(repository.join("list.json"), list).unwrap();
    }

    /// Its repository is here and its list, read since, has it no more: it is not downloaded again.
    #[gpui_kit::test]
    fn a_damaged_piece_no_longer_listed_is_not_to_be_downloaded_again(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        let repository = downloaded_from(&mut table, "Example Études");
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        let text = std::fs::read_to_string(&metadata).unwrap();
        let unlisted = "This practice choice was not saved: this piece's repository no longer lists \
                        it; if you have its file, add it as a new piece.";
        lists(&repository, "2", "1");
        // Some of it is damaged, all of it, then it is gone: nothing of it comes back.
        std::fs::write(&metadata, text.replacen("\"title\"", "\"tit", 1)).unwrap();
        table.press("h");
        assert!(table.says(unlisted));
        std::fs::write(&metadata, "not json").unwrap();
        table.press("h");
        assert!(table.says(unlisted));
        std::fs::remove_file(&metadata).unwrap();
        table.press("h");
        assert!(table.says(unlisted));

        // A new file of it is still it.
        lists(&repository, "1", "1");
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: download this piece again; its hands and practice \
             are lost."
        ));
    }

    /// Its repository gave it another id: the same file is there to download, as another piece.
    #[gpui_kit::test]
    fn a_damaged_piece_listed_under_another_id_is_to_be_downloaded_as_a_new_one(
        cx: &mut TestAppContext,
    ) {
        let mut table = off_the_ladder(cx);
        let repository = downloaded_from(&mut table, "Example Études");
        lists(&repository, "2", "0");
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        let text = std::fs::read_to_string(&metadata).unwrap();
        let anew = "This practice choice was not saved: this piece's repository now lists it as \
                    another one; download it as a new piece.";
        // Some of it is damaged, all of it, then it is gone: nothing of it comes back.
        std::fs::write(&metadata, text.replacen("\"title\"", "\"tit", 1)).unwrap();
        table.press("h");
        assert!(table.says(anew));
        std::fs::write(&metadata, "not json").unwrap();
        table.press("h");
        assert!(table.says(anew));
        std::fs::remove_file(&metadata).unwrap();
        table.press("h");
        assert!(table.says(anew));
    }

    /// The player had imported the very file before it was downloaded: added again, it is this piece.
    #[gpui_kit::test]
    fn a_damaged_piece_no_longer_listed_that_was_imported_is_to_be_added_again(
        cx: &mut TestAppContext,
    ) {
        let mut table = off_the_ladder(cx);
        let repository = downloaded_from(&mut table, "Example Études");
        lists(&repository, "2", "0");
        let sum = format!("{}{}", table.id, "0".repeat(40));
        table.screen.update(table.cx, |screen, _| {
            let (_, piece) = screen.opening.library.as_mut().unwrap();
            piece.source.as_mut().unwrap().sha256 = sum;
        });
        let metadata = table.home.path().join("library").join(&table.id);
        std::fs::write(metadata.join("piece.json"), "not json").unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add this piece again; its hands and practice may \
             be lost."
        ));
    }

    /// Its repository was removed while the piece was open, say: nothing can be downloaded from it.
    #[gpui_kit::test]
    fn a_damaged_piece_whose_repository_is_gone_says_which_one_to_add_back(
        cx: &mut TestAppContext,
    ) {
        let mut table = off_the_ladder(cx);
        let repository = downloaded_from(&mut table, "Example Études");
        table.press("h");
        let library = Library::at(table.home.path().join("library"));
        library.set_hands(&table.id, &[PartHand::Left]).unwrap();
        let metadata = table.home.path().join("library").join(&table.id);
        let metadata = metadata.join("piece.json");
        let text = std::fs::read_to_string(&metadata).unwrap();
        std::fs::remove_dir_all(repository).unwrap();

        std::fs::write(&metadata, text.replacen("\"title\"", "\"tit", 1)).unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add the repository “Example Études” back, download \
             this piece again, then choose again."
        ));
        std::fs::write(&metadata, "not json").unwrap();
        table.press("h");
        assert!(table.says(
            "This practice choice was not saved: add the repository “Example Études” back, then \
             download this piece again; its hands and practice may be lost."
        ));
        // A name that says nothing, and one that passes for Gamme's, whose own is always here.
        for name in ["", "Gamme's pieces"] {
            table.screen.update(table.cx, |screen, _| {
                let (_, piece) = screen.opening.library.as_mut().unwrap();
                piece.source.as_mut().unwrap().repository_name = name.into();
            });
            table.press("h");
            assert!(
                table.says(
                    "This practice choice was not saved: add its repository back, then download \
                     this piece again; its hands and practice may be lost."
                ),
                "{name:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_time_played_not_saved_for_another_window_is_said_until_it_is(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.screen.update(table.cx, |screen, _| {
            let (library, _) = screen.opening.library.as_mut().unwrap();
            *library = library.clone().waiting(Duration::from_millis(50));
        });
        let library = Library::at(table.home.path().join("library"));
        let before = library.list().remove(0).last_played;
        let other = std::fs::File::open(table.home.path().join("library")).unwrap();
        other.lock().unwrap();
        table.press("space");
        table.tick();
        assert!(table.playing());
        let said = "The last time played was not saved: close the other Gamme window, then play it \
                    again.";
        assert!(table.says(said));
        assert_eq!(library.list().remove(0).last_played, before);

        // Paused, it stays said; played again, it is written.
        other.unlock().unwrap();
        table.press("space");
        table.tick();
        assert!(!table.playing() && table.says(said));
        table.press("space");
        table.tick();
        assert!(table.playing() && !table.has("play-unsaved"));
        assert!(library.list().remove(0).last_played > before);
    }

    /// A store nothing can be written in: its folder's place is a file's.
    fn unwritable(table: &Table<'_>) -> Store {
        let state = table.home.path().join("not-a-folder");
        std::fs::write(&state, "").unwrap();
        Store::at(&state)
    }

    /// The run that ended last kept again in each of `stores`, all of them on their way at once.
    fn runs_kept_at_once(table: &mut Table<'_>, stores: [Store; 2]) {
        let transport = table.transport();
        let summary = transport.read_with(table.cx, |t, _| t.end().unwrap().0.clone());
        table.screen.update(table.cx, |screen, cx| {
            for store in stores {
                screen.store = Some(store);
                screen.keep_run(&summary, &sessions::Over::unrecorded(), cx);
            }
        });
        table.cx.run_until_parked();
    }

    /// Whichever is heard first: each iteration has an order of its own.
    #[gpui_kit::test(iterations = 12)]
    fn a_failure_heard_after_a_newer_run_is_saved_is_not_said(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.play_to_the_end(|_| {});
        let stores = [unwritable(&table), table.store.clone()];
        runs_kept_at_once(&mut table, stores);
        assert!(!table.has("play-unsaved"));
    }

    #[gpui_kit::test(iterations = 12)]
    fn a_run_not_saved_is_said_though_an_older_one_is_heard_saved_after(cx: &mut TestAppContext) {
        let mut table = off_the_ladder(cx);
        table.play_to_the_end(|_| {});
        let stores = [table.store.clone(), unwritable(&table)];
        runs_kept_at_once(&mut table, stores);
        assert!(table.says("This run was not saved: check your disk, then play it again."));
    }

    #[gpui_kit::test(iterations = 12)]
    fn a_step_heard_not_saved_once_it_is_is_not_said(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        let stores = [unwritable(&table), table.store.clone()];
        table.screen.update(table.cx, |screen, cx| {
            for (step, store) in (0..).zip(stores) {
                screen.store = Some(store);
                screen.keep_step("1-4", step, cx);
            }
        });
        table.cx.run_until_parked();
        assert_eq!(table.store.load(&table.id).ladder["1-4"].len(), 2);
        assert!(!table.has("play-unsaved"));
    }

    /// What is not saved once the piece is left is said where he is.
    #[gpui_kit::test]
    fn what_is_not_saved_is_said_after_the_piece_is_left(cx: &mut TestAppContext) {
        let table = Table::open(cx, &[], true);
        let stores = [unwritable(&table)];
        let said = said_once_left(table, stores);
        assert_eq!(said.len(), 1, "{said:?}");
        let why = "This step was not saved: check your disk, then play it again.";
        assert!(said[0].ends_with(why), "{said:?}");
    }

    #[gpui_kit::test(iterations = 12)]
    fn a_step_saved_with_the_next_is_not_said_once_the_piece_is_left(cx: &mut TestAppContext) {
        let table = Table::open(cx, &[], true);
        let stores = [unwritable(&table), table.store.clone()];
        let said = said_once_left(table, stores);
        assert!(said.is_empty(), "{said:?}");
    }

    /// What the toasts say of a piece left at once after a step was passed for each of `stores`.
    fn said_once_left<const N: usize>(table: Table<'_>, stores: [Store; N]) -> Vec<String> {
        table.screen.update(table.cx, |screen, cx| {
            for (step, store) in (0..).zip(stores) {
                screen.store = Some(store);
                screen.keep_step("1-4", step, cx);
            }
        });
        let Table { screen, cx, .. } = table;
        let left = screen.downgrade();
        let toasts = cx.update(|window, cx| window.replace_root(cx, |_, cx| ToastStack::new(cx)));
        drop(screen);
        cx.run_until_parked();
        assert!(left.upgrade().is_none(), "the screen is gone");
        toasts.read_with(cx, |toasts, _| {
            let lines = toasts.toasts().map(|toast| {
                let detail = toast.second_line().unwrap_or_default();
                format!("{} {detail}", toast.title())
            });
            lines.collect()
        })
    }

    #[gpui_kit::test]
    fn what_a_crash_left_of_a_piece_s_metadata_goes_when_it_is_played(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        let folder = table.home.path().join("library").join(&table.id);
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let (ended, alive) = (ended.id(), std::process::id());
        let leave = |name: String, hours: u64| {
            let path = folder.join(name);
            std::fs::write(&path, "half").unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            let age = Duration::from_secs(hours * 60 * 60);
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
            path
        };
        let gone = [
            leave(format!(".piece.json.{ended}.0.new"), 48),
            leave(format!(".piece.json.{ended}.17.new"), 48),
        ];
        let kept = [
            // Its process is still there, however long it takes.
            leave(format!(".piece.json.{alive}.900.new"), 48),
            // Written today: its process may be one of another machine.
            leave(format!(".piece.json.{ended}.1.new"), 5),
            // Not named as Gamme's are.
            leave(format!("piece.json.{ended}.0.new"), 48),
            leave(format!("notes.{ended}.tmp"), 48),
            leave(format!(".piece.json.{ended}.new"), 48),
            leave(format!(".piece.json.{ended}.+1.new"), 48),
            leave(format!(".piece.json.{ended}.0.1.new"), 48),
            leave(format!(".notes.json.{ended}.0.new"), 48),
            leave(format!(".piece.json.{ended}.0"), 48),
        ];
        table.press("space");
        table.tick();
        assert!(table.playing());
        for path in gone {
            assert!(!path.exists(), "{}", path.display());
        }
        for path in kept {
            assert!(path.exists(), "{}", path.display());
        }
        let library = Library::at(table.home.path().join("library"));
        assert!(library.list().remove(0).last_played.is_some());
    }

    #[gpui_kit::test]
    fn what_is_not_saved_has_room_to_be_read_in_a_narrow_window(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.resize(700., 560.);
        let sizes = |table: &mut Table<'_>| {
            let (score, transport) = (table.bounds("score-scroll"), table.bounds("transport"));
            (score.size, transport)
        };
        let before = sizes(&mut table);
        let said = longest();
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![(Unsaved::Run, said.into())];
            cx.notify();
        });
        table.settle();
        let said = table.bounds("play-unsaved");
        assert!(said.size.width >= px(400.), "{said:?}");
        assert!(said.right() <= px(700.), "{said:?}");
        // The falling notes give it its room.
        assert_eq!(sizes(&mut table), before);
    }

    /// Not only its room: how many lines the whole of it takes there. The letters of the tests are
    /// wider than those of the window.
    #[gpui_kit::test]
    fn what_is_not_saved_is_read_to_its_end_at_every_size(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        for (width, height) in [(900., 560.), (1000., 700.), (1100., 700.)] {
            table.resize(width, height);
            let said = SharedString::from(longest());
            table.screen.update(table.cx, |screen, cx| {
                screen.unsaved = vec![(Unsaved::Run, said.clone())];
                cx.notify();
            });
            table.settle();
            let room = table.bounds("play-unsaved").size.width;
            let lines = lines_of(&mut table, said, room);
            assert!(lines <= 2, "{lines} lines in {room:?} at {width}");
        }
    }

    /// How many lines the whole of `said` takes in a `room` as wide.
    fn lines_of(table: &mut Table<'_>, said: SharedString, room: Pixels) -> usize {
        table.cx.update(|window, _| {
            let run = window.text_style().to_run(said.len());
            let size = px(gpui_design_system::typography::BODY);
            let shaped = window
                .text_system()
                .shape_text(said, size, &[run], Some(room), None);
            shaped.unwrap()[0].wrap_boundaries().len() + 1
        })
    }

    /// What is not saved of a piece whose repository, named by about the longest address there can
    /// be, is gone.
    fn at_a_long_address() -> SharedString {
        let typed = format!("scores.example.org/{}", "piano-studies/".repeat(33));
        let address = crate::repository::Address::parse(&typed).unwrap();
        let anew = Anew::Download(Needs::Repository(Some(address.short().into())));
        let gone = std::io::Error::new(std::io::ErrorKind::NotFound, "no such piece");
        Unsaved::Practice.said(&gone, &anew).into()
    }

    /// The address and what is to be done after it, with the piece still there under them.
    #[gpui_kit::test]
    fn a_very_long_address_is_read_to_its_end_in_a_narrow_window(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.resize(900., 560.);
        let long = at_a_long_address();
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![(Unsaved::Practice, long.clone())];
            cx.notify();
        });
        table.settle();
        let said = table.bounds("play-unsaved");
        let lines = lines_of(&mut table, long, said.size.width);
        assert!(lines > 2, "{lines} lines");
        assert!(
            said.size.height >= px(15.) * lines as f32,
            "{lines} lines in {said:?}"
        );
        let (score, transport) = (table.bounds("score-scroll"), table.bounds("transport"));
        assert!(said.right() <= px(900.), "{said:?}");
        assert!(said.bottom() <= score.top(), "{said:?} over {score:?}");
        assert!(score.size.height >= px(60.), "{score:?}");
        assert!(transport.bottom() <= px(560.), "{transport:?}");
    }

    /// A repository whose list takes Gamme's name is named by its address, which is all there is to
    /// add it back with.
    #[test]
    fn a_repository_named_by_its_address_is_said_whole() {
        let address = "scores.example.org/someone/piano-studies/pieces";
        let anew = Anew::Download(Needs::Repository(Some(address.into())));
        let said = anew.then(None);
        assert!(said.contains(&format!("“{address}”")), "{said}");
    }

    /// A long sentence: a damaged piece whose repository, of a long name, is gone.
    fn longest() -> String {
        let anew = Anew::Download(Needs::Repository(Some("Études ".repeat(11))));
        let gone = std::io::Error::new(std::io::ErrorKind::NotFound, "no such piece");
        let said = Unsaved::Practice.said(&gone, &anew);
        assert!(said.contains("Étud…” back, then"), "{said}");
        // As a damaged one says it, which is a little longer.
        said.replace("are lost", "may be lost")
    }

    /// Under the sentence, where one line is too short.
    #[gpui_kit::test]
    fn what_is_not_saved_of_a_midi_file_has_two_lines_in_a_narrow_window(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.resize(700., 560.);
        let mut height = |said: String| {
            table.screen.update(table.cx, |screen, cx| {
                screen.unsaved = vec![(Unsaved::Run, said.into())];
                cx.notify();
            });
            table.settle();
            table.bounds("play-unsaved").size.height
        };
        let one = height("Not saved.".into());
        assert_eq!(height(longest()), one * 2.);
        assert!(height(at_a_long_address().to_string()) > one * 3., "whole");
    }

    /// A long sentence: the falling notes give way to it, not the score nor the controls.
    #[gpui_kit::test]
    fn what_is_not_saved_takes_no_room_from_the_score(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.resize(900., 560.);
        let (score, transport) = (table.bounds("score-scroll"), table.bounds("transport"));
        let said = longest();
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![(Unsaved::Run, said.into())];
            cx.notify();
        });
        table.settle();
        let said = table.bounds("play-unsaved");
        let now = table.bounds("score-scroll");
        assert!(
            said.right() <= px(900.) && said.bottom() <= now.top(),
            "{said:?} over {now:?}"
        );
        assert_eq!(now.size, score.size);
        assert_eq!(table.bounds("transport"), transport);
    }

    #[gpui_kit::test]
    fn hands_not_saved_are_said_and_stay_in_use(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let mut table = at_the_last_step(cx);
        table.resize(900., 560.);
        table.show_hands();
        table.settle();
        let transport = table.bounds("transport");
        // The piece's metadata is away: nothing can be written in it.
        let metadata = table.home.path().join("library").join(&table.id);
        let (metadata, away) = (
            metadata.join("piece.json"),
            table.home.path().join("piece.json"),
        );
        std::fs::rename(&metadata, &away).unwrap();
        table.click("play-hand-1-left");
        assert!(table.says(
            "These hands were not saved: add this piece again; its hands and practice are lost."
        ));
        assert_eq!(table.hands(), [Right, Left, Left], "in use");
        table.settle();
        assert_eq!(table.bounds("transport"), transport, "it stays");
        let (said, score) = (table.bounds("play-unsaved"), table.bounds("score-scroll"));
        assert!(
            said.bottom() <= score.top() && said.right() <= px(900.),
            "{said:?} over {score:?}"
        );
        assert!(score.size.height >= px(40.), "{score:?}");
        table.press("space");
        table.tick();
        assert!(table.playing());
        assert_eq!(table.hands(), [Right, Left, Left]);

        std::fs::rename(&away, &metadata).unwrap();
        table.click("play-hand-1-right");
        assert!(!table.has("play-unsaved"));
        assert_eq!(table.hands_kept(), Some(vec![Right, Right, Left]));
    }

    /// What a piece wholly learnt says of its notes before it is played whole.
    const BACK_WHOLE: &str = "You learned every part. The falling notes are shown in full.";

    /// A piece whose every step is passed, as it opens.
    fn wholly_learnt(cx: &mut TestAppContext) -> Table<'_> {
        let all: &[u32] = &[0, 1, 2, 3, 4, 5, 6, 7];
        let passed = [("1-4", all), ("5-8", all), ("1-8", all)];
        Table::open_fixture(cx, "three-staves.musicxml", &passed)
    }

    /// Alone, the falling notes are whole already, and the score alone plays without them.
    #[gpui_kit::test]
    fn the_notes_are_said_to_come_back_only_under_the_score(cx: &mut TestAppContext) {
        let mut table = wholly_learnt(cx);
        for (view, said) in [
            (View::Both, true),
            (View::Falling, false),
            (View::Score, false),
            (View::Both, true),
        ] {
            assert_eq!(table.screen.read_with(table.cx, |s, _| s.view), view);
            assert_eq!(table.says(BACK_WHOLE), said, "{view:?}");
            let whole = "Play the whole piece, both hands";
            assert_eq!(table.label("play-sentence"), whole, "{view:?}");
            table.press("v");
        }
    }

    /// The parts' hands hide the notes in a low window: they do not come back then.
    #[gpui_kit::test]
    fn the_notes_hidden_by_the_hands_are_not_said_to_come_back(cx: &mut TestAppContext) {
        let mut table = wholly_learnt(cx);
        table.show_hands();
        assert!(table.says(BACK_WHOLE), "room for both");
        table.resize(1100., 560.);
        assert!(!table.says(BACK_WHOLE));
        table.put_hands_away();
        assert!(table.says(BACK_WHOLE));
        table.show_hands();
        assert!(!table.says(BACK_WHOLE));
        table.resize(1100., 760.);
        assert!(table.says(BACK_WHOLE));
    }

    #[gpui_kit::test]
    fn the_whole_piece_is_in_reach_under_what_is_said_of_its_notes_in_a_low_window(
        cx: &mut TestAppContext,
    ) {
        let mut table = wholly_learnt(cx);
        for width in [1100., 900.] {
            table.resize(width, 560.);
            assert!(table.says(BACK_WHOLE));
            let (said, score) = (table.bounds("play-line"), table.bounds("score-scroll"));
            assert!(said.right() <= px(width), "{width}: {said:?}");
            assert!(said.bottom() <= score.top(), "{width}: {said:?} {score:?}");
            table.in_reach("transport-play", None);
        }
    }

    #[gpui_kit::test]
    fn a_learnt_piece_says_its_notes_come_back_before_it_is_played_whole(cx: &mut TestAppContext) {
        let mut table = wholly_learnt(cx);
        assert_eq!(table.strength(), 0.);
        assert!(table.says(BACK_WHOLE));
        table.click("transport-play");
        assert!(table.playing());
        assert_eq!(table.strength(), aid::FULL);
    }

    #[gpui_kit::test]
    fn a_learnt_midi_piece_has_no_notes_to_bring_back(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 8), ("1-8", 8)], true);
        assert!(table.says("You learned every part."));
        assert!(!table.says(BACK_WHOLE));
    }

    #[gpui_kit::test]
    fn a_midi_piece_never_fades(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 7)], true);
        table.press("space");
        assert_eq!(table.played(), (Playing::Both, 100, Some((4, 7))));
        assert_eq!(table.strength(), aid::FULL);
        assert!(!table.offers("more-bring-back"));
    }

    #[gpui_kit::test]
    fn the_notes_are_whole_off_the_ladder(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.click("rail-leave");
        table.press("space");
        table.tick();
        assert_eq!(table.strength(), aid::FULL);
        assert!(!table.offers("more-bring-back"));
        assert!(table.playing() && table.aided());
        table.click("play-guide");
        assert_eq!(table.strength(), 0.);
    }

    /// Nothing of the score moves when a hand changes: its pages, its zoom, its place, its cursor.
    /// The new player then leads it.
    #[gpui_kit::test]
    fn the_score_stays_as_it_is_when_a_hand_changes(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        let view = table.score_view();
        let score = view.read_with(table.cx, |view, _| view.score().clone());
        view.update(table.cx, |view, cx| view.zoom_key("-", cx));
        table.show_hands();
        let far = score.duration() * 0.9;
        table.clock().seek_ms(far);
        table.settle();
        let page = score.at(far).cursor.unwrap().page;
        assert!(page > 0, "another page than the first");
        let wide = table.lined_up(&score, 1100.);
        let before = table.bounds(("score-page", page));

        // At once, with no time to draw the pages again.
        table.click("play-hand-1-right");
        assert_eq!(table.hands(), [PartHand::Right, PartHand::Right]);
        assert_eq!(table.score_view(), view);
        assert_eq!(table.bounds(("score-page", page)), before);
        assert_eq!(table.lined_up(&score, 1100.), wide);
        assert!((table.clock().position_ms() - far).abs() < 1.);
        table.settle();
        assert_eq!(table.bounds(("score-page", page)), before);

        table.clock().seek_ms(0.);
        table.settle();
        assert_eq!(table.lined_up(&score, 1100.), wide);
    }

    /// Design §4.1: the last staff rests in measures 1 to 4, so the left hand has nothing there
    /// until the middle staff is given to it. Its step opens again and comes first; those passed,
    /// later ones included, stay passed.
    #[gpui_kit::test]
    fn a_step_passed_over_opens_again_when_its_hand_gets_a_staff(cx: &mut TestAppContext) {
        let steps: &[u32] = &[0, 3, 4];
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[("1-4", steps)]);
        let kept = table.store.load(&table.id).ladder;
        assert_eq!(kept["1-4"].iter().copied().collect::<Vec<_>>(), steps);
        table.stands_at("1-4", 6, "Right hand", "75 % speed");
        table.press("space");
        assert!(table.playing());

        table.show_hands();
        table.click("play-hand-1-left");
        assert!(!table.playing(), "nothing plays by itself");
        table.stands_at("1-4", 2, "Left hand", "Half speed");
        let rail = table.rail().unwrap();
        rail.read_with(table.cx, |rail, _| {
            let climb = &rail.coach().ladder().climbs()[0];
            let passed: Vec<u32> = (0..8).filter(|&step| climb.passed(step as usize)).collect();
            assert_eq!(passed, steps);
        });
        assert_eq!(table.store.load(&table.id).ladder, kept);
        table.press("space");
        assert_eq!(table.played(), (Playing::Left, 50, Some((0, 3))));

        // Given back, the step is passed over as before.
        table.click("play-hand-1-right");
        table.stands_at("1-4", 6, "Right hand", "75 % speed");
        assert_eq!(table.store.load(&table.id).ladder, kept);
    }

    /// A listing read before the hands were given does not bring the old ones back.
    #[test]
    fn the_hands_are_read_from_the_library_not_from_an_old_listing() {
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        let listed = library.import(&fixture("three-staves.musicxml")).unwrap();
        let opening = Opening::piece(library.clone(), listed.clone());
        assert_eq!(opening.hands(), None);
        let given = [PartHand::Right, PartHand::Left, PartHand::Left];
        library.set_hands(&listed.id, &given).unwrap();
        assert_eq!(opening.hands().as_deref(), Some(&given[..]));
    }

    #[gpui_kit::test]
    fn the_speed_goes_on_when_a_hand_changes(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.click("rail-leave");
        table.show_hands();
        table
            .transport()
            .update(table.cx, |t, cx| t.set_speed(75, cx));
        table.click("play-hand-1-left");
        assert_eq!(table.played().1, 75);
        // Under the ladder, which has its own, his is kept for when he leaves it.
        table.click("play-guide");
        table.press("space");
        assert_eq!(table.played().1, 50);
        table.show_hands();
        table.click("play-hand-1-right");
        table.click("rail-leave");
        assert_eq!(table.played().1, 75);
    }

    #[gpui_kit::test]
    fn a_midi_piece_keeps_its_hands_panel(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let mut table = Table::open_fixture(cx, "three-voices.mid", &[]);
        let guess = table.hands();
        assert_eq!(guess.len(), 3);
        assert_eq!(guess[0], Left, "the bass");
        table.show_hands();
        table.click("play-hand-0-right");
        let given = vec![Right, guess[1], guess[2]];
        assert_eq!(table.hands(), given);
        let home = table.leave();
        let mut table = Table::reopen(cx, home);
        assert_eq!(table.hands(), given);
        assert!(!table.has("score-scroll"));
    }

    #[gpui_kit::test]
    fn a_piece_whose_hands_were_never_given_opens_on_the_guess(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        assert_eq!(table.hands(), [Right, Right, Left]);
        table.stands_at("1-4", 1, "Right hand", "Half speed");
        assert!(table.has("score-scroll") && !table.has("play-hand-rows"));
        // Looking at the hands gives none.
        table.show_hands();
        assert!(table.has("play-hand-rows"));
        assert_eq!(table.hands_kept(), None);
    }

    /// On a window too low for the lines, they stop at their share of it and scroll.
    #[gpui_kit::test]
    fn the_hands_take_a_share_of_the_window_at_most(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-voices.mid", &[]);
        table.show_hands();
        table.cx.simulate_resize(size(px(900.), px(400.)));
        table.settle();
        let rows = table.bounds("play-hand-rows");
        assert!(rows.size.height <= px(81.), "{rows:?}");
        assert!(table.bounds("play-hand-2").bottom() > rows.bottom());
    }

    /// The panel comes between the sentence and the score: the step the player stands at is still in
    /// view over it.
    #[gpui_kit::test]
    fn the_step_practised_stays_in_view_when_the_hands_are_shown(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.settle();
        for size in [(1100., 760.), (900., 560.)] {
            table.resize(size.0, size.1);
            table.show_hands();
            table.settle();
            table.in_reach("play-step", None);
            let (step, rows) = (table.bounds("play-step"), table.bounds("play-hand-rows"));
            assert!(step.bottom() <= rows.top(), "{step:?} over {rows:?}");
            table.put_hands_away();
            table.in_reach("play-step", None);
        }
    }

    /// The panel takes from the score's height: the cursor of a piece paused is still in view.
    #[gpui_kit::test]
    fn the_cursor_stays_in_view_when_the_hands_are_shown(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        table.cx.simulate_resize(size(px(900.), px(560.)));
        let view = table.score_view();
        let score = view.read_with(table.cx, |view, _| view.score().clone());
        table.clock().seek_ms(score.duration() * 0.5);
        table.settle();
        table.lined_up(&score, 900.);
        for shown in [true, false] {
            match shown {
                true => table.show_hands(),
                false => table.put_hands_away(),
            }
            table.settle();
            table.lined_up(&score, 900.);
        }
    }

    #[gpui_kit::test]
    fn the_hands_leave_their_room_to_the_piece_and_its_transport(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        for laddered in [true, false] {
            if !laddered {
                table.click("rail-leave");
            }
            table.show_hands();
            for (width, height) in [(1100., 760.), (900., 560.)] {
                table.cx.simulate_resize(size(px(width), px(height)));
                table.settle();
                let rows = table.bounds("play-hand-rows");
                let last = table.bounds("play-hand-2");
                assert!(last.bottom() <= rows.bottom(), "{height}: three staves fit");
                let score = table.bounds("score-scroll");
                assert!(score.top() >= rows.bottom());
                assert!(score.size.height >= px(40.), "{height}: {score:?}");
                assert!(table.bounds("transport").bottom() <= px(height));
            }
            table.put_hands_away();
        }
    }

    /// His loop is the piece's last measure; the ladder, come back, plays from the first. A hand is
    /// changed there, then the ladder left.
    fn stands_in_his_loop_once_the_ladder_is_left(mut table: Table<'_>) {
        let transport = table.transport();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        let last = timeline.measure_count() - 1;
        assert!(last > 0);
        table.click("rail-leave");
        table
            .clock()
            .seek_ms(timeline.measure_start_ms(last).unwrap());
        table.press("a");
        table.press("b");
        table.click("play-guide");
        table.press("space");
        assert_eq!(table.clock().measure(&timeline), 0, "the ladder's");

        table.show_hands();
        table.click("play-hand-1-left");
        table.click("rail-leave");
        assert_eq!(table.clock().looped().as_slice(), [(last, last)]);
        assert_eq!(table.clock().measure(&timeline), last);
    }

    #[gpui_kit::test]
    fn a_piece_stands_in_its_loop_when_the_ladder_is_left_after_a_hand_changed(
        cx: &mut TestAppContext,
    ) {
        let table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        stands_in_his_loop_once_the_ladder_is_left(table);
    }

    #[gpui_kit::test]
    fn a_midi_piece_stands_in_its_loop_when_the_ladder_is_left_after_a_hand_changed(
        cx: &mut TestAppContext,
    ) {
        let table = Table::open_fixture(cx, "three-voices.mid", &[]);
        stands_in_his_loop_once_the_ladder_is_left(table);
    }

    /// The write has not run: the window asked for it, and opens the piece again.
    #[gpui_kit::test]
    fn a_piece_opened_again_before_its_hands_are_written_has_the_new_ones(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        let again = table.screen.update(table.cx, |screen, cx| {
            screen.set_hand(1, Left, cx);
            screen.opening.clone()
        });
        assert!(!table.hands_on_disk(), "not written yet");
        assert_eq!(again.hands(), Some(vec![Right, Left, Left]));
        table.cx.run_until_parked();
        assert!(table.hands_on_disk());
        assert_eq!(again.hands(), Some(vec![Right, Left, Left]));
    }

    /// As the hands are: from the listing made since, and from one that dates from before.
    #[gpui_kit::test]
    fn a_piece_opened_again_before_its_practice_is_written_has_the_new_one(
        cx: &mut TestAppContext,
    ) {
        let table = Table::open_fixture(cx, "a-tune.mid", &[]);
        let library = Library::at(table.home.path().join("library"));
        let listed = library.list().remove(0);
        let choice = Choice {
            playing: Playing::Left,
            wait: true,
            speed: 75,
        };
        table.screen.update(table.cx, |screen, cx| {
            screen.keep_practice(choice, cx);
        });
        let on_disk = || {
            let piece = table.home.path().join("library").join(&table.id);
            let text = std::fs::read_to_string(piece.join("piece.json")).unwrap();
            text.contains("\"practice\"")
        };
        assert!(!on_disk(), "not written yet");
        assert_eq!(library.list()[0].practice, Some(choice));
        let again = Opening::piece(library.clone(), listed);
        assert_eq!(again.practice(), Some(choice));
        table.cx.run_until_parked();
        assert!(on_disk());
        assert_eq!(again.practice(), Some(choice));
    }

    #[gpui_kit::test]
    fn the_speed_chosen_is_kept_with_the_piece_and_no_step_takes_its_place(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_speed(75, cx));
        table.settle();
        table.click("play-guide");
        table.press("space");
        assert_eq!(table.played().1, 50, "the step's");
        table.settle();
        let library = Library::at(table.home.path().join("library"));
        assert_eq!(library.list()[0].practice.unwrap().speed, 75);

        let home = table.leave();
        let mut table = Table::reopen(cx, home);
        table.click("rail-leave");
        assert_eq!(table.played().1, 75);
    }

    #[gpui_kit::test]
    fn hands_that_do_not_fit_the_score_are_said_and_kept_until_one_is_changed(
        cx: &mut TestAppContext,
    ) {
        use PartHand::{Left, Right, Split};
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        let id = library
            .import(&fixture("three-staves.musicxml"))
            .unwrap()
            .id;
        library.set_hands(&id, &[Split, Split]).unwrap();
        let mut table = Table::reopen(cx, home);
        assert_eq!(table.hands(), [Right, Right, Left], "the guess");
        table.show_hands();
        assert!(table.says(UNFIT));
        // Looking at them, or choosing what is chosen already, changes nothing.
        table.click("play-hand-1-right");
        assert!(table.says(UNFIT));
        assert_eq!(table.hands_kept(), Some(vec![Split, Split]));

        table.click("play-hand-1-left");
        assert!(!table.says(UNFIT));
        assert_eq!(table.hands_kept(), Some(vec![Right, Left, Left]));
    }

    #[gpui_kit::test]
    fn hands_that_fit_the_score_are_not_said_unused(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.show_hands();
        assert!(!table.says(UNFIT), "none saved");
        table.click("play-hand-1-left");
        let home = table.leave();
        let mut table = Table::reopen(cx, home);
        table.show_hands();
        assert!(!table.says(UNFIT));
    }

    #[gpui_kit::test]
    fn a_hand_changed_keeps_the_output_open_and_leaves_no_note_ringing(cx: &mut TestAppContext) {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        library.import(&fixture("three-staves.musicxml")).unwrap();
        let output = Arc::new(Deviceless::default());
        let mut table = Table::reopen_on(cx, home, output.clone());
        table.click("rail-leave");
        table.show_hands();
        table.press("space");
        table.sounds();
        table.clock().seek_ms(0.);
        assert!(!output.render(10).ringing.is_empty(), "the piece sounds");

        // Played again before the output rendered anything of the pause.
        table.click("play-hand-1-left");
        assert!(!table.playing());
        table.press("space");
        table.sounds();
        assert!(table.playing());
        assert!(output.render(1).ringing.is_empty());

        // The computer plays the left hand: the staff just given to it, and no other.
        table.press("h");
        assert_eq!(table.played().0, Playing::Right);
        table.clock().seek_ms(0.);
        let before = output.render(1).struck.len();
        table.clock().seek_ms(0.);
        assert_eq!(output.render(20).struck[before..], [57]);
        assert_eq!(output.opens.load(Relaxed), 1);
    }

    /// The ladder left and the hands shown in a low window: the system played is whole in view, at
    /// the start of the piece and further on, and the falling notes come back with the room.
    fn a_whole_system_is_read(mut table: Table<'_>) {
        table.click("rail-leave");
        table.show_hands();
        table.settle();
        assert!(table.notes_painted() > 0, "room for both");
        let view = table.score_view();
        let duration = view.read_with(table.cx, |view, _| view.score().duration());
        for (width, height) in [(1100., 560.), (900., 560.)] {
            table.resize(width, height);
            for share in [0., 0.6] {
                table.clock().seek_ms(duration * share);
                table.settle();
                let (line, view) = (table.bounds("score-cursor"), table.bounds("score-scroll"));
                // The cursor goes 4 px past its system at each end.
                let over = px(4.);
                let whole =
                    line.top() + over >= view.top() && line.bottom() - over <= view.bottom();
                assert!(whole, "{width}, {share}: {line:?} in {view:?}");
                assert_eq!(table.notes_painted(), 0);
                assert!(table.bounds("transport").bottom() <= px(height));
            }
            table.put_hands_away();
            table.clock().seek_ms(0.);
            table.settle();
            assert!(table.notes_painted() > 0, "the hands put away");
            table.show_hands();
        }
        table.resize(1100., 760.);
        assert!(table.notes_painted() > 0, "room again");
    }

    #[gpui_kit::test]
    fn a_system_of_two_staves_is_read_whole_over_the_hands_in_a_low_window(
        cx: &mut TestAppContext,
    ) {
        a_whole_system_is_read(Table::open_fixture(cx, "exercise-in-c.musicxml", &[]));
    }

    #[gpui_kit::test]
    fn a_system_of_three_staves_is_read_whole_over_the_hands_in_a_low_window(
        cx: &mut TestAppContext,
    ) {
        a_whole_system_is_read(Table::open_fixture(cx, "three-staves.musicxml", &[]));
    }

    /// What the panel says of the hands saved takes room too.
    #[gpui_kit::test]
    fn a_system_is_read_whole_under_hands_that_do_not_fit_in_a_low_window(cx: &mut TestAppContext) {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        let id = library
            .import(&fixture("three-staves.musicxml"))
            .unwrap()
            .id;
        library.set_hands(&id, &[PartHand::Split]).unwrap();
        a_whole_system_is_read(Table::reopen(cx, home));
    }

    /// Hidden for want of room, the notes are no less the player's aid, and no more: he did not
    /// put them away himself, nor bring them back.
    #[gpui_kit::test]
    fn the_notes_hidden_by_the_hands_change_nothing_of_a_run_s_aid(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.resize(900., 560.);
        // The score alone, at the ladder's last step: not aided, whatever comes and goes.
        table.press("space");
        table.tick();
        for shown in [true, false] {
            match shown {
                true => table.show_hands(),
                false => table.put_hands_away(),
            }
            table.tick();
            assert!(table.playing() && !table.aided());
        }
        // Off the ladder, a run played over the hands is one with the notes.
        table.click("rail-leave");
        table.show_hands();
        table.press("space");
        table.tick();
        assert!(table.playing() && table.aided());
    }

    /// The pages are laid out on whole pixels: what they lose or gain there adds up from page to page,
    /// and the foot of the last one is still where the view goes, and stops asking for frames.
    #[gpui_kit::test]
    fn the_view_comes_to_rest_at_the_foot_of_a_long_score(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "little-song.musicxml", &[]);
        // The song's one measure, again and again: pages alike, whose roundings add up.
        let song = std::fs::read_to_string(fixture("little-song.musicxml")).unwrap();
        let (start, end) = (song.find("      <note>"), song.find("    </measure>"));
        let (start, end) = (start.unwrap(), end.unwrap());
        let again: String = (2..=800)
            .map(|n| {
                let notes = &song[start..end];
                format!("    </measure>\n    <measure number=\"{n}\">\n{notes}")
            })
            .collect();
        let long = table.home.path().join("long.musicxml");
        std::fs::write(&long, format!("{}{again}{}", &song[..end], &song[end..])).unwrap();
        let score = table.engrave(long.to_str().unwrap());
        table.click("rail-leave");
        // The score alone: a strip of it rests on the system played, not at the foot of the page.
        table.press("v");
        table.press("v");
        let view = table.score_view();
        let pages = score.pages().len();
        assert!(pages >= 8, "{pages} pages");
        table.clock().seek_ms(score.duration() - 1.);
        let mut restless = Vec::new();
        for width in (900..=935).step_by(5) {
            table.resize(width as f32, 1200.);
            let last = table.bounds(("score-page", pages - 1));
            let foot = table.bounds("score-scroll").bottom();
            assert!(last.bottom() < foot, "{width}: {last:?} over {foot:?}");
            if !view.read_with(table.cx, |view, _| view.rests()) {
                restless.push(width);
            }
        }
        assert!(restless.is_empty(), "{pages} pages, {restless:?}");
    }

    /// The pages already smaller for a system to be whole, the zoom goes on from there.
    #[gpui_kit::test]
    fn the_score_zooms_out_over_the_hands_in_a_low_window(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.click("rail-leave");
        table.show_hands();
        table.resize(1100., 480.);
        let wide = |table: &mut Table<'_>| table.bounds(("score-page", 0usize)).size.width;
        let whole = wide(&mut table);
        assert!(whole < px(1000.), "{whole:?}: smaller already");
        table.press("-");
        table.settle();
        assert!(wide(&mut table) < whole - px(1.));
        table.press("0");
        table.settle();
        assert_eq!(wide(&mut table), whole);
    }

    /// Hidden for want of room, the notes are not offered back, by "More" or its key; they are as
    /// soon as they show, as the player left them.
    #[gpui_kit::test]
    fn the_notes_hidden_by_the_hands_are_not_offered_back(cx: &mut TestAppContext) {
        let mut table = at_the_last_step(cx);
        table.resize(1100., 560.);
        assert!(table.offers("more-bring-back"), "the hands are not shown");
        table.press("space");
        table.tick();
        let transport = table.bounds("transport");

        table.show_hands();
        assert!(!table.offers("more-bring-back"));
        assert_eq!(table.bounds("transport"), transport, "it stays");
        table.press("n");
        table.tick();
        assert_eq!(table.strength(), 0., "the key does nothing");
        assert!(table.playing() && !table.aided());

        // The hands put away, then room for both.
        table.put_hands_away();
        assert!(table.offers("more-bring-back"));
        table.show_hands();
        table.resize(1100., 760.);
        assert!(table.offers("more-bring-back"));
        table.press("n");
        assert!(table.notes_painted() > 0, "brought back");

        // Brought back, they are still so once hidden and shown again.
        table.resize(1100., 560.);
        assert!(!table.offers("more-bring-back"));
        table.press("n");
        assert_eq!(table.notes_painted(), 0);
        table.put_hands_away();
        assert!(table.offers("more-bring-back"));
        assert!(table.notes_painted() > 0);
    }

    #[gpui_kit::test]
    fn the_hands_shown_in_a_low_window_cost_the_score_alone_no_star(cx: &mut TestAppContext) {
        let stars = stars_of_a_whole_run(cx, |table| {
            table.cx.simulate_resize(size(px(900.), px(560.)));
            table.show_hands();
            table.put_hands_away();
            table.cx.simulate_resize(size(px(1100.), px(760.)));
        });
        assert_eq!(stars, 3);
    }

    fn parse(line: &str) -> Result<Opening, String> {
        let mut words = line.split_whitespace().map(str::to_owned);
        Opening::parse(words.next().unwrap(), words)
    }

    #[test]
    fn a_piece_opens_at_a_position_in_a_view_still_or_playing() {
        let still = parse("piece.musicxml").unwrap();
        assert_eq!((still.at, still.play, still.view), (0., false, View::Both));
        assert!(still.engraved());
        assert_eq!(still.title(), "piece");
        let playing = parse("piece.mxl --at 12.5 --play --view falling").unwrap();
        assert_eq!(
            (playing.at, playing.play, playing.view),
            (12_500., true, View::Falling)
        );
        for bad in [
            "p --at",
            "p --at -1",
            "p --at soon",
            "p --loud",
            "p --view",
            "p --view all",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(!parse("tune.MID").unwrap().engraved());
    }

    /// The ways a file comes to be opened: a piece of the library, `gamme <file>` and
    /// `gamme play <file>`. A library may hold what an older version kept: `bytes` are put there as
    /// they are.
    fn ways_in(home: &Path, name: &str, bytes: &[u8]) -> [Opening; 3] {
        let file = home.join(name);
        std::fs::write(&file, bytes).unwrap();
        let library = Library::at(home.join("library"));
        let kind = match name.ends_with(".mid") {
            true => "a-tune.mid",
            false => "short-dance.mei",
        };
        let mut kept = library.import(&fixture(kind)).unwrap();
        kept.file = name.to_owned();
        std::fs::write(library.file(&kept), bytes).unwrap();
        let file = file.to_str().unwrap().to_owned();
        [
            Opening::piece(library, kept),
            Opening::parse(file.clone(), std::iter::empty()).unwrap(),
            Opening {
                font: Some(SMALL_PIANO),
                ..Opening::file(file)
            },
        ]
    }

    /// `score` in the archive of a compressed MusicXML.
    fn mxl(score: &str) -> Vec<u8> {
        use std::io::Write as _;
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("score.xml", options).unwrap();
        archive.write_all(score.as_bytes()).unwrap();
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn a_file_past_a_bound_is_refused_as_an_import_before_the_engraver_whatever_the_way_in() {
        let song = std::fs::read_to_string(fixture("little-song.musicxml")).unwrap();
        let with = |inside: &str| song.replace("<part-list>", &format!("{inside}<part-list>"));
        let deep = with(&("<a>".repeat(200) + &"</a>".repeat(200)));
        let crowded = with(&"<a/>".repeat(4_000_000));
        let entity = song.replacen(
            "<score-partwise",
            "<!DOCTYPE score-partwise [<!ENTITY a \"aaaa\">]><score-partwise",
            1,
        );
        assert_ne!(entity, song);
        let mut long = std::fs::read(fixture("a-tune.mid")).unwrap();
        long.resize(8 * 1024 * 1024 + 1, 0);
        let free = song.replace("<measure ", "<measure non-controlling=\"yes\" ");
        let apart = free.replace("</score-partwise>", "<part id=\"P2\"/></score-partwise>");
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let lines =
            "<octave dis=\"8\" dis.place=\"above\" staff=\"1\" tstamp=\"1\"/>".repeat(5_000);
        let lines = dance.replace("</measure>", &format!("{lines}</measure>"));
        let track = b"MTrk\0\0\0\x0C\0\x90\x3C\x40\x60\x80\x3C\0\0\xFF\x2F\0";
        let mut tracks = b"MThd\0\0\0\x06\0\x01\x03\xE8\x01\xE0".to_vec();
        tracks.extend(track.repeat(1_000));
        for (name, bytes, why) in [
            ("score.musicxml", deep.clone().into_bytes(), "too deep"),
            ("score.mxl", mxl(&deep), "too deep"),
            ("score.mxl", mxl(&entity), "entities"),
            ("score.mxl", mxl(&crowded), "too many elements"),
            (
                "score.mxl",
                mxl(&with(&" ".repeat(64 * 1024 * 1024))),
                "too large once unpacked",
            ),
            ("score.mxl", vec![0; 16 * 1024 * 1024 + 1], "too large"),
            ("score.mid", long, "too large"),
            ("score.mid", tracks, "too many tracks"),
            ("score.mei", lines.into_bytes(), "too many octave lines"),
            ("score.mxl", mxl(&apart), "do not start together"),
        ] {
            let home = tempfile::tempdir().unwrap();
            let ways = ways_in(home.path(), name, &bytes);
            let import = Library::at(home.path().join("other")).import(&home.path().join(name));
            let import = import.unwrap_err().to_string();
            assert!(import.contains(why), "{import}");
            for (way, opening) in ways.into_iter().enumerate() {
                let mut engraver_called = false;
                let opened = super::load_by(&opening.piece, opening.engraved(), None, |_, _| {
                    engraver_called = true;
                    Err("engraved".into())
                });
                assert!(!engraver_called, "way {way}: {import}");
                assert_eq!(opened.err(), Some(import.clone()), "way {way}");
            }
        }
    }

    #[test]
    fn what_is_engraved_is_what_was_checked_and_every_kind_still_opens() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let read = |name: &str| std::fs::read(fixture(name)).unwrap();
        let song = String::from_utf8(read("little-song.musicxml")).unwrap();
        let dance = String::from_utf8(read("short-dance.mei")).unwrap();
        for (name, bytes, wanted) in [
            ("score.musicxml", song.clone().into_bytes(), Some(&song)),
            ("score.mxl", mxl(&song), Some(&song)),
            ("score.mei", dance.clone().into_bytes(), Some(&dance)),
            ("score.mid", read("a-tune.mid"), None),
        ] {
            let home = tempfile::tempdir().unwrap();
            for (way, opening) in ways_in(home.path(), name, &bytes).into_iter().enumerate() {
                let mut text = None;
                let opened =
                    super::load_by(&opening.piece, opening.engraved(), None, |kind, score| {
                        // Nothing is left to be opened a second time.
                        std::fs::remove_file(&opening.piece).unwrap();
                        text = Some(score.clone());
                        engraver.engrave_score(kind, score)
                    });
                let opened = opened.unwrap_or_else(|why| panic!("{name}, way {way}: {why}"));
                assert_eq!(text.as_ref(), wanted, "{name}, way {way}");
                assert_eq!(opened.score.is_some(), wanted.is_some(), "{name}");
                assert!(!opened.timeline.notes().is_empty(), "{name}, way {way}");
                // For the next way, which opens the same file.
                std::fs::write(&opening.piece, &bytes).unwrap();
            }
        }
        // One that starts with a byte order mark, as some programs write.
        let marked = format!("\u{feff}{song}");
        assert!(engraver.engrave_score(Kind::MusicXml, marked).is_ok());
    }

    /// Verovio tells what a text is by its start, and has readers for other formats, one of which
    /// runs the tools its text names: a file checked as MusicXML or MEI is read as nothing else.
    #[test]
    fn a_score_is_engraved_as_the_kind_it_was_checked_as_whatever_it_starts_with() {
        let cache = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let keys = |name: &str, text: &str| {
            let file = home.path().join(name);
            std::fs::write(&file, text).unwrap();
            let opened = super::load_by(&file, true, None, |kind, score| {
                engraver.engrave_score(kind, score)
            });
            opened.map(|opened| {
                let notes = opened.timeline.notes().iter();
                notes.map(|note| note.key).collect::<Vec<_>>()
            })
        };
        for (name, root) in [
            ("little-song.musicxml", "<score-partwise version"),
            ("short-dance.mei", "<mei "),
        ] {
            let text = std::fs::read_to_string(fixture(name)).unwrap();
            let wanted = keys(name, &text);
            assert!(wanted.as_ref().is_ok_and(|keys| !keys.is_empty()));
            // Without its declaration, blanks may come first.
            let score = &text[text.find(root).unwrap()..];
            for start in [
                "\n".to_owned(),
                format!("<!-- {} -->\n", "long ".repeat(200)),
                "\n<!--\n**kern\n4g\n*-\n-->\n".to_owned(),
                "<!-- <verovio-serialization> -->\n".to_owned(),
                "<!-- Group memberships: -->\n".to_owned(),
            ] {
                let read = keys(name, &format!("{start}{score}"));
                assert_eq!(read, wanted, "{name} after {start:?}");
            }
        }
    }

    const TO_READ: &str = "notes-to-read.musicxml";

    /// A piece whose first passage has 8 notes to read for the right hand and 5 for the left, and
    /// the second chords for the right hand alone; a keyboard plugged in.
    fn to_read<'a>(cx: &'a mut TestAppContext, passed: &[(&str, &[u32])]) -> Table<'a> {
        let mut table = Table::open_fixture(cx, TO_READ, passed);
        table.plug(true);
        table
    }

    /// The same piece opened this way, with a piano or not, the first steps of its first passage
    /// passed.
    fn opened(cx: &mut TestAppContext, way: Way, piano: bool, passed: u32) -> Table<'_> {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        let piece = library.import(&fixture(TO_READ)).unwrap();
        let (id, store) = (piece.id.clone(), Store::at(&home.path().join("state")));
        for step in 0..passed {
            store.pass_step(&id, "1-4", step).unwrap();
        }
        let opening = Opening {
            way: Some(way),
            ..Opening::piece(library, piece)
        };
        opened_by(cx, opening, piano, (home, store, id))
    }

    /// A piece opened as asked, its progress in this store.
    fn opened_by<'a>(
        cx: &'a mut TestAppContext,
        opening: Opening,
        piano: bool,
        (home, store, id): (tempfile::TempDir, Store, String),
    ) -> Table<'a> {
        let (at, play) = (opening.at, opening.play);
        let loaded = Loaded::engraved(engraved(&opening.piece), None).unwrap();
        let inputs: &[&str] = if piano { &["A piano"] } else { &[] };
        let midi_in = MidiIn::start(Arc::new(FakePorts::new(&[], inputs)), || None);
        let started = Instant::now();
        while midi_in.listening_to_any() != piano {
            assert!(started.elapsed() < Duration::from_secs(10), "no piano");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (kept, progress) = (store.clone(), store.load(&id));
        let players = players(home.path().join("data"), Arc::new(Nothing));
        let (screen, cx) = cx.add_window_view(move |window, cx| {
            let mut screen =
                PlayScreen::loading(opening, Some(kept), players, &midi_in, window, cx);
            screen.progress = progress;
            screen.ready(loaded, at, play, cx);
            screen
        });
        cx.run_until_parked();
        Table {
            screen,
            store,
            id,
            cx,
            home,
        }
    }

    /// What the computer plays, right and left, and the measures looped.
    fn heard(table: &mut Table<'_>) -> ((bool, bool), Option<(usize, usize)>) {
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            (t.player().hands.computer(), t.practice().looped())
        })
    }

    #[gpui_kit::test]
    fn be_guided_opens_on_the_step_and_starts_when_the_music_waits(cx: &mut TestAppContext) {
        for (passed, playing, wait) in [
            (0, Playing::Right, Wait::Right),
            (1, Playing::Left, Wait::Left),
            (2, Playing::Both, Wait::Both),
        ] {
            let mut table = opened(cx, Way::Guide, true, passed);
            assert_eq!(table.played(), (playing, 50, Some((0, 3))));
            assert_eq!(table.clock().wait(), wait);
            assert!(table.playing(), "it waits for the first key");
        }
        // With no wait, hands are placed first; with no piano, nothing would wait.
        for (passed, piano) in [(3, true), (0, false)] {
            let mut table = opened(cx, Way::Guide, piano, passed);
            assert!(!table.playing());
            let rail = table.rail().unwrap();
            let mode = rail.read_with(table.cx, |rail, _| rail.coach().mode());
            assert_eq!(mode, Mode::Opening);
        }
    }

    #[gpui_kit::test]
    fn hands_chosen_open_on_the_whole_piece_at_half_speed_ready_to_start(cx: &mut TestAppContext) {
        for (playing, computer) in [
            (Playing::Right, (false, true)),
            (Playing::Left, (true, false)),
            (Playing::Both, (false, false)),
        ] {
            let mut table = opened(cx, Way::Play(playing), true, 1);
            assert_eq!(table.played(), (playing, 50, None));
            assert_eq!(heard(&mut table), (computer, None));
            assert_eq!(table.clock().wait(), Wait::Off);
            let rail = table.rail().unwrap();
            assert!(!table.playing() && !rail.read_with(table.cx, |rail, _| rail.shown()));
            // The guide is one click away, where it was.
            let standing = rail.read_with(table.cx, |rail, _| rail.coach().ladder().standing());
            assert_eq!(standing, (0, 1));
        }
    }

    #[gpui_kit::test]
    fn listening_plays_the_hand_asked_and_judges_nothing(cx: &mut TestAppContext) {
        for (way, passed, computer, looped) in [
            (Way::Hear(None), 0, (true, true), None),
            (Way::Hear(Some(Hand::Right)), 0, (true, false), None),
            (Way::Hear(Some(Hand::Left)), 0, (false, true), None),
            (Way::HearNext, 0, (true, false), Some((0, 3))),
            (Way::HearNext, 1, (false, true), Some((0, 3))),
            (Way::HearNext, 3, (true, true), Some((0, 3))),
        ] {
            let mut table = opened(cx, way, false, passed);
            assert_eq!(table.played(), (Playing::Listen, 50, None), "{way:?}");
            assert_eq!(heard(&mut table), (computer, looped), "{way:?}");
            assert!(table.playing(), "{way:?}");
            let transport = table.transport();
            assert!(transport.read_with(table.cx, |t, _| t.judged().is_none()));
            // What the player chose there is not what he keeps.
            let library = Library::at(table.home.path().join("library"));
            assert_eq!(library.list()[0].practice, None);
        }
        // Other hands chosen on the play screen are played as ever.
        let mut table = opened(cx, Way::Hear(Some(Hand::Right)), true, 0);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Right, cx));
        assert_eq!(heard(&mut table).0, (false, true));
    }

    /// The piece opened to hear `hand` alone, with a piano and without: what is said, the hands shown as
    /// chosen, and the other hand's notes, which nobody plays.
    fn heard_alone(cx: &mut TestAppContext, hand: Hand) {
        let (name, other, playing) = match hand {
            Hand::Right => ("right", Hand::Left, Playing::Right),
            Hand::Left => ("left", Hand::Right, Playing::Left),
        };
        for (piano, said, chosen) in [
            (false, "Listening to the", playing),
            (true, "Just listen to the", Playing::Listen),
        ] {
            let mut table = opened(cx, Way::Hear(Some(hand)), piano, 0);
            assert_eq!(table.label("play-sentence"), format!("{said} {name} hand"));
            let line = table.label("play-line");
            assert!(line.contains("nothing is counted") && !line.contains("both"));
            let screen = table.screen.clone();
            let shown = table.cx.update(|window, cx| {
                let screen = screen.read(cx);
                let State::Ready(ready) = &screen.state else {
                    panic!("the piece is there");
                };
                let (now, wrong) = screen.now(ready, window, cx);
                let guide = screen.guide_on_the_notes(ready, &now, wrong, cx);
                let hands = screen.bar_shown(ready, &now, cx).hands;
                (guide.quiet, guide.silent, hands)
            });
            assert_eq!(shown, (Some(other), true, chosen), "a piano: {piano}");
        }
    }

    #[gpui_kit::test]
    fn the_right_hand_heard_alone_is_named_and_the_left_is_quiet(cx: &mut TestAppContext) {
        heard_alone(cx, Hand::Right);
    }

    #[gpui_kit::test]
    fn the_left_hand_heard_alone_is_named_and_the_right_is_quiet(cx: &mut TestAppContext) {
        heard_alone(cx, Hand::Left);
    }

    #[gpui_kit::test]
    fn another_page_opened_over_the_piece_pauses_it(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        on_his_own(&mut table, Playing::Right);
        table.press("space");
        table.go_to(MEASURE);
        table.more("more-help");
        assert!(!table.playing());
        let at = table.clock().position_ms();
        table.tick();
        assert_eq!(table.clock().position_ms(), at);
    }

    #[gpui_kit::test]
    fn a_key_struck_on_another_page_starts_and_marks_nothing(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.more("more-help");
        table.strike(73);
        table.cx.run_until_parked();
        assert_eq!((table.playing(), judged(&mut table)), (false, 0));
        // Back, the same key starts the step, and counts.
        let screen = table.screen.clone();
        table
            .cx
            .update(|window, cx| screen.update(cx, |screen, cx| screen.resume(window, cx)));
        table.strike(73);
        table.cx.run_until_parked();
        assert!(table.playing());
        table.go_to(500.);
        table.strike(73);
        assert_eq!(judged(&mut table), 1);
    }

    /// The latency and the sound are given as the piece opens.
    #[gpui_kit::test]
    fn settings_changed_meanwhile_open_the_piece_again_when_it_sounds_by_them(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open(cx, &[], true);
        let asked = asked_to_open(&mut table);
        let kept = table
            .screen
            .read_with(table.cx, |screen, _| screen.settings.clone());
        let mut named: Settings = kept.clone();
        named.note_names = NoteNames::Syllables;
        let mut late = named.clone();
        late.latency_ms = 40;
        for (settings, again) in [(kept, 0), (named, 0), (late.clone(), 1), (late, 1)] {
            table
                .screen
                .update(table.cx, |screen, cx| screen.take_settings(settings, cx));
            table.cx.run_until_parked();
            assert_eq!(*asked.borrow(), vec![Open::Again; again]);
        }
    }

    /// Chosen on the settings' page, on the way back, the piece open all along. The page of the notes one
    /// by one teaches the keys: its own keep their names.
    #[gpui_kit::test]
    fn the_piece_s_keys_are_named_or_not_as_chosen_and_those_of_the_notes_always(
        cx: &mut TestAppContext,
    ) {
        let mut table = to_read(cx, &[]);
        let asked = asked_to_open(&mut table);
        let mut settings: Settings = table.screen.read_with(table.cx, |s, _| s.settings.clone());
        let mut named = Vec::new();
        for view in [View::Falling, View::Both] {
            for shown in [true, false, true, false] {
                settings.key_names = shown;
                let settings = settings.clone();
                table.screen.update(table.cx, |screen, cx| {
                    screen.view = view;
                    screen.take_settings(settings, cx);
                });
                table.cx.run_until_parked();
                named.push(!key_names_written().is_empty());
            }
        }
        // Hidden still.
        table.learn_notes();
        table.settle();
        let learning = !key_names_written().is_empty();
        let each = [true, false, true, false];
        assert_eq!((named, learning), ([each, each].concat(), true));
        assert!(asked.borrow().is_empty(), "the piece is not opened again");
    }

    /// The latency changed in the settings, as they are read back.
    fn late(table: &mut Table<'_>) -> Settings {
        let kept = table.screen.read_with(table.cx, |s, _| s.settings.clone());
        let mut late: Settings = kept;
        late.latency_ms += 40;
        late
    }

    #[gpui_kit::test]
    fn a_piece_opened_again_is_played_as_he_had_it(cx: &mut TestAppContext) {
        for (way, listed) in [
            (Way::Play(Playing::Right), true),
            (Way::Play(Playing::Right), false),
            (Way::Hear(Some(Hand::Left)), true),
        ] {
            let mut table = opened(cx, way, true, 1);
            let transport = table.transport();
            transport.update(table.cx, |transport, cx| {
                transport.pause(cx);
                transport.set_speed(75, cx);
                transport.set_wait(true, cx);
                transport.repeat((4, 6), cx);
            });
            table.press("v");
            let at = table.clock().position_ms() + 500.;
            table.clock().seek_ms(at);
            let shown = |table: &mut Table<'_>| {
                let view = table.screen.read_with(table.cx, |screen, _| screen.view);
                (table.played(), heard(table), table.clock().wait(), view)
            };
            let before = shown(&mut table);
            assert_eq!((before.0.1, before.1.1), (75, Some((4, 6))), "{way:?}");
            assert_ne!(before.3, View::Both);

            let settings = late(&mut table);
            table
                .screen
                .update(table.cx, |screen, cx| screen.take_settings(settings, cx));
            let mut opening = table.screen.read_with(table.cx, |s, _| s.opening());
            if !listed {
                opening.library = None;
            }
            let Table {
                store,
                id,
                cx,
                home,
                ..
            } = table;
            let mut again = opened_by(cx, opening, true, (home, store, id));
            assert_eq!(shown(&mut again), before, "{way:?}, listed: {listed}");
            assert!((again.clock().position_ms() - at).abs() < 1., "{way:?}");
            assert!(!again.playing(), "paused, as he left it");
        }
    }

    /// He asks for the settings again before those he changed are read.
    #[gpui_kit::test]
    fn settings_read_while_another_page_is_open_wait_for_the_way_back(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        let asked = asked_to_open(&mut table);
        table.more("more-help");
        let settings = late(&mut table);
        for wanted in [vec![Open::Help], vec![Open::Help, Open::Again]] {
            let (screen, settings) = (table.screen.clone(), settings.clone());
            screen.update(table.cx, |screen, cx| screen.take_settings(settings, cx));
            table.cx.run_until_parked();
            assert_eq!(*asked.borrow(), wanted);
            table
                .cx
                .update(|window, cx| screen.update(cx, |screen, cx| screen.resume(window, cx)));
        }
    }

    /// Struck on the page he left, told once he is back.
    #[gpui_kit::test]
    fn a_key_struck_before_the_way_back_is_not_for_the_piece(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.more("more-help");
        let at = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        let screen = table.screen.clone();
        table
            .cx
            .update(|window, cx| screen.update(cx, |screen, cx| screen.resume(window, cx)));
        let (key, velocity) = (73, 90);
        screen.update(table.cx, |screen, cx| {
            screen.on_played(Played { key, velocity, at }, cx)
        });
        table.cx.run_until_parked();
        assert!(!table.playing(), "the step waits for a key of his");
        table.strike(key);
        table.cx.run_until_parked();
        assert!(table.playing());
    }

    #[gpui_kit::test]
    fn the_guide_offers_no_way_out_of_bars_it_does_not_repeat(cx: &mut TestAppContext) {
        let mut table = opened(cx, Way::HearNext, false, 0);
        assert!(table.has("play-stop-repeating"));
        table.click("play-guide");
        assert!(table.has("play-step") && !table.has("play-stop-repeating"));
    }

    #[gpui_kit::test]
    fn the_bars_are_counted_as_the_music_numbers_them(cx: &mut TestAppContext) {
        // Three bars, the first two repeated.
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        assert_eq!(table.label("transport-position"), "Bar 1 of 3");
    }

    #[gpui_kit::test]
    fn what_the_numbers_are_is_said_without_a_piano_too(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        table.show_the_hands(false);
        table.plug(false);
        assert!(table.has("play-fingers"));
        table.press("space");
        assert!(table.playing() && !table.has("play-fingers"), "it plays");
    }

    #[gpui_kit::test]
    fn what_the_numbers_are_hides_no_note_in_a_small_window(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        table.show_the_hands(false);
        for (width, height, said) in [
            (1900., 1020., true),
            (1100., 700., true),
            (1100., 560., false),
            (900., 560., false),
        ] {
            table.resize(width, height);
            assert_eq!(table.has("play-fingers"), said, "{width}x{height}");
        }
    }

    #[gpui_kit::test]
    fn the_music_hears_that_the_other_hand_is_silent(cx: &mut TestAppContext) {
        for (way, piano, silent) in [
            (Way::Hear(Some(Hand::Right)), true, true),
            (Way::Hear(Some(Hand::Right)), false, true),
            (Way::Guide, false, true),
            (Way::Play(Playing::Right), true, false),
        ] {
            let mut table = opened(cx, way, piano, 0);
            let score = table.score_view();
            let said = score.read_with(table.cx, |score, _| score.silent());
            assert_eq!(said, silent, "{way:?}, a piano: {piano}");
        }
    }

    #[gpui_kit::test]
    fn guided_after_a_hand_heard_alone_he_is_told_what_to_press(cx: &mut TestAppContext) {
        let mut table = opened(cx, Way::Hear(Some(Hand::Right)), true, 0);
        assert_eq!(
            table.label("play-sentence"),
            "Just listen to the right hand"
        );
        table.click("play-guide");
        let said = table.label("play-sentence");
        assert!(said.starts_with("Put your right "), "{said}");
    }

    /// Whether a piano is there, as the window's chip says it.
    fn chip(there: bool, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            let here = cx.new(|cx| piano_here::PianoHere::new(move || there, cx));
            piano_here::share(here, cx);
        });
    }

    #[gpui_kit::test]
    fn the_notes_one_by_one_have_a_page_with_the_score_and_the_keyboard(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        for (width, height) in SIZES {
            table.resize(width, height);
            table.learn_notes();
            assert!(table.has("notes-page"), "the page of the notes is open");
            assert!(table.says("Which key is the lit note?") && table.says("Note 1 of 8"));
            for gone in ["play-top", "play-coach", "transport"] {
                assert!(!table.has(gone), "{gone}");
            }
            // Each note asked is seen, in its column, over the keyboard.
            for _ in 0..3 {
                table.settle();
                let [view, lit, column, keys] = [
                    "score-scroll".into(),
                    ("score-lit", 0_usize).into(),
                    "score-cursor".into(),
                    "notes-keys".into(),
                ]
                .map(|id: ElementId| table.bounds(id));
                let seen = lit.top() >= view.top() && lit.bottom() <= view.bottom();
                assert!(seen, "{width} by {height}: {lit:?} in {view:?}");
                let under = column.left() <= lit.left() && column.right() >= lit.right();
                assert!(under, "{width} by {height}: {lit:?} on {column:?}");
                assert!(view.bottom() <= keys.top() && keys.bottom() <= px(height));
                table.find(Duration::ZERO);
            }
            table.click("notes-back");
            assert!(!table.has("notes-page") && table.has("play-coach"));
        }
    }

    #[gpui_kit::test]
    fn without_a_piano_the_notes_are_learned_with_each_key_shown(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, TO_READ, &[]);
        table.plug(false);
        assert!(table.offers("more-learn-notes"), "it needs no piano");
        table.learn_notes();
        let mut seen = Vec::new();
        while !table.warm().over() {
            let note = table.warm().note().clone();
            let name = note.pitch.name(NoteNames::Letters);
            assert!(table.says(&format!("This note is {name}")));
            seen.push(note.key);
            table.click("notes-next");
        }
        seen.sort_unstable();
        assert_eq!(seen, [67, 69, 71, 72, 74, 76, 78, 79], "each once");
        assert!(table.says("You saw every note"));
        assert!(table.says("Eight notes. Connect your piano to find them yourself."));
        let kept = table.store.load(&table.id).reading;
        assert!(kept.is_empty(), "nothing was found: nothing is kept");
        assert!(table.says("Now hear them"));
        table.click("notes-play");
        assert!(!table.has("notes-end") && table.playing());
    }

    #[gpui_kit::test]
    fn a_piano_plugged_in_as_a_key_is_shown_finds_that_note_missed(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.plug(false);
        assert!(table.warm().held());
        table.plug(true);
        assert_eq!(table.warm().status(), Status::Shown, "its key was read");
        table.read(|_| false);
        let kept = table.store.load(&table.id).reading;
        assert_eq!(kept["1-4"]["right"], Best { right: 7, of: 8 });
    }

    #[gpui_kit::test]
    fn the_end_shows_the_bars_of_the_notes_that_took_longer(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        while !table.warm().over() {
            let slow = table.warm().note().key == 78;
            table.find(Duration::from_secs(if slow { 6 } else { 0 }));
        }
        table.settle();
        assert!(table.has("notes-end"), "the end of the notes");
        assert!(table.says("You found every note"));
        let line = "Eight notes. F\u{266f} took you a little longer: it is marked below.";
        assert!(table.says(line));
        assert!(table.has("excerpt-bars"), "its bars are drawn");
    }

    #[gpui_kit::test]
    fn the_last_control_of_the_notes_is_reached_at_every_size(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        chip(true, table.cx);
        let opened = asked_to_open(&mut table);
        for (width, height) in SIZES {
            table.resize(width, height);
            table.in_more(|table| table.in_reach("more-learn-notes", Some("play-more-list")));
            table.learn_notes();
            assert!(table.has("notes-page"), "the page of the notes is open");
            for id in ["notes-back", "piano-chip", "notes-show"] {
                table.in_reach(id, None);
            }
            table.click("notes-show");
            table.in_reach("notes-next", None);
            table.click("notes-next");
            // One missed and one slow: the longest end.
            while !table.warm().over() {
                let slow = table.warm().note().key == 78;
                table.find(Duration::from_secs(if slow { 6 } else { 0 }));
            }
            table.settle();
            for id in ["notes-play", "notes-again"] {
                table.in_reach(id, Some("notes-end-body"));
            }
            table.click("notes-again");
            assert!(table.says("Which key is the lit note?") && table.says("Note 1 of 8"));
            table.click("piano-chip");
            assert_eq!(opened.take(), [Open::Piano], "{width} by {height}");
            table.come_back();
            table.press("escape");
        }
    }

    #[gpui_kit::test]
    fn the_time_on_another_page_is_not_the_note_s(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        chip(true, table.cx);
        table.learn_notes();
        table.click("piano-chip");
        // A minute goes by there.
        table.screen.update(table.cx, |screen, _| {
            let asked = Instant::now() - Duration::from_secs(60);
            let warming = screen.warming.as_mut().unwrap();
            warming.warm.hold(true, asked);
        });
        let back = Instant::now();
        table.come_back();
        assert!(table.warm().asked_at() >= Some(back), "asked as he is back");
        table.read(|_| false);
        assert!(table.says("Eight notes. You knew each one at once."));
    }

    /// Another MIDI output is chosen from the page of the notes: the piece is opened again under it.
    #[gpui_kit::test]
    fn another_output_chosen_over_the_notes_goes_back_to_them(cx: &mut TestAppContext) {
        let test = "another_output_chosen_over_the_notes_goes_back_to_them";
        if !at_home(&format!("play_screen::tests::{test}")) {
            return;
        }
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.find(Duration::ZERO);
        table.find(Duration::ZERO);
        let asked = table.warm().note().pitch.name(NoteNames::Letters);
        let mut over = table.over_home();
        over.left(|over| over.choose("settings-output", "settings-output-1"));
        over.settle();
        assert!(over.has("notes-page"), "the notes are left");
        assert!(over.says("Note 3 of 8"));
        // No piano is there on this window: the key is shown.
        assert!(over.says(&format!("This note is {asked}")));
    }

    #[gpui_kit::test]
    fn the_notes_go_on_as_they_were_once_the_piece_is_opened_again(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.strike(127);
        table.find(Duration::ZERO);
        table.find(Duration::ZERO);
        let before = table.warm();

        let mut table = table.opened_again();
        assert!(table.has("notes-page"), "the notes are left");
        let warm = table.warm();
        assert_eq!(warm.marks(), before.marks());
        assert_eq!(
            (warm.note().key, warm.status()),
            (before.note().key, Status::Asked)
        );
        // Its note is lit on the new score, whose notes have other names.
        let score = table.score_view();
        let lit = score.read_with(table.cx, |view, _| view.reading().unwrap().lit.len());
        assert_eq!(lit, 1);
        table.read(|_| false);
        assert!(table.says("You found every note"));

        // Their end too, with the one missed marked.
        let mut table = table.opened_again();
        assert!(table.says("You found every note"), "their end is left");
        let marked = table.screen.read_with(table.cx, |screen, _| {
            let bars = &screen.warming.as_ref().unwrap().bars;
            bars.iter().map(|(line, _)| line.marks.len()).sum::<usize>()
        });
        assert_eq!(marked, 1);
    }

    /// He went back to a part learnt to read its notes: "Now play them" plays that part, though the
    /// guide of the piece opened again stands at the next.
    #[gpui_kit::test]
    fn the_notes_of_an_earlier_part_are_the_ones_played_after_them(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0, 1, 2, 3, 4, 5, 6, 7])]);
        let rail = table.rail().unwrap();
        rail.update(table.cx, |rail, cx| {
            rail.look(Some(0), cx);
            rail.practise(0, cx);
        });
        table.tick();
        let part = table.played();
        table.learn_notes();

        let mut table = table.opened_again();
        assert!(table.has("notes-page"), "the notes are left");
        table.read(|_| false);
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), part);
    }

    /// Without a piano, the end shows each bar of a passage of several lines.
    #[gpui_kit::test]
    fn every_bar_read_without_a_piano_is_in_reach_at_every_size(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.plug(false);
        for (width, height) in SIZES {
            table.resize(width, height);
            table.screen.update(table.cx, |screen, cx| {
                screen.learn_notes(cx);
                // Longer than a line of the score, whatever its passages are.
                screen.warming.as_mut().unwrap().measures = 0..12;
            });
            table.cx.run_until_parked();
            while !table.warm().over() {
                table.press("space");
            }
            table.settle();
            let score = table.score_view();
            let score = score.read_with(table.cx, |view, _| view.score().clone());
            let names = |bars: std::ops::Range<usize>| -> BTreeSet<String> {
                let bars = score.measures()[bars].iter();
                bars.map(|bar| bar.name.clone()).collect()
            };
            let shown: BTreeSet<String> = table.screen.read_with(table.cx, |screen, _| {
                let lines = screen.warming.as_ref().unwrap().bars.iter();
                lines
                    .flat_map(|(line, _)| names(line.measures.clone()))
                    .collect()
            });
            assert_eq!(shown, names(0..12), "{width} by {height}");

            let lines = |table: &mut Table<'_>| -> Vec<Bounds<Pixels>> {
                table.cx.update(|window, _| {
                    let lines = window.find_all_by_label("The bars of the notes you read");
                    lines.iter().map(|line| line.bounds()).collect()
                })
            };
            let page = table.bounds("notes-end-body");
            let count = lines(&mut table).len();
            assert!(count > 1);
            for at in 0..count {
                let far = lines(&mut table)[at].center().y - page.center().y;
                table.cx.simulate_event(ScrollWheelEvent {
                    position: page.center(),
                    delta: ScrollDelta::Pixels(point(px(0.), -far)),
                    ..Default::default()
                });
                table.cx.run_until_parked();
                let line = lines(&mut table)[at];
                assert!(
                    line.top() >= page.top() && line.bottom() <= page.bottom(),
                    "line {at} at {width} by {height}: {line:?} in {page:?}"
                );
            }
            // The last control of the page.
            table.in_reach("notes-again", Some("notes-end-body"));
            table.click("notes-again");
            assert!(table.has("notes-page"), "{width} by {height}");
            table.press("escape");
        }
    }

    #[gpui_kit::test]
    fn the_window_keeps_no_image_of_an_end_that_is_left(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.read(|_| false);
        table.settle();
        let image = table.screen.read_with(table.cx, |screen, cx| {
            let bars = &screen.warming.as_ref().unwrap().bars;
            bars[0].1.read(cx).image().expect("the bars are drawn")
        });
        let kept = |table: &mut Table<'_>| {
            table
                .cx
                .update(|window, _| window.has_image_atlas_entry(&image))
        };
        assert!(kept(&mut table), "they are on screen");
        table.click("notes-again");
        // GPUI lets go of it at the app's next update.
        table.settle();
        assert!(!kept(&mut table), "the window keeps the bars");
    }

    #[gpui_kit::test]
    fn space_goes_on_from_a_key_shown_and_plays_the_bars_at_the_end(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        let first = table.warm().note().key;
        table.press("space");
        assert_eq!(table.warm().note().key, first, "it is asked");
        table.plug(false);
        table.press("space");
        assert_ne!(table.warm().note().key, first, "it goes on");
        table.plug(true);
        table.read(|_| false);
        assert!(!table.playing());
        table.press("space");
        assert!(table.playing() && table.has("play-step"));
    }

    #[gpui_kit::test]
    fn the_notes_left_midway_give_the_guide_back_as_it_was(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0])]);
        // Playing its second step, then looking at the hands' panel.
        table.press("space");
        table.tick();
        table.show_hands();
        table.press("space");
        assert!(!table.playing());
        let before = table.stands();
        assert_eq!(table.played().0, Playing::Left);

        for leave in ["escape", "notes-back"] {
            table.learn_notes();
            assert!(table.has("notes-page"));
            for gone in ["play-top", "play-coach", "transport", "play-hand-rows"] {
                assert!(!table.has(gone), "{gone}");
            }
            assert_eq!(table.warm().note().hand, Hand::Left, "the step's hand");
            table.strike(127);
            table.find(Duration::ZERO);
            // The keys of the piece do nothing here.
            for key in ["v", "space", "h", "w", "n", "left"] {
                table.press(key);
            }
            // The score zooms, for the notes alone.
            let zoom = |table: &mut Table<'_>| {
                let score = table.score_view();
                score.read_with(table.cx, |score, _| score.zoom())
            };
            table.press("-");
            assert!(zoom(&mut table) < 1.);
            assert!(!table.playing() && table.has("notes-page"));
            match leave {
                "escape" => table.press(leave),
                _ => table.click(leave),
            }
            assert!(!table.has("notes-page") && table.has("play-coach") && table.has("transport"));
            assert!(table.has("play-hand-rows"), "the panel too");
            assert_eq!(table.stands(), before, "{leave}");
            assert_eq!(zoom(&mut table), 1., "{leave}");
        }
        // Not over: nothing is kept.
        let kept = table.store.load(&table.id);
        assert!(kept.reading.is_empty() && kept.history.is_empty());
        let score = table.score_view();
        assert!(score.read_with(table.cx, |score, _| score.reading().is_none()));
    }

    #[gpui_kit::test]
    fn the_notes_asked_as_the_piece_plays_pause_it_and_judge_nothing(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.press("space");
        table.tick();
        assert!(table.playing());
        table.learn_notes();
        assert!(!table.playing());
        // A judge hears nothing of a piece paused: with the clock going, only where the keys are
        // sent keeps them from it.
        let clock = table.clock();
        clock.play();
        let judged = |table: &mut Table<'_>| {
            table.tick();
            let transport = table.transport();
            transport.read_with(table.cx, |t, _| t.judged().unwrap().1.len())
        };
        table.strike(127);
        assert_eq!(judged(&mut table), 0);
        table.press("escape");
        table.strike(127);
        assert_eq!(judged(&mut table), 1, "it hears again");
    }

    #[gpui_kit::test]
    fn the_keys_of_the_notes_count_for_the_goal_and_never_reach_the_judge(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (daily, clock) = days(home.path(), 1, cx);
        let mut table = to_read(cx, &[]);
        // The piece plays, so that there is a judge.
        table.press("space");
        table.tick();
        table.learn_notes();
        // With the clock going, only where the keys are sent keeps them from the judge.
        table.clock().play();
        // Right or wrong, each goes to the notes.
        for _ in 0..3 {
            table.strike(127);
            assert_eq!(table.warm().status(), Status::Wrong(127));
            clock.pass(10);
            table.find(Duration::ZERO);
            assert_eq!(table.warm().status(), Status::Asked, "the next note");
            clock.pass(10);
        }
        let today = daily.read_with(table.cx, |daily, _| daily.today());
        assert_eq!(today, Some(("1 min today".to_owned(), true)));
        let judged = |table: &mut Table<'_>| {
            table.tick();
            let transport = table.transport();
            transport.read_with(table.cx, |t, _| t.judged().unwrap().1.len())
        };
        assert_eq!(judged(&mut table), 0);
        table.press("escape");
        table.strike(127);
        assert_eq!(judged(&mut table), 1, "it hears again");
    }

    /// The last note is found, each without a fault, then `leave` before it gives way: the result is
    /// kept.
    fn notes_kept_once_left(cx: &mut TestAppContext, leave: impl FnOnce(&mut Table<'_>)) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        while table.warm().count() < 8 {
            table.find(Duration::ZERO);
        }
        let last = table.warm().note().key;
        table.strike(last);
        assert!(table.warm().all_found() && !table.warm().over());
        assert!(table.store.load(&table.id).reading.is_empty());
        leave(&mut table);
        let kept = table.store.load(&table.id).reading;
        assert_eq!(kept["1-4"]["right"], Best { right: 8, of: 8 });
    }

    #[gpui_kit::test]
    fn escape_as_the_last_note_is_found_keeps_the_notes(cx: &mut TestAppContext) {
        notes_kept_once_left(cx, |table| {
            table.press("escape");
            assert!(!table.has("notes-page"));
        });
    }

    #[gpui_kit::test]
    fn the_way_back_as_the_last_note_is_found_keeps_the_notes(cx: &mut TestAppContext) {
        notes_kept_once_left(cx, |table| table.click("notes-back"));
    }

    #[gpui_kit::test]
    fn the_window_closed_as_the_last_note_is_found_keeps_the_notes(cx: &mut TestAppContext) {
        notes_kept_once_left(cx, |table| {
            table.cx.simulate_close();
            table.quit();
        });
    }

    /// The best was not saved, and is with the next result, which is not as good.
    #[gpui_kit::test]
    fn a_result_not_saved_is_saved_with_the_next_which_is_not_as_good(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        let right = |table: &Table<'_>| table.store.load(&table.id).reading["1-4"]["right"];
        table.learn_notes();
        table.read(|note| note.key > 77);
        assert_eq!(right(&table), Best { right: 6, of: 8 });
        table.press("escape");

        let file = table.progress_file();
        let before = std::fs::read(&file).unwrap();
        std::fs::write(&file, NEWER).unwrap();
        table.learn_notes();
        table.read(|_| false);
        table.press("escape");
        assert!(table.has("play-unsaved"));

        std::fs::write(&file, before).unwrap();
        table.learn_notes();
        table.read(|note| note.key > 75);
        assert_eq!(right(&table), Best { right: 8, of: 8 });
    }

    /// One that failed before is saved with it, and takes nothing from what is said of it.
    #[gpui_kit::test]
    fn a_result_refused_beside_one_that_is_kept_is_said(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0])]);
        let file = table.progress_file();
        std::fs::write(&file, NEWER).unwrap();
        table.learn_notes();
        assert_eq!(table.warm().note().hand, Hand::Left);
        table.read(|_| false);
        table.press("escape");
        assert!(table.has("play-unsaved"));

        // The right hand's is of a shape not known here.
        let other = r#"{"version":1,"reading":{"1-4":{"right":"well"}}}"#;
        std::fs::write(&file, other).unwrap();
        table.play_step(1);
        table.learn_notes();
        assert_eq!(table.warm().note().hand, Hand::Right);
        table.read(|_| false);
        let kept = table.store.load(&table.id).reading;
        assert_eq!(kept["1-4"]["left"], Best { right: 5, of: 5 });
        assert!(std::fs::read_to_string(&file).unwrap().contains("well"));
        table.press("escape");
        let said = "The notes you found are not saved yet: update Gamme, then learn them again.";
        assert!(table.says(said), "the one refused is not said");
    }

    #[gpui_kit::test]
    fn each_note_asked_is_lit_on_the_score_and_the_others_are_not(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        let score = table.score_view();
        let mut keys = Vec::new();
        while !table.warm().over() {
            let note = table.warm().note().clone();
            keys.push(note.key);
            let (reading, head) = score.read_with(table.cx, |view, _| {
                let head = view.score().head(&note.element).unwrap();
                (view.reading().unwrap().clone(), head)
            });
            assert_eq!(reading.lit.len(), 1);
            assert_eq!(reading.lit[0].from, head);
            assert_eq!(reading.lit[0].ink, LitInk::Right);
            // Its column goes across the two staves.
            let (column, hand) = reading.at.unwrap();
            assert_eq!((column.x, hand), (head.area.left, Hand::Right));
            assert!(column.top < head.area.top && column.bottom > head.area.bottom);
            table.find(Duration::ZERO);
        }
        keys.sort_unstable();
        assert_eq!(keys, [67, 69, 71, 72, 74, 76, 78, 79]);
        assert!(table.says("Eight notes. You knew each one at once."));
    }

    #[gpui_kit::test]
    fn a_sharp_forgotten_lights_its_sign_and_the_note_is_marked_at_the_end(
        cx: &mut TestAppContext,
    ) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        while table.warm().note().key != 78 {
            table.find(Duration::ZERO);
        }
        let head = {
            let element = table.warm().note().element.clone();
            let score = table.score_view();
            score.read_with(table.cx, |view, _| view.score().head(&element).unwrap())
        };
        let lit = |table: &mut Table<'_>| -> Vec<_> {
            let score = table.score_view();
            score.read_with(table.cx, |view, _| {
                let lit = view.reading().unwrap().lit.iter();
                lit.map(|lit| lit.from).collect()
            })
        };
        // The F without its sharp: the key signature's sign lights with the note.
        table.strike(77);
        assert!(table.says("That was F. This note is F\u{266f}"));
        assert!(table.says("The key signature has F\u{266f}. Press the lit key to go on."));
        let now = lit(&mut table);
        let [note, sign] = now[..] else {
            panic!("the note and the sign");
        };
        assert!(note == head && sign.area.right < note.area.left);
        // Another: the note alone.
        table.strike(76);
        assert!(table.says("That was E. This note is F\u{266f}"));
        assert_eq!(lit(&mut table), [head]);
        table.read(|_| false);
        assert!(table.says("Eight notes. F\u{266f} came back: it is marked below."));
        let marked: Vec<_> = table.screen.read_with(table.cx, |screen, _| {
            let bars = &screen.warming.as_ref().unwrap().bars;
            bars.iter().map(|(line, _)| line.marks.clone()).collect()
        });
        assert_eq!(marked, [[head.area]]);
    }

    /// The keys of a wrong note are lit, the struck one and its own.
    #[gpui_kit::test]
    fn a_wrong_key_and_the_note_s_own_are_lit_on_the_keyboard(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        while table.warm().note().key != 78 {
            table.find(Duration::ZERO);
        }
        table.strike(76);
        table.settle();
        let fail = table.cx.update(|_, cx| palette(cx).fail);
        let quads = table.cx.update(|window, _| window.painted_quads());
        for color in [fail, hex(theme::ACCENT)] {
            let lit = quads.iter().filter(|q| q.background == key_fill(color));
            assert_eq!(lit.count(), 1, "{color:?}");
        }
    }

    #[gpui_kit::test]
    fn the_notes_are_named_as_the_settings_say_and_slow_is_right_all_the_same(
        cx: &mut TestAppContext,
    ) {
        let mut table = to_read(cx, &[]);
        table.screen.update(table.cx, |screen, _| {
            screen.settings.note_names = NoteNames::Syllables;
        });
        table.learn_notes();
        while !table.warm().over() {
            let slow = table.warm().note().key == 78;
            table.find(Duration::from_secs(if slow { 6 } else { 0 }));
        }
        let line = "Eight notes. Fa\u{266f} took you a little longer: it is marked below.";
        assert!(table.says(line));
        let kept = table.store.load(&table.id).reading;
        assert_eq!(kept["1-4"]["right"], Best { right: 8, of: 8 });
    }

    #[gpui_kit::test]
    fn the_best_result_is_kept_and_is_no_run_nor_step(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[]);
        table.learn_notes();
        table.read(|note| note.key == 78);
        let right = |table: &Table<'_>| table.store.load(&table.id).reading["1-4"]["right"];
        assert_eq!(right(&table), Best { right: 7, of: 8 });
        for (missed, best) in [(76, 7), (0, 8), (76, 8)] {
            table.click("notes-again");
            assert_eq!(table.warm().count(), 1);
            // Some are missed, or none.
            table.read(|note| missed > 0 && note.key >= missed);
            assert_eq!(right(&table), Best { right: best, of: 8 });
        }
        let kept = table.store.load(&table.id);
        assert_eq!((kept.stars, kept.history.len()), (0, 0));
        assert!(kept.ladder.is_empty());
        // Its end starts the step the guide waits at.
        table.click("notes-play");
        assert!(table.playing() && table.has("play-step"));
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
    }

    #[gpui_kit::test]
    fn a_result_not_saved_is_said_and_saved_with_the_next(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0])]);
        let file = table.progress_file();
        let before = std::fs::read(&file).unwrap();
        std::fs::write(&file, NEWER).unwrap();
        table.learn_notes();
        table.read(|_| false);
        table.press("escape");
        let said = "The notes you found are not saved yet: update Gamme, then learn them again.";
        assert!(table.says(said));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), NEWER);

        std::fs::write(&file, before).unwrap();
        table.play_step(1);
        table.learn_notes();
        table.read(|_| true);
        table.press("escape");
        assert!(!table.has("play-unsaved"));
        let kept = table.store.load(&table.id).reading;
        assert_eq!(kept["1-4"]["left"], Best { right: 5, of: 5 });
        assert_eq!(kept["1-4"]["right"], Best { right: 0, of: 8 });
    }

    /// Out of the guide, `playing` chosen, the piece at its start.
    fn on_his_own(table: &mut Table<'_>, playing: Playing) {
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(playing, cx));
    }

    /// How many judgements the run being played has.
    fn judged(table: &mut Table<'_>) -> usize {
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            t.judged().map_or(0, |(_, said, _)| said.len())
        })
    }

    /// The step played without a piano, past its first measures.
    fn a_step_without_a_piano(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        table.press("space");
        assert!(table.playing(), "it is played for him");
        table.go_to(2. * MEASURE);
        table.tick();
        table
    }

    #[gpui_kit::test]
    fn without_a_piano_a_step_marks_nothing(cx: &mut TestAppContext) {
        let mut table = a_step_without_a_piano(cx);
        assert_eq!(judged(&mut table), 0, "nothing is marked");
    }

    #[gpui_kit::test]
    fn without_a_piano_a_step_that_waits_counts_no_fault(cx: &mut TestAppContext) {
        let mut table = a_step_without_a_piano(cx);
        let rail = table.rail().unwrap();
        let said = rail.read_with(table.cx, |rail, _| rail.coach().said());
        assert_eq!(said, None, "no fault");
    }

    #[gpui_kit::test]
    fn without_a_piano_a_step_is_played_once_and_does_not_run_on(cx: &mut TestAppContext) {
        let mut table = a_step_without_a_piano(cx);
        table.go_to(4. * MEASURE + 200.);
        table.tick();
        assert!(!table.playing(), "it stops at the end of its part");
        assert_eq!(table.clean(), 0);
        assert!(table.store.load(&table.id).ladder.is_empty());
    }

    #[gpui_kit::test]
    fn a_step_that_waits_does_not_run_on_once_the_piano_is_unplugged(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(true);
        if !table.playing() {
            table.press("space");
        }
        table.prepared();
        // Its first note is on the second beat.
        table.go_to(500.);
        table.tick();
        assert!(table.clock().held(), "the music waits for its first key");
        table.plug(false);
        for _ in 0..20 {
            table.tick();
        }
        let at = table.clock().position_ms();
        assert!(at < 501., "the music went on to {at} ms");
        assert_eq!(judged(&mut table), 0);
    }

    #[gpui_kit::test]
    fn without_a_piano_the_hand_to_learn_is_the_one_played(cx: &mut TestAppContext) {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        library.import(&fixture("three-staves.musicxml")).unwrap();
        let output = Arc::new(Deviceless::default());
        let mut table = Table::reopen_on(cx, home, output.clone());
        table.plug(false);
        table.press("space");
        table.sounds();
        table.clock().seek_ms(0.);
        let transport = table.transport();
        let mut right: Vec<u8> = transport.read_with(table.cx, |t, _| {
            let notes = t.player().timeline.notes().iter();
            let first = notes.filter(|note| note.on_ms < 1. && note.hand == Hand::Right);
            first.map(|note| note.key).collect()
        });
        let mut ringing = output.render(10).ringing;
        right.sort_unstable();
        ringing.sort_unstable();
        assert_eq!(ringing, right, "the right hand, and it alone");
    }

    #[gpui_kit::test]
    fn a_run_without_a_piano_is_not_kept(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        let kept = table.store.load(&table.id).history.len();
        assert_eq!(kept, 0, "no run is saved");
    }

    /// The piece heard to its end without a piano.
    fn heard_to_the_end(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.tick();
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        table
    }

    #[gpui_kit::test]
    fn the_end_without_a_piano_counts_nothing_and_says_why(cx: &mut TestAppContext) {
        let mut table = heard_to_the_end(cx);
        let why = "No piano was connected, so there are no points and no stars.";
        assert_eq!(table.label("end-line"), why);
        assert!(!table.has("end-star-row") && !table.has("end-new-best"));
        // Another way to hear it, to its end again.
        table.click("end-main");
        assert!(table.playing() && !table.has("play-end"));
        assert_eq!(table.played().0, Playing::Right);
        let library = Library::at(table.home.path().join("library"));
        let kept = library.list().remove(0).practice.unwrap().playing;
        assert_eq!(kept, Playing::Both, "those he chose to play stay");
        table.tick();
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        assert_eq!(table.label("end-line"), why);
        let backs = backs(&mut table);
        table.press("escape");
        assert_eq!((backs.get(), runs_kept(&table)), (1, 0));
    }

    /// A run not saved before, with a piano, is no news of what was heard.
    #[gpui_kit::test]
    fn the_end_without_a_piano_says_nothing_of_a_run_lost_before(cx: &mut TestAppContext) {
        let mut table = heard_to_the_end(cx);
        table.screen.update(table.cx, |screen, cx| {
            screen.unsaved = vec![(Unsaved::Run, "This run was not saved.".into())];
            cx.notify();
        });
        table.tick();
        assert!(table.has("play-end") && !table.has("play-unsaved"));
    }

    /// Opened to hear one hand: the end offers the other one, not the same again.
    #[gpui_kit::test]
    fn the_end_of_a_hand_heard_alone_offers_the_other(cx: &mut TestAppContext) {
        let mut table = opened(cx, Way::Hear(Some(Hand::Right)), false, 0);
        if !table.playing() {
            table.press("space");
        }
        table.tick();
        let transport = table.transport();
        let end = transport.read_with(table.cx, |t, _| t.player().timeline.duration_ms());
        table.go_to(end + 1.);
        table.tick();
        assert!(table.has("play-end"));
        let next = table
            .screen
            .read_with(table.cx, |screen, cx| screen.end_main(cx));
        assert_eq!(next, Some(Do::Hear(Playing::Left)));
    }

    #[gpui_kit::test]
    fn a_piano_plugged_in_at_the_end_gives_the_piece_back(cx: &mut TestAppContext) {
        let mut table = heard_to_the_end(cx);
        assert!(table.has("play-end"));
        table.plug(true);
        assert!(!table.has("play-end") && table.has("transport-play"));
        assert_eq!((judged(&mut table), runs_kept(&table)), (0, 0));
    }

    /// The switch of the settings, over the piece: used at once, the other settings left as they are.
    #[gpui_kit::test]
    fn light_and_sparks_are_turned_on_and_off_over_the_piece(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        let folder = table.home.path().join("config");
        let mut settings = Settings::default();
        settings.latency_ms = 12;
        config::save(&folder, &settings).unwrap();
        let given = Some(folder.clone());
        table.screen.update(table.cx, |screen, cx| {
            screen.config = given;
            cx.set_global(settings.effects);
        });
        for on in [false, true] {
            table.in_more(|table| {
                table.click("more-effects");
                assert!(table.has("play-more-list"), "it stays open");
            });
            let used = table.cx.update(|_, cx| effects::current(cx));
            assert_eq!(used, settings.effects.switched(on));
            let kept = config::read(&folder).unwrap();
            assert_eq!((kept.effects, kept.latency_ms), (used, 12));
        }
        table.plug(false);
        assert!(!table.offers("more-effects"), "he presses no key");
    }

    #[gpui_kit::test]
    fn a_run_whose_piano_is_unplugged_midway_is_not_kept(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(true);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.go_to(0.);
        table.strike(72);
        table.strike(48);
        assert_eq!(judged(&mut table), 2, "the piano is heard");
        table.plug(false);
        if !table.playing() {
            table.press("space");
        }
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        let kept = table.store.load(&table.id).history.len();
        assert_eq!(kept, 0, "no run is saved");
    }

    #[gpui_kit::test]
    fn what_was_played_before_the_piano_is_plugged_in_is_not_missed(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.go_to(4. * MEASURE);
        table.tick();
        table.plug(true);
        assert_eq!(judged(&mut table), 0, "nothing before it is marked");
    }

    #[gpui_kit::test]
    fn a_run_heard_is_neither_judged_nor_kept_though_a_piano_is_plugged_in_midway(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.go_to(4. * MEASURE);
        table.tick();
        table.plug(true);
        assert!(table.playing(), "it is heard to its end");
        table.go_to(4.25 * MEASURE);
        table.strike(73);
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        let kept = table.store.load(&table.id).history.len();
        assert_eq!(kept, 0, "no run is saved");
    }

    #[gpui_kit::test]
    fn without_a_piano_the_screen_says_why_nothing_is_counted(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        let why = "No piano is connected: this part is played for you, and nothing is counted.";
        assert!(table.says(why));
    }

    #[gpui_kit::test]
    fn the_notes_of_a_chord_are_asked_one_by_one(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0, 1, 2, 3, 4, 5, 6, 7])]);
        table.learn_notes();
        // Each on a head of its own.
        let mut heads = Vec::new();
        let score = table.score_view();
        while !table.warm().over() {
            let lit = score.read_with(table.cx, |view, _| view.reading().unwrap().lit.clone());
            assert_eq!(lit.len(), 1);
            assert!(!heads.contains(&lit[0].from));
            heads.push(lit[0].from);
            table.find(Duration::ZERO);
        }
        assert_eq!(heads.len(), 8);
    }

    /// The second passage has no note for the left hand, whose step it is.
    #[gpui_kit::test]
    fn a_step_whose_hand_has_no_note_asks_the_other_s(cx: &mut TestAppContext) {
        let mut table = to_read(cx, &[("1-4", &[0, 1, 2, 3, 4, 5, 6, 7]), ("5-8", &[0])]);
        table.learn_notes();
        assert_eq!(table.warm().note().hand, Hand::Right);
        assert_eq!(table.warm().marks().len(), 8);
    }

    #[gpui_kit::test]
    fn a_piece_with_no_score_has_no_notes_to_learn(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(true);
        assert!(table.has("play-step") && !table.offers("more-learn-notes"));
    }

    /// What the screen asks the window to open from now on.
    fn asked_to_open(table: &mut Table<'_>) -> Rc<RefCell<Vec<Open>>> {
        let opened = Rc::new(RefCell::new(Vec::new()));
        let (into, screen) = (opened.clone(), table.screen.clone());
        table.cx.update(|_, cx| {
            cx.subscribe(&screen, move |_, open: &Open, _| {
                into.borrow_mut().push(*open)
            })
            .detach();
        });
        opened
    }

    #[gpui_kit::test]
    fn the_first_opening_asks_for_one_key_and_says_where_it_is(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        assert!(!table.playing(), "nothing plays by itself");
        assert_eq!(table.label("play-sentence"), "Put your right thumb on C");
        assert_eq!(
            table.label("play-line"),
            "First C right of the middle, left of two black keys. \
             Then the others as the hand shows."
        );
        assert_eq!(table.label("play-back"), "Home");
        assert_eq!(table.label("play-step"), "Step 1 of 8");
        assert_eq!(table.label("transport-play"), "Hear it first");
        assert_eq!(table.label("play-row"), "", "no row, and no zero");
        assert!(table.has("play-tries"));
        assert!(!table.has("play-fingers"), "the hand on the keys says it");
        table.show_the_hands(false);
        assert_eq!(
            table.label("play-sentence"),
            "Press C with your right thumb"
        );
        assert_eq!(
            table.label("play-line"),
            "First C right of the middle, left of two black keys."
        );
        assert!(table.has("play-fingers"), "what the numbers are");
        assert!(!table.has("play-connect") && !table.has("play-passed"));
    }

    /// Its first note is too far after the start for the key to be judged by it; where it is there at
    /// once, the key counts.
    #[gpui_kit::test]
    fn the_first_key_starts_a_step_that_waits(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.strike(73);
        table.cx.run_until_parked();
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
        assert_eq!(judged(&mut table), 0, "it only started it");
    }

    #[gpui_kit::test]
    fn the_key_that_starts_a_step_on_its_first_note_is_played(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        table.strike(72);
        table.cx.run_until_parked();
        assert!(table.playing());
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            let said = t.judged().unwrap().1;
            assert_eq!(said.len(), 1);
            assert_ne!(said[0].grade, Grade::Wrong);
        });
    }

    #[gpui_kit::test]
    fn hands_and_fingers_in_more_hides_all_of_it_and_is_kept(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "five-fingers.musicxml", &[]);
        let config = table.home.path().join("config");
        let folder = config.clone();
        table
            .screen
            .update(table.cx, |screen, _| screen.config = Some(folder));
        table.settle();
        let (tips, plates) = hands_written();
        // Not all five: a finger pushed off its key by the one on D sharp has no number.
        assert!(
            tips.contains(&(Hand::Right, 1)),
            "the hand is there: {tips:?}"
        );
        let with_suggestions = fingers_written();
        assert!(plates > 0, "the score writes some");
        for shown in [false, true] {
            table.in_more(|table| {
                table.click("more-hands");
                assert!(table.has("play-more-list"), "it stays open");
                assert_eq!(table.has("more-whose-fingers"), shown);
            });
            table.settle();
            let (tips, plates) = hands_written();
            assert_eq!((tips.is_empty(), plates == 0), (!shown, !shown));
            let line = table.label("play-line");
            assert_eq!(line.contains("as the hand shows"), shown, "{line}");
            assert_eq!(config::read(&config).unwrap().hands, shown);
        }
        assert_eq!(fingers_written(), with_suggestions);
    }

    #[gpui_kit::test]
    fn a_note_the_score_gives_no_finger_has_one_suggested_without_a_plate(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.settle();
        let (tips, plates) = hands_written();
        assert!(!tips.is_empty());
        assert_eq!(plates, 0, "nothing is written in this piece");
        assert!(fingers_written() > 0);
        table.show_the_hands(false);
        assert_eq!(fingers_written(), 0);
    }

    #[gpui_kit::test]
    fn only_the_hands_he_plays_are_on_the_keys(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece_in_parts(4));
        table.click("rail-leave");
        for (id, right, left) in [
            ("transport-hands-right", true, false),
            ("transport-hands-left", false, true),
            ("transport-hands-both", true, true),
            ("transport-hands-listen", false, false),
        ] {
            table.click(id);
            table.settle();
            let (tips, _) = hands_written();
            let has = |hand| tips.iter().any(|(of, _)| *of == hand);
            assert_eq!((has(Hand::Right), has(Hand::Left)), (right, left), "{id}");
        }
    }

    /// A piece engraved, off its ladder, the fingers suggested placed on its score.
    fn a_score_with_its_fingers(cx: &mut TestAppContext) -> (Table<'_>, Entity<ScoreView>) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        let score = table.screen.read_with(table.cx, |screen, _| {
            let State::Ready(ready) = &screen.state else {
                panic!("no piece");
            };
            ready.score.clone().expect("it is engraved")
        });
        (table, score)
    }

    #[gpui_kit::test]
    fn the_score_shows_the_fingers_of_the_hands_he_plays_with_the_hands(cx: &mut TestAppContext) {
        let (mut table, score) = a_score_with_its_fingers(cx);
        let shown = |table: &mut Table| {
            table.settle();
            let shown = score.read_with(table.cx, |score, _| score.fingers_shown());
            shown.map_or((false, false), |(_, hands)| (hands.right, hands.left))
        };
        let transport = table.transport();
        for (playing, right, left) in [
            (Playing::Right, true, false),
            (Playing::Left, false, true),
            (Playing::Listen, false, false),
            (Playing::Both, true, true),
        ] {
            transport.update(table.cx, |t, cx| t.set_playing(playing, cx));
            assert_eq!(shown(&mut table), (right, left), "{playing:?}");
        }
        table.show_the_hands(false);
        assert_eq!(shown(&mut table), (false, false), "put away with the hands");
        table.show_the_hands(true);
        assert_eq!(shown(&mut table), (true, true), "back with them");
    }

    #[gpui_kit::test]
    fn a_key_places_no_finger_of_the_score_again(cx: &mut TestAppContext) {
        let (mut table, score) = a_score_with_its_fingers(cx);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| {
            t.set_playing(Playing::Both, cx);
            t.set_wait(true, cx);
        });
        table.press("space");
        table.tick();
        table.settle();
        let now = |table: &mut Table| {
            score.read_with(table.cx, |score, _| {
                let (placed, _) = score.fingers_shown().expect("they are placed");
                (placed, score.images())
            })
        };
        let (placed, images) = now(&mut table);
        assert!(placed.count() > 0 && !images.is_empty());
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        let from = table.clock().position_ms();
        for note in timeline.notes().iter().take(6) {
            table.strike(note.key);
            table.tick();
            table.cx.run_until_parked();
            let (still, drawn) = now(&mut table);
            assert!(Arc::ptr_eq(&placed, &still), "placed again");
            let kept = |image| drawn.iter().any(|it| Arc::ptr_eq(it, image));
            assert!(images.iter().all(kept), "a page drawn again");
        }
        table.settle();
        assert!(table.clock().position_ms() > from, "no key was waited for");
        assert!(Arc::ptr_eq(&placed, &now(&mut table).0), "placed again");
    }

    fn leaves_the_step_on_its_row(mut table: Table<'_>) {
        for height in [700., 560.] {
            table.resize(1100., height);
            // One row more takes from the keys what the hand at rest needs.
            let (said, step) = (table.bounds("play-line"), table.bounds("play-step"));
            assert!(step.left() > said.right(), "{height}: {said:?} {step:?}");
            assert!(step.top() < said.bottom(), "{height}: {said:?} {step:?}");
        }
    }

    #[gpui_kit::test]
    fn where_the_hand_goes_leaves_the_step_on_its_row(cx: &mut TestAppContext) {
        leaves_the_step_on_its_row(Table::open_fixture(cx, "five-fingers.musicxml", &[]));
    }

    /// `keys`, a beat each, twice.
    fn a_right_hand_on(keys: [u8; 8]) -> Timeline {
        let notes = keys.into_iter().cycle().take(16).enumerate();
        let notes = notes.map(|(beat, key)| Note {
            key,
            velocity: 90,
            on_ms: beat as f64 * 500.,
            off_ms: beat as f64 * 500. + 500.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        });
        let bars = (0..4).map(|bar| f64::from(bar) * MEASURE).collect();
        Timeline::new(notes.collect(), bars, 4. * MEASURE)
    }

    /// The longest place a white key has, then the rest of the hand.
    #[gpui_kit::test]
    fn the_longest_place_of_a_hand_leaves_the_step_on_its_row(cx: &mut TestAppContext) {
        let low = a_right_hand_on([47, 48, 50, 52, 53, 52, 50, 48]);
        let mut table = Table::open_on(cx, &[], true, low);
        assert_eq!(
            table.label("play-line"),
            "Second B left of the middle, right of three black keys. \
             Then a finger per white key."
        );
        leaves_the_step_on_its_row(table);
    }

    /// Notes far under the staff, then three staves: the higher the score, the less is left to the keys.
    #[gpui_kit::test]
    fn under_a_tall_score_a_hand_is_drawn_only_on_keys_high_enough(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "far-ledger-lines.musicxml", &[]);
        for size in [(1100., 560.), (900., 560.)] {
            assert!(table.hand_at_rest(size), "{size:?}: there is room for it");
        }
    }

    #[gpui_kit::test]
    fn under_the_tallest_score_there_are_the_numbers_at_least(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        for size in [(1100., 560.), (900., 560.)] {
            table.hand_at_rest(size);
        }
    }

    /// From its highest key down to a black one, which has no place to say: the first note is said.
    #[gpui_kit::test]
    fn the_longest_first_note_leaves_the_step_on_its_row(cx: &mut TestAppContext) {
        let high = a_right_hand_on([73, 71, 70, 68, 66, 68, 70, 71]);
        let mut table = Table::open_on(cx, &[], true, high);
        let line = table.label("play-line");
        let said = "Then the others as the hand shows. The first note is C";
        assert!(line.starts_with(said), "{line}");
        assert!(line.ends_with(", with your little finger."), "{line}");
        leaves_the_step_on_its_row(table);
    }

    #[gpui_kit::test]
    fn where_the_hands_go_is_said_clear_of_the_points(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece_in_parts(4));
        table.click("rail-leave");
        for (width, height) in SIZES {
            table.resize(width, height);
            for id in ["transport-hands-right", "transport-hands-both"] {
                table.click(id);
                let line = table.label("play-line");
                assert!(line.contains("right ") && line.contains(" on "), "{line}");
                let (said, points) = (table.bounds("play-line"), table.bounds("play-points"));
                assert!(said.left() > points.right(), "{width}: {said:?} {points:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn with_no_piano_connected_the_hands_heard_are_shown_to_play_along(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece_in_parts(4));
        table.click("rail-leave");
        table.click("transport-hands-listen");
        assert!(
            hands_written().0.is_empty(),
            "with a piano, he only listens"
        );
        table.plug(false);
        table.settle();
        let (tips, _) = hands_written();
        for hand in [Hand::Right, Hand::Left] {
            assert!(tips.iter().any(|(of, _)| *of == hand), "{hand:?}: {tips:?}");
        }
    }

    #[gpui_kit::test]
    fn once_the_last_note_is_struck_the_hand_stays_on_it(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.click("transport-hands");
        table.click("hands-right");
        table.more("more-wait");
        table.click("transport-play");
        let last = table.screen.read_with(table.cx, |screen, _| {
            let State::Ready(ready) = &screen.state else {
                panic!("no piece");
            };
            ready.timeline.notes().last().copied().expect("a note")
        });
        let beats = (last.on_ms / 500.).round() as u32;
        for beat in (1..=beats).filter(|beat| beat % 4 != 0) {
            table.go_to(f64::from(beat) * 500.);
            table.strike(72 + (beat % 4) as u8);
            table.tick();
        }
        table.go_to(last.on_ms + 20.);
        // Its frames alone: more time would take the piece to its end.
        for _ in 0..3 {
            table.cx.update(|window, _| window.refresh());
            table.cx.run_until_parked();
        }
        assert!(table.playing());
        let played = table.screen.read_with(table.cx, |screen, _| {
            let drawn = &screen.hands_over.as_ref().expect("the hands").drawn[0];
            let fingers = drawn.keys.into_iter().zip(drawn.plays);
            let played = fingers.filter(|(_, plays)| *plays).map(|(key, _)| key);
            played.collect::<Vec<_>>()
        });
        assert_eq!(played, [Some(75)]);
    }

    #[gpui_kit::test]
    fn while_the_music_waits_a_finger_is_lit_only_as_its_note_is_due(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.clock().hold_time();
        table.click("transport-hands");
        table.click("hands-right");
        table.more("more-wait");
        table.settle();
        let lit = |table: &mut Table<'_>| {
            for _ in 0..3 {
                table.cx.update(|window, _| window.refresh());
                table.cx.run_until_parked();
            }
            table.screen.read_with(table.cx, |screen, _| {
                let drawn = &screen.hands_over.as_ref().expect("the hands").drawn[0];
                let fingers = drawn.keys.into_iter().zip(drawn.plays);
                let lit = fingers.filter(|(_, plays)| *plays);
                lit.filter_map(|(key, _)| key).collect::<Vec<_>>()
            })
        };
        assert_eq!(lit(&mut table), [73], "where to put the hand");
        table.click("transport-play");
        table.go_to(500.);
        assert_eq!(lit(&mut table), [73], "the music waits for it");
        table.strike(73);
        assert_eq!(lit(&mut table), [73], "it sounds, the next is not due");
        // Over at 900. The next, due at 1 000, is struck a little early.
        table.go_to(950.);
        table.strike(74);
        assert!(lit(&mut table).is_empty(), "neither is due");
        table.go_to(1_000.);
        assert_eq!(lit(&mut table), [74], "the one struck early is due");
    }

    #[gpui_kit::test]
    fn more_is_scrolled_to_its_last_line_and_clicked_at_every_size(cx: &mut TestAppContext) {
        // With all "More" can have: it is longer than the lower windows.
        let passed: &[(&str, &[u32])] = &[("1-4", &[0, 1, 2, 3, 4])];
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", passed);
        let asked = asked_to_open(&mut table);
        for (at, (width, height)) in SIZES.into_iter().enumerate() {
            table.resize(width, height);
            table.in_more(|table| {
                table.in_reach("more-hands", Some("play-more-list"));
                table.in_reach("more-help", Some("play-more-list"));
                table.click("more-help");
            });
            assert_eq!(asked.borrow().len(), at + 1, "{width}x{height}");
            table.come_back();
        }
    }

    /// A key as the screen names it, on a piece with no score.
    fn named(table: &mut Table<'_>, key: u8) -> String {
        let names = table
            .screen
            .read_with(table.cx, |screen, _| screen.settings.note_names);
        spelling::key_name(key, names)
    }

    #[gpui_kit::test]
    fn a_step_under_way_asks_for_each_key_in_turn(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.show_the_hands(false);
        table.press("space");
        for beat in 1..4_u8 {
            table.go_to(f64::from(beat) * 500.);
            table.tick();
            let asked = format!("Press {}", named(&mut table, 72 + beat));
            assert_eq!(table.label("play-sentence"), asked);
            assert_eq!(table.label("play-line"), "The music waits for you.");
            table.strike(72 + beat);
        }
        assert_eq!(table.label("play-row"), "3 in a row");
        assert_ne!(table.label("play-points"), "0 points");
        assert_eq!(
            table.label("play-tries"),
            "These 4 bars, 3 times without a mistake"
        );
    }

    #[gpui_kit::test]
    fn a_key_held_shows_its_bonus_and_the_pedal_holds_none(cx: &mut TestAppContext) {
        let long = Note {
            key: 60,
            velocity: 80,
            on_ms: 0.,
            off_ms: 1_000.,
            hand: Hand::Left,
            part: 0,
            measure: 0,
            element: None,
        };
        let timeline = Timeline::new(vec![long], vec![0.], 4_000.);
        let mut table = Table::open_on(cx, &[], true, timeline);
        hold_nothing();
        table.clock().hold_time();
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_playing(Playing::Both, cx));
        table.press("space");
        table.strike(60);
        let screen = table.screen.clone();
        screen.update(table.cx, |screen, _| {
            screen.on_pedal(Pedal {
                value: 127,
                at: Instant::now(),
            });
        });
        table.tick();
        assert_eq!(table.label("play-points"), "100 points");
        hold_for(500);
        table.tick();
        let said = "100 points, 25 more for keys held";
        assert_eq!(table.label("play-points"), said);
        let released = Played {
            key: 60,
            velocity: 0,
            at: held_until(table.clock().now()),
        };
        screen.update(table.cx, |screen, cx| screen.on_played(released, cx));
        hold_for(500);
        table.tick();
        assert_eq!(table.label("play-points"), said, "the pedal is still down");
    }

    #[gpui_kit::test]
    fn a_wrong_key_is_named_and_takes_no_point_away(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        table.run(false);
        assert_eq!(table.label("play-tries"), "1 of 3 times without a mistake");
        for beat in 1..4_u8 {
            table.go_to(f64::from(beat) * 500.);
            table.strike(72 + beat);
        }
        table.go_to(2_500.);
        let points = table.points();
        table.strike(76);
        let (wrong, right) = (named(&mut table, 76), named(&mut table, 73));
        assert_eq!(
            table.label("play-sentence"),
            format!("That was {wrong}. Press {right}, the lit key")
        );
        assert_eq!(
            table.label("play-line"),
            "Your points stay. The 3 tries start again."
        );
        assert_eq!(table.points(), points);
        assert_eq!(table.clean(), 0);
        assert_eq!(
            table.label("play-tries"),
            "These 4 bars, 3 times without a mistake"
        );
        // The row is over: the longest is said, never a zero.
        let counted = table.counted().unwrap();
        assert!(counted.row == 0 && counted.longest >= 3, "{counted:?}");
        let longest = format!("Longest: {} in a row", counted.longest);
        assert_eq!(table.label("play-row"), longest);
    }

    #[gpui_kit::test]
    fn a_step_passed_says_what_it_earned_and_what_comes_next(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.pass_the_step();
        assert!(!table.playing());
        for (id, said) in [
            ("passed-title", "Right hand learned"),
            ("passed-line", "Bars 1 to 4, slowly."),
            ("passed-tries", "3 times without a mistake"),
            ("passed-points", "points"),
            ("passed-row", "right keys in a row"),
            ("passed-next", "Next: the left hand, same bars"),
            ("rail-go-on", "Go on"),
            ("passed-again", "Play the right hand again"),
            ("passed-stop", "Stop for today"),
        ] {
            assert_eq!(table.label(id), said);
        }
        // Only Space goes on: what is under it does not move.
        let before = table.stands();
        for key in ["v", "left", "right", "h", "n"] {
            table.press(key);
        }
        assert_eq!(table.stands(), before);
        assert!(table.has("play-passed"));
        table.click("rail-go-on");
        assert!(table.playing() && !table.has("play-passed"));
        assert_eq!(table.played(), (Playing::Left, 50, Some((0, 3))));
    }

    #[gpui_kit::test]
    fn a_step_passed_is_played_again_or_left_for_today(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.pass_the_step();
        table.click("passed-again");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Right, 50, Some((0, 3))));
        for _ in 0..3 {
            table.run(false);
        }
        assert_eq!(table.label("passed-title"), "Right hand played again");
        let mut over = table.over_home();
        over.left(|over| over.cx.update(|window, cx| window.click("passed-stop", cx)));
        assert_step_kept(&over.store, &over.id);
    }

    #[gpui_kit::test]
    fn without_a_piano_the_guide_plays_the_part_and_offers_to_connect_one(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        assert_eq!(
            table.label("play-sentence"),
            "Press play, and watch the keys of the right hand"
        );
        assert_eq!(table.label("transport-play"), "Play it for me");
        for counted in ["play-tries", "play-points", "play-row"] {
            assert!(!table.has(counted), "{counted}");
        }
        // Listening is what he does already.
        table.click("transport-hands");
        assert!(table.has("hands-both") && !table.has("hands-listen"));
        table.click("hands-guide");
        assert!(!table.has("hands-guide") && table.has("play-step"));
        table.press("space");
        assert_eq!(
            table.label("play-sentence"),
            "Watch the keys of the right hand"
        );
        let opened = asked_to_open(&mut table);
        table.click("play-connect");
        table.click("play-more");
        table.click("more-help");
        assert_eq!(*opened.borrow(), [Open::Connect, Open::Help]);
    }

    #[gpui_kit::test]
    fn without_a_piano_and_out_of_the_guide_there_are_hands_to_hear(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        table.click("rail-leave");
        assert_eq!(table.label("play-sentence"), "Listening to the left hand");
        assert_eq!(
            table.label("play-line"),
            "No piano is connected, so nothing is counted. Play along on any piano."
        );
        assert!(table.has("play-connect") && !table.has("play-points"));
        assert!(!table.has("transport-hands-listen"));
        table.click("transport-hands-both");
        assert_eq!(table.label("play-sentence"), "Listening to both hands");
        assert!(!table.offers("more-wait"));
    }

    #[gpui_kit::test]
    fn hands_chosen_leave_the_guide_and_say_who_plays_what(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.click("transport-hands");
        table.click("hands-both");
        assert_eq!(table.played(), (Playing::Both, 100, None));
        assert_eq!(table.label("play-sentence"), "You play both hands");
        let line = table.label("play-line");
        assert!(line.starts_with("Left "), "{line}");
        assert!(line.ends_with(", the others as shown."), "{line}");
        table.show_the_hands(false);
        assert!(table.label("play-line").starts_with("Press Start."));
        table.show_the_hands(true);
        assert_eq!(table.label("transport-play"), "Start");
        assert_eq!(table.label("play-points"), "0 points");
        assert!(!table.has("play-tries") && !table.has("play-step"));
        table.click("transport-hands-right");
        assert_eq!(table.label("play-sentence"), "You play the right hand");
        table.click("transport-speed");
        table.click("speed-75");
        assert!(!table.has("play-speed-list"));
        assert_eq!(table.played(), (Playing::Right, 75, None));
        table.more("more-wait");
        let transport = table.transport();
        assert!(transport.read_with(table.cx, |t, _| t.practice().choice().wait));
        table.click("transport-play");
        table.tick();
        assert!(table.playing());
        assert_eq!(
            table.label("play-line"),
            "The computer plays the other hand. The music waits for you."
        );
    }

    #[gpui_kit::test]
    fn just_listening_counts_nothing_and_says_so(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.click("rail-leave");
        table.click("transport-hands-listen");
        assert_eq!(table.label("play-sentence"), "Just listen");
        assert_eq!(
            table.label("play-line"),
            "The computer plays both hands, so nothing is counted."
        );
        assert!(!table.offers("more-wait"), "there is nothing to wait for");
        table.press("space");
        table.go_to(500.);
        table.strike(73);
        table.tick();
        assert_eq!((judged(&mut table), table.counted()), (0, None));
        assert!(!table.has("play-points") && !table.has("play-tries"));
    }

    #[gpui_kit::test]
    fn a_few_bars_are_dragged_over_and_repeated_until_he_stops_them(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.click("rail-leave");
        table.more("more-repeat");
        assert_eq!(
            table.label("play-sentence"),
            "Which bars do you want to repeat?"
        );
        table.settle();
        let view = table.score_view();
        let score = view.read_with(table.cx, |view, _| view.score().clone());
        let [from, to] = [0, 1].map(|bar: usize| {
            let measure = &score.measures()[bar];
            let page = table.bounds(("score-page", measure.page));
            let k = f32::from(page.size.width) / score.page_size(measure.page).0;
            let area = measure.area;
            let (x, y) = ((area.left + area.right) / 2., (area.top + area.bottom) / 2.);
            page.origin + point(px(x * k), px(y * k))
        });
        let none = Modifiers::default();
        table.cx.simulate_mouse_down(from, MouseButton::Left, none);
        table.cx.simulate_mouse_move(to, MouseButton::Left, none);
        table.settle();
        table.cx.simulate_mouse_up(to, MouseButton::Left, none);
        table.cx.run_until_parked();
        assert_eq!(table.repeated(), Some((0, 1)));
        assert_eq!(table.label("play-sentence"), "Repeating bars 1 and 2");
        assert_eq!(table.label("play-stop-repeating"), "Stop repeating");
        table.click("play-stop-repeating");
        assert_eq!(table.repeated(), None);
        assert!(!table.has("play-stop-repeating"));
    }

    /// The passages that go round, by their first and last bars from 0.
    fn passages_of(table: &mut Table<'_>) -> Vec<(usize, usize)> {
        table.clock().looped().as_slice().to_vec()
    }

    fn element(id: String) -> ElementId {
        ElementId::Name(id.into())
    }

    /// Bars 2, 5 and 8 of [`piece`] repeated by the player, no end, nothing playing.
    fn repeating(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = Table::open(cx, &[], true);
        table.clock().hold_time();
        on_his_own(&mut table, Playing::Both);
        table.click("repeat-choose");
        assert!(table.has("play-bars"));
        for bar in HARD {
            table.click(element(format!("bar-{bar}")));
        }
        table.click("bars-done");
        assert_eq!(passages_of(&mut table), HARD.map(|bar| (bar, bar)));
        table
    }

    #[gpui_kit::test]
    fn a_passage_taken_out_of_the_title_leaves_the_others_and_can_be_put_back(
        cx: &mut TestAppContext,
    ) {
        let mut table = repeating(cx);
        assert_eq!(table.label("play-sentence"), "Repeating bars 2, 5 and 8");
        table.click("passage-1-out");
        assert_eq!(passages_of(&mut table), [(1, 1), (7, 7)]);
        assert_eq!(table.label("play-sentence"), "Repeating bars 2 and 8");
        assert_eq!(table.label("play-message"), "Bar 5 taken out.");
        table.click("play-message-action");
        assert_eq!(passages_of(&mut table), HARD.map(|bar| (bar, bar)));
        assert!(!table.has("play-message"));
    }

    #[gpui_kit::test]
    fn the_passage_played_taken_out_the_next_one_is_played_or_the_first_after_the_last(
        cx: &mut TestAppContext,
    ) {
        let mut table = repeating(cx);
        table.press("space");
        // In bar 5, then in the last of what is left.
        for (from, out, to) in [(4, "passage-1-out", 7), (7, "passage-1-out", 1)] {
            table.clock().seek_ms(from as f64 * MEASURE + 700.);
            table.tick();
            table.click(out);
            assert_eq!(table.clock().position_ms(), to as f64 * MEASURE, "{out}");
            assert!(table.playing());
        }
        assert_eq!(passages_of(&mut table), [(1, 1)]);
    }

    /// These bars repeated, each alone.
    fn repeat_of(bars: &[usize]) -> Option<Repeat> {
        Some(Repeat {
            passages: Passages::of(bars.iter().map(|&bar| (bar, bar))),
            goal: Goal::NoEnd,
        })
    }

    #[gpui_kit::test]
    fn every_control_of_the_repeat_is_reached_and_clicked_at_every_size(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.plug(true);
        on_his_own(&mut table, Playing::Both);
        let click = |table: &mut Table<'_>, id: &'static str| {
            table.in_reach(id, None);
            table.click(id);
        };
        for (width, height) in SIZES {
            table.resize(width, height);
            click(&mut table, "repeat-choose");
            for id in ["bar-0", "bar-3", "bars-done"] {
                click(&mut table, id);
            }
            assert_eq!(passages_of(&mut table), [(0, 0), (3, 3)], "{width}");
            for (id, left) in [
                ("repeat-add", [(0, 0), (3, 3)]),
                ("bars-done", [(0, 0), (3, 3)]),
                ("passage-0", [(0, 0), (3, 3)]),
                ("passage-to-more", [(0, 1), (3, 3)]),
                ("passage-from-more", [(1, 1), (3, 3)]),
                ("passage-from-less", [(0, 1), (3, 3)]),
                ("passage-to-less", [(0, 0), (3, 3)]),
                ("passage-done", [(0, 0), (3, 3)]),
            ] {
                click(&mut table, id);
                assert_eq!(passages_of(&mut table), left, "{id} at {width}x{height}");
            }
            click(&mut table, "passage-1");
            click(&mut table, "passage-take-out");
            assert_eq!(passages_of(&mut table), [(0, 0)]);
            click(&mut table, "play-message-action");
            click(&mut table, "passage-0-out");
            assert_eq!(passages_of(&mut table), [(3, 3)]);
            click(&mut table, "play-message-action");
            click(&mut table, "repeat-rounds");
            for (id, means) in [
                ("rounds-before", "3 times in a row"),
                ("rounds-count", "after"),
                ("rounds-more", "after"),
                ("rounds-less", "after"),
                ("rounds-after", "until you stop it"),
            ] {
                click(&mut table, id);
                let said = table.label("rounds-means");
                assert!(said.contains(means), "{id} at {width}x{height}: {said}");
            }
            click(&mut table, "rounds-done");
            click(&mut table, "play-stop-repeating");
            assert!(passages_of(&mut table).is_empty());
            click(&mut table, "play-message-action");
            click(&mut table, "play-stop-repeating");
        }
    }

    #[gpui_kit::test]
    fn where_the_hands_go_is_said_whole_beside_the_longest_goal(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece_in_parts(8));
        on_his_own(&mut table, Playing::Both);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| {
            t.edit(repeat_of(&[0, 2, 4]), None, cx);
            t.set_goal(Goal::Clean, cx);
        });
        for (width, height) in SIZES {
            table.resize(width, height);
            table.settle();
            let line = table.label("play-line");
            assert!(line.contains("right ") && line.contains(" on "), "{line}");
            let whole = table.cx.update(|window, _| {
                let weight = gpui_kit::FontWeight::NORMAL;
                crate::play_parts::width_of(&line, 14., weight, window)
            });
            // On two lines at most, cut past them; words do not fill the first to its end.
            let room = f32::from(table.bounds("play-line").size.width);
            assert!(whole < 1.9 * room, "{width}: {whole} in twice {room}");
            let points = table.bounds("play-points");
            assert!(table.bounds("play-line").top() >= points.bottom() - px(4.));
        }
    }

    #[gpui_kit::test]
    fn the_plus_of_the_rounds_stays_under_the_pointer(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        table.click("repeat-rounds");
        table.click("rounds-count");
        let before = ["rounds-less", "rounds-more"].map(|id| table.bounds(id));
        for count in 4..=20 {
            table.click("rounds-more");
            let said = table.label("rounds-means");
            assert!(said.contains(&format!("after {count} rounds")), "{said}");
            let now = ["rounds-less", "rounds-more"].map(|id| table.bounds(id));
            assert_eq!(now, before, "{count}");
        }
        // Twenty is the most: it is off.
        table.click("rounds-more");
        assert!(table.label("rounds-means").contains("after 20 rounds"));
    }

    #[gpui_kit::test]
    fn the_notes_and_the_keyboard_stay_where_they_are_as_the_repeat_changes(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        let transport = table.transport();
        for (width, height) in SIZES {
            table.resize(width, height);
            transport.update(table.cx, |t, cx| t.edit(repeat_of(&[0]), None, cx));
            table.settle();
            let before = table.bounds("play-notes");
            let some: Vec<usize> = (0..12).map(|at| 2 * at).collect();
            for (what, bars) in [("three", &some[..3]), ("many", &some[..]), ("none", &[])] {
                transport.update(table.cx, |t, cx| t.edit(repeat_of(bars), None, cx));
                table.settle();
                assert_eq!(
                    table.bounds("play-notes"),
                    before,
                    "{what}, {width}x{height}"
                );
            }
            transport.update(table.cx, |t, cx| t.edit(repeat_of(&some[..3]), None, cx));
            table.settle();
            table.click("passage-0");
            assert_eq!(
                table.bounds("play-notes"),
                before,
                "a passage, {width}x{height}"
            );
            table.click("passage-done");
        }
    }

    #[gpui_kit::test]
    fn a_message_never_covers_a_key(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        let transport = table.transport();
        for (width, height) in SIZES {
            table.resize(width, height);
            transport.update(table.cx, |t, cx| t.edit(repeat_of(&[0, 3]), None, cx));
            table.settle();
            table.click("passage-1-out");
            let tall = table.screen.read_with(table.cx, |screen, _| {
                screen.hands_board.get().expect("the keys are painted").tall
            });
            let keys = table.bounds("play-notes").bottom() - px(tall);
            let message = table.bounds("play-message");
            assert!(
                message.bottom() <= keys,
                "{width}x{height}: {message:?}, {keys:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_passage_is_added_up_to_the_most_and_past_it_the_grid_says_why(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, piece(140));
        on_his_own(&mut table, Playing::Both);
        let transport = table.transport();
        let short: Vec<usize> = (1..MOST_PASSAGES).map(|at| 2 * at + 3).collect();
        transport.update(table.cx, |t, cx| t.edit(repeat_of(&short), None, cx));
        table.cx.run_until_parked();
        table.click("repeat-add");
        assert_ne!(table.label("bars-why"), FULL);
        table.click("bar-1");
        assert_eq!(
            passages_of(&mut table).len(),
            MOST_PASSAGES,
            "the last that can be"
        );
        assert_eq!(table.label("bars-why"), FULL);
        let full = passages_of(&mut table);
        table.click("bar-3");
        assert_eq!(passages_of(&mut table), full, "one too many");
        assert_eq!(table.label("bars-why"), FULL);
    }

    /// Two bars, a repeat sign, then a third.
    #[gpui_kit::test]
    fn a_bar_played_again_is_told_from_its_first_time_and_reached(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "round-and-back.musicxml", &[]);
        table.click("rail-leave");
        table.click("repeat-choose");
        // Between the last bar and its first one again, the room of the word that says so.
        let [first, second, again, on] =
            ["bar-0", "bar-1", "bar-2", "bar-4"].map(|id| table.bounds(id));
        assert!(second.left() - first.right() < px(8.));
        assert!(again.left() - second.right() > first.size.width);
        assert!(on.left() - table.bounds("bar-3").right() > first.size.width);
        table.click("bar-2");
        assert_eq!(passages_of(&mut table), [(2, 2)]);
        assert_eq!(table.label("play-sentence"), "Repeating bar 1 (2nd time)");
    }

    #[gpui_kit::test]
    fn the_music_of_the_bars_chosen_has_its_own_name(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "exercise-in-c.musicxml", &[]);
        table.click("rail-leave");
        table.click("repeat-choose");
        table.click("bar-1");
        assert_eq!(table.label("excerpt"), "The music of the bars you choose");
        assert_eq!(table.label("bars-look"), "Bar 2");
    }

    #[gpui_kit::test]
    fn an_edit_leaves_no_note_sounding_and_strikes_none_twice(cx: &mut TestAppContext) {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        library.import(&fixture("exercise-in-c.musicxml")).unwrap();
        let output = Arc::new(Deviceless::default());
        let mut table = Table::reopen_on(cx, home, output.clone());
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.edit(repeat_of(&[0, 3, 5]), None, cx));
        table.press("space");
        table.sounds();
        table.clock().seek_ms(0.);
        let before = output.render(50);
        assert!(!before.ringing.is_empty(), "a note sounds");
        // Bars not played now, and the rounds: what sounds goes on.
        transport.update(table.cx, |t, cx| {
            t.edit(repeat_of(&[0, 5]), None, cx);
            t.set_goal(Goal::Rounds(5), cx);
        });
        let after = output.render(10);
        assert_eq!(
            (after.ringing, after.struck),
            (before.ringing, before.struck)
        );
        // The bar played: its notes are let go, those of the next one sound.
        transport.update(table.cx, |t, cx| t.edit(repeat_of(&[5]), None, cx));
        let mut ringing = output.render(10).ringing;
        let mut due: Vec<u8> = transport.read_with(table.cx, |t, _| {
            let timeline = &t.player().timeline;
            let start = timeline.measure_start_ms(5).unwrap();
            let there = |on: f64| (start - 1.0..start + 9.).contains(&on);
            let notes = timeline.notes().iter().filter(|note| there(note.on_ms));
            notes.map(|note| note.key).collect()
        });
        ringing.sort_unstable();
        due.sort_unstable();
        assert_eq!(ringing, due);
    }

    #[gpui_kit::test]
    fn a_key_held_through_an_edit_and_let_go_after_is_no_mistake(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        table.press("space");
        table.go_to(MEASURE + 500.);
        for key in [73, 49] {
            table.strike(key);
        }
        let (points, said) = (table.points(), judged(&mut table));
        table.click("passage-2-out");
        for key in [73, 49] {
            let released = Played {
                key,
                velocity: 0,
                at: table.clock().now(),
            };
            let screen = table.screen.clone();
            screen.update(table.cx, |screen, cx| screen.on_played(released, cx));
        }
        table.tick();
        assert_eq!((table.points(), judged(&mut table)), (points, said));
    }

    #[gpui_kit::test]
    fn an_edit_of_other_bars_does_not_move_the_music(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        table.press("space");
        table.go_to(MEASURE + 700.);
        let before = table.clock().snapshot();
        table.click("passage-2-out");
        assert_eq!(table.clock().snapshot(), before);
    }

    #[gpui_kit::test]
    fn a_bar_added_and_a_passage_made_longer_are_played(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        table.click("repeat-add");
        table.click(element("bar-3".to_owned()));
        table.click("bars-done");
        assert_eq!(passages_of(&mut table), [(1, 1), (3, 4), (7, 7)]);
        table.click("passage-0");
        table.click("passage-to-more");
        table.click("passage-done");
        // It reaches the one after it: they are one.
        assert_eq!(passages_of(&mut table), [(1, 4), (7, 7)]);
        assert_eq!(table.label("play-sentence"), "Repeating bars 2 to 5 and 8");
        assert_eq!(table.clock().position_ms(), MEASURE);
        table.press("space");
        table.go_to(5. * MEASURE + 100.);
        assert_eq!(table.clock().position_ms(), 7. * MEASURE + 100.);
    }

    #[gpui_kit::test]
    fn the_repeat_ends_after_the_rounds_asked_for_and_goes_on_with_no_end(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        assert_eq!(table.label("repeat-rounds"), "Round 1, no end");
        table.press("space");
        for _ in 0..4 {
            round(&mut table, true);
        }
        assert!(table.playing(), "no end");
        table.click("repeat-rounds");
        table.click("rounds-less");
        assert_eq!(
            table.label("rounds-means"),
            "Stops after 2 rounds, mistakes or not."
        );
        table.click("rounds-done");
        assert!(table.playing(), "it plays again after");
        assert_eq!(table.label("repeat-rounds"), "Round 1 of 2");
        // The one under way does not count: it was begun before.
        for over in 0..2 {
            round(&mut table, true);
            assert!(table.playing(), "{over}");
        }
        round(&mut table, true);
        assert!(!table.playing() && table.has("play-passed"));
        assert_eq!(table.label("passed-title"), "2 rounds done");
        assert_eq!(table.label("passed-line"), "Bars 2, 5 and 8.");
    }

    #[gpui_kit::test]
    fn the_whole_piece_is_back_with_the_same_hand_and_speed_and_the_repeat_offered_for_a_moment(
        cx: &mut TestAppContext,
    ) {
        let mut table = repeating(cx);
        table.click("transport-hands-right");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_speed(50, cx));
        for again in [true, false] {
            table.click("play-stop-repeating");
            assert!(passages_of(&mut table).is_empty() && !table.playing());
            assert_eq!(table.played(), (Playing::Right, 50, None));
            assert_eq!(table.clock().position_ms(), 0.);
            assert_eq!(table.label("play-message"), "The whole piece is back.");
            if again {
                assert_eq!(
                    table.label("play-message-action"),
                    "Repeat bars 2, 5 and 8 again"
                );
                table.click("play-message-action");
                assert_eq!(passages_of(&mut table), HARD.map(|bar| (bar, bar)));
            }
        }
        table.cx.executor().advance_clock(MESSAGE_SHOWN);
        table.cx.run_until_parked();
        assert!(!table.has("play-message"));
    }

    #[gpui_kit::test]
    fn without_a_piano_three_without_a_mistake_is_not_offered(cx: &mut TestAppContext) {
        let mut table = repeating(cx);
        for there in [true, false] {
            table.plug(there);
            table.click("repeat-rounds");
            assert_eq!(table.has("rounds-before"), there);
            assert!(table.has("rounds-count") && table.has("rounds-after"));
            table.click("rounds-done");
        }
    }

    #[gpui_kit::test]
    fn a_step_heard_first_is_not_judged_and_then_waits_with_its_count(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        table.run(false);
        assert_eq!(table.clean(), 1);
        table.click("transport-play");
        assert!(table.playing());
        assert_eq!(table.label("play-sentence"), "Listen to the right hand");
        assert_eq!(table.label("transport-play"), "Pause");
        table.go_to(2. * MEASURE);
        table.strike(73);
        table.tick();
        assert_eq!(judged(&mut table), 0);
        assert!(!table.has("play-points") && !table.has("play-tries"));
        // Heard to its end, it stands on its first key and waits for it.
        table.go_to(4. * MEASURE + 200.);
        table.tick();
        assert_eq!(table.label("transport-play"), "Hear it first");
        table.go_to(500.);
        table.tick();
        assert!(table.clock().held());
        assert_eq!(table.clean(), 1, "the count stays");
        table.strike(73);
        assert_eq!(judged(&mut table), 1, "he is heard again");
    }

    #[gpui_kit::test]
    fn the_points_go_on_from_step_to_step_and_start_at_nothing_out_of_the_guide(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open(cx, &[], true);
        table.press("space");
        let mut before = 0;
        for wrong in [false, true, false, false, false] {
            table.run(wrong);
            let now = table.points();
            assert!(now > before, "{now} after {before}");
            before = now;
        }
        assert!(table.has("play-passed"));
        table.press("space");
        assert_eq!(table.points(), before);
        table.run(false);
        assert!(table.points() > before);
        table.click("rail-leave");
        assert_eq!(table.points(), 0);
    }

    #[gpui_kit::test]
    fn the_bottom_row_holds_on_one_line_at_every_size(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        for (piano, guided) in [(true, true), (true, false), (false, true), (false, false)] {
            table.plug(piano);
            table.click(if guided { "play-guide" } else { "rail-leave" });
            for (width, height, high) in
                [(900., 560., 56.), (1100., 700., 62.), (1900., 1020., 72.)]
            {
                table.fit(width, height);
                let at = format!("{width} by {height}, piano {piano}, guided {guided}");
                let row = table.bounds("transport");
                assert_eq!(row.size.height, px(high), "{at}");
                assert!(row.left() >= px(0.) && row.right() <= px(width), "{at}");
                assert!(row.bottom() <= px(height), "{at}: {row:?}");
                let mut from = row.left();
                for id in ["play", "position", "hands", "speed"] {
                    let id = SharedString::from(format!("transport-{id}"));
                    let one = table.bounds(ElementId::Name(id.clone()));
                    assert!(one.left() >= from, "{at}: {id} at {one:?}, from {from:?}");
                    assert!(one.top() >= row.top() && one.bottom() <= row.bottom());
                    let off = f32::from(one.center().y - row.center().y);
                    assert!(off.abs() <= 1., "{at}: {id} is {off} off the line");
                    from = one.right();
                }
                assert!(from <= row.right(), "{at}: {from:?} in {row:?}");
            }
        }
    }

    /// The sizes every control is in reach at.
    const SIZES: [(f32, f32); 3] = [(1100., 700.), (1100., 560.), (900., 560.)];

    /// The published pieces, laid out and not drawn.
    #[gpui_kit::test]
    fn no_piece_squeezes_the_keyboard_nor_is_cut(cx: &mut TestAppContext) {
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let pieces = std::fs::read_dir(scores).unwrap();
        let mut pieces: Vec<_> = pieces.map(|entry| entry.unwrap().path()).collect();
        pieces.sort();
        assert!(!pieces.is_empty());
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        let (mut squeezed, mut cut, mut smaller) = (Vec::new(), Vec::new(), Vec::new());
        for piece in pieces {
            let name = piece.file_name().unwrap().to_str().unwrap();
            let bytes = std::fs::read(&piece).unwrap();
            let (_, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
            let written = folder.path().join("piece.musicxml");
            std::fs::write(&written, score).unwrap();
            let loaded = Loaded::engraved(engraver.engrave(&written).unwrap(), None).unwrap();
            table.screen.update(table.cx, |screen, cx| {
                screen.view = View::Both;
                screen.ready(loaded, 0., false, cx);
                if let State::Ready(ready) = &screen.state {
                    let score = ready.score.as_ref().expect("it has a score");
                    score.update(cx, |score, _| score.leave_undrawn());
                }
                cx.notify();
            });
            let score = table.score_view();
            for (width, height) in SIZES {
                table.fit(width, height);
                // The room it has is known a frame later.
                table.cx.update(|window, _| window.refresh());
                table.cx.run_until_parked();
                let at = format!("{name} at {width}x{height}");
                let notes = f32::from(table.bounds("play-notes").size.height);
                if notes < NOTES_LEAST {
                    squeezed.push(format!("{at}: {notes}"));
                }
                let strip = f32::from(table.bounds("score-scroll").size.height);
                let (system, share) = table.cx.update(|window, cx| score.read(cx).drawn(window));
                if system > strip + 0.5 {
                    cut.push(format!("{at}: {system} in {strip}"));
                }
                // What is said over it may be a row shorter than the longest.
                if share < 0.999 && notes > NOTES_LEAST + 30. {
                    smaller.push(format!("{at}: {share} over {notes}"));
                }
            }
        }
        assert!(squeezed.is_empty(), "{}: {squeezed:#?}", squeezed.len());
        assert!(cut.is_empty(), "{}: {cut:#?}", cut.len());
        assert!(smaller.is_empty(), "for nothing: {smaller:#?}");
    }

    /// Three staves, which leave too little to the keyboard in the lower windows.
    #[gpui_kit::test]
    fn a_tall_score_keeps_its_size_whatever_is_said_and_wherever_it_is(cx: &mut TestAppContext) {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        library.import(&fixture("three-staves.musicxml")).unwrap();
        // An output that opens: why there is none is said in a line the falling notes make room for.
        let mut table = Table::reopen_on(cx, home, Arc::new(Deviceless::default()));
        for (width, height) in SIZES {
            table.resize(width, height);
            table.click("play-guide");
            table.settle();
            let size = |table: &mut Table<'_>, what: &str| {
                let (view, line) = (table.bounds("score-scroll"), table.bounds("score-cursor"));
                assert!(
                    view.top() <= line.top() && line.bottom() <= view.bottom(),
                    "{what}, {width}x{height}: {line:?} in {view:?}"
                );
                let notes = table.bounds("play-notes").size.height;
                assert!(
                    notes >= px(NOTES_LEAST),
                    "{what}, {width}x{height}: {notes:?}"
                );
                (view.size, table.bounds(("score-page", 0_usize)).size)
            };
            size(&mut table, "guided");
            // The fingers of other hands take another height: the same ones from here.
            table.click("rail-leave");
            table.click("transport-hands-both");
            table.settle();
            let before = size(&mut table, "on his own");
            table.press("a");
            table.press("b");
            table.settle();
            assert_eq!(size(&mut table, "repeating"), before);
            table.press("l");
            table.press("space");
            table.sounds();
            table.go_to(3. * MEASURE);
            table.settle();
            assert_eq!(size(&mut table, "playing"), before);
            table.press("space");
            assert!(!table.playing());
        }
    }

    #[gpui_kit::test]
    fn every_control_is_in_reach_at_every_size(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let here = cx.new(|cx| piano_here::PianoHere::new(|| true, cx));
            piano_here::share(here, cx);
        });
        // A step whose notes fade: they can be brought back.
        let passed: &[(&str, &[u32])] = &[("1-4", &[0, 1, 2, 3, 4])];
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", passed);
        const TOP: [&str; 5] = [
            "play-back",
            "play-guide",
            "rail-leave",
            "piano-chip",
            "play-more",
        ];
        const ROW: [&str; 3] = ["transport-play", "transport-hands", "transport-speed"];
        for (width, height) in SIZES {
            table.resize(width, height);
            for id in TOP.into_iter().chain(ROW).chain(["play-step"]) {
                table.in_reach(id, None);
            }
            table.in_more(|table| {
                for id in [
                    "more-learn-notes",
                    "more-bring-back",
                    "play-view-both",
                    "play-view-falling",
                    "play-view-score",
                    "more-hands",
                    "play-hands",
                    "more-help",
                ] {
                    table.in_reach(id, Some("play-more-list"));
                }
            });
            table.click("transport-hands");
            for id in [
                "hands-guide",
                "hands-right",
                "hands-left",
                "hands-both",
                "hands-listen",
            ] {
                table.in_reach(id, Some("play-hands-list"));
            }
            table.shut();
            table.click("transport-speed");
            for id in ["speed-25", "speed-50", "speed-75", "speed-100"] {
                table.in_reach(id, Some("play-speed-list"));
            }
            table.shut();
            table.click("play-step");
            table.in_reach("steps-back", Some("play-steps"));
            for part in 0..3 {
                let id = ElementId::Name(format!("steps-part-{part}").into());
                table.in_reach(id, Some("play-steps"));
            }
            for step in 1..=8 {
                let id = ElementId::Name(format!("rail-step-{step}").into());
                table.in_reach(id, Some("play-steps"));
            }
            table.shut();

            table.click("rail-leave");
            for id in [
                "transport-hands-right",
                "transport-hands-left",
                "transport-hands-both",
                "transport-hands-listen",
                "transport-play",
                "transport-speed",
            ] {
                table.in_reach(id, None);
            }
            table.click("transport-hands-both");
            table.in_more(|table| {
                for id in ["more-wait", "more-repeat"] {
                    table.in_reach(id, Some("play-more-list"));
                }
            });
            table.press("a");
            table.press("b");
            table.in_reach("play-stop-repeating", None);
            table.press("l");
            table.plug(false);
            table.in_reach("play-connect", None);
            table.plug(true);
            table.click("play-guide");
        }
    }

    #[gpui_kit::test]
    fn the_pause_between_two_steps_is_in_reach_at_every_size(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        table.pass_the_step();
        for (width, height) in SIZES {
            table.resize(width, height);
            for id in [
                "passed-title",
                "passed-tries",
                "passed-points",
                "passed-row",
                "passed-next",
                "rail-go-on",
                "passed-again",
                "passed-stop",
            ] {
                table.in_reach(id, Some("play-passed"));
            }
        }
    }

    /// Out of the guide: in it, those that are its own do nothing.
    #[gpui_kit::test]
    fn every_key_does_what_it_says(cx: &mut TestAppContext) {
        let mut table = Table::open_fixture(cx, "three-staves.musicxml", &[]);
        let backs = Rc::new(Cell::new(0));
        let (heard, screen) = (backs.clone(), table.screen.clone());
        table.cx.update(|_, cx| {
            cx.subscribe(&screen, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
        });
        table.click("rail-leave");
        let transport = table.transport();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        for playing in [true, false] {
            table.press("space");
            assert_eq!(table.playing(), playing);
        }
        table.clock().seek_ms(0.);
        table.press("right");
        assert_eq!(table.clock().measure(&timeline), 1);
        table.press("left");
        assert_eq!(table.clock().measure(&timeline), 0);
        for view in [View::Falling, View::Score, View::Both] {
            table.press("v");
            assert_eq!(table.screen.read_with(table.cx, |s, _| s.view), view);
        }
        table.press("h");
        assert_eq!(table.played().0, Playing::Right);
        for wait in [true, false] {
            table.press("w");
            let choice = transport.read_with(table.cx, |t, _| t.practice().choice());
            assert_eq!(choice.wait, wait);
        }
        table.press("a");
        table.press("right");
        table.press("b");
        assert_eq!(table.repeated(), Some((0, 1)));
        table.press("l");
        assert_eq!(table.repeated(), None);
        let score = table.score_view();
        let zooms = ["-", "+", "-", "0"].map(|key| {
            table.press(key);
            score.read_with(table.cx, |score, _| score.zoom())
        });
        assert!(zooms[0] < 1. && zooms[1] > zooms[0], "{zooms:?}");
        assert_eq!(zooms[3], 1.);
        // Escape closes what is open over the piece, then goes back.
        table.click("play-more");
        table.press("escape");
        assert!(!table.has("play-more-list"));
        assert_eq!(backs.get(), 0);
        table.press("escape");
        assert_eq!(backs.get(), 1);
    }

    /// Where in the piece the key asked is, in ms.
    fn asked_at(table: &mut Table<'_>) -> f64 {
        table.screen.read_with(table.cx, |screen, cx| {
            let State::Ready(ready) = &screen.state else {
                panic!("the piece is there");
            };
            screen.keys_now(ready, cx).0
        })
    }

    /// The figures beside the sentence compare the points with this best.
    fn best_shown(table: &mut Table<'_>) -> Option<play_view::Best> {
        table.screen.read_with(table.cx, |screen, cx| {
            let State::Ready(ready) = &screen.state else {
                panic!("the piece is there");
            };
            screen.figures(ready, cx).expect("it is counted").whole
        })
    }

    #[gpui_kit::test]
    fn the_guide_asks_for_a_key_of_its_part_whatever_he_waits_for_himself(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8)], true);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_wait(true, cx));
        table.clock().seek_ms(0.);
        assert_eq!(asked_at(&mut table), 4. * MEASURE + 500.);
    }

    #[gpui_kit::test]
    fn the_guide_opens_on_its_part_and_comes_back_to_it(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8)], true);
        assert_eq!(table.clock().position_ms(), 4. * MEASURE, "as it opens");
        // Out of it before anything was played, the piece is his from its start.
        table.click("rail-leave");
        assert_eq!(table.clock().position_ms(), 0.);
        table.press("space");
        table.go_to(2. * MEASURE);
        table.click("play-guide");
        assert!(!table.playing());
        assert_eq!(table.clock().position_ms(), 4. * MEASURE, "as it is back");
    }

    #[gpui_kit::test]
    fn the_whole_piece_the_guide_ends_on_is_played_with_both_hands(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[("1-4", 8), ("5-8", 8), ("1-8", 8)], true);
        let said = table.label("play-sentence");
        assert_eq!(said, "Play the whole piece, both hands");
        table.press("space");
        assert!(table.playing());
        assert_eq!(table.played(), (Playing::Both, 100, None));
    }

    #[gpui_kit::test]
    fn bars_heard_as_a_piano_is_plugged_in_are_his_once_they_come_round(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.plug(false);
        on_his_own(&mut table, Playing::Both);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.repeat((0, 1), cx));
        table.press("space");
        table.go_to(MEASURE);
        table.tick();
        table.plug(true);
        table.go_to(MEASURE + 500.);
        table.strike(73);
        assert_eq!(judged(&mut table), 0, "heard to their end");
        table.go_to(2. * MEASURE + 100.);
        table.tick();
        assert!(table.playing());
        table.go_to(500.);
        table.strike(73);
        assert_eq!(judged(&mut table), 1, "he is heard");
    }

    #[gpui_kit::test]
    fn the_hard_bars_are_offered_out_of_the_guide_alone(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        on_his_own(&mut table, Playing::Both);
        table.press("space");
        table.go_to(500.);
        table.strike(100);
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.close_end(cx));
        // The dialog fades away.
        table.settle();
        assert!(table.offers("transport-rework"));
        table.click("play-guide");
        assert!(!table.offers("transport-rework"));
    }

    #[gpui_kit::test]
    fn the_points_are_compared_with_the_best_they_can_beat(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.screen.update(table.cx, |screen, _| {
            screen.progress.best = [(50, 1_000_000), (100, 1)].into();
        });
        table.clock().hold_time();
        on_his_own(&mut table, Playing::Both);
        let transport = table.transport();
        assert_eq!(best_shown(&mut table), Some(play_view::Best::Of(1)));
        transport.update(table.cx, |t, cx| t.set_speed(50, cx));
        table.press("space");
        table.go_to(500.);
        table.strike(73);
        // Faster from there: the run is still one at half speed.
        transport.update(table.cx, |t, cx| t.set_speed(100, cx));
        let slow = play_view::Best::Of(1_000_000);
        assert_eq!(best_shown(&mut table), Some(slow));
        // And no candidate once the music waited for him.
        transport.update(table.cx, |t, cx| t.set_wait(true, cx));
        table.go_to(1_000.);
        table.strike(74);
        table.strike(50);
        assert_eq!(best_shown(&mut table), None);
    }

    #[gpui_kit::test]
    fn a_run_started_in_the_middle_of_the_piece_shows_no_best(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.screen.update(table.cx, |screen, _| {
            screen.progress.best = [(100, 1)].into();
        });
        table.clock().hold_time();
        on_his_own(&mut table, Playing::Both);
        let best = Some(play_view::Best::Of(1));
        assert_eq!(best_shown(&mut table), best);
        // Sent there and back before anything is played, the piece can still be played whole.
        table.clock().seek_ms(4. * MEASURE);
        table.tick();
        table.clock().seek_ms(0.);
        table.tick();
        assert_eq!(best_shown(&mut table), best);
        table.clock().seek_ms(4. * MEASURE);
        table.press("space");
        table.tick();
        assert_eq!(
            best_shown(&mut table),
            None,
            "it cannot be beaten from there"
        );
        table.go_to(4. * MEASURE + 500.);
        table.strike(73);
        assert_eq!(best_shown(&mut table), None);
    }

    #[gpui_kit::test]
    fn what_a_step_earned_stays_though_the_piano_is_unplugged(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.pass_the_step();
        assert!(table.has("play-passed"));
        let transport = table.transport();
        let earned = transport.read_with(table.cx, |t, _| t.step_points());
        assert!(earned > 0);
        table.plug(false);
        assert!(table.has("play-passed"));
        let still = transport.read_with(table.cx, |t, _| t.step_points());
        assert_eq!(still, earned);
    }

    #[gpui_kit::test]
    fn a_piece_of_one_hand_has_no_other_for_the_computer(cx: &mut TestAppContext) {
        let whole = piece(8);
        let right = whole.notes().iter().filter(|note| note.hand == Hand::Right);
        let starts = (0..8).map(|m| f64::from(m) * MEASURE).collect();
        let alone = Timeline::new(right.copied().collect(), starts, 8. * MEASURE);
        let mut table = Table::open_on(cx, &[], true, alone);
        on_his_own(&mut table, Playing::Right);
        table.press("space");
        table.tick();
        assert_eq!(
            table.label("play-line"),
            "The music keeps going, even if you miss a note."
        );
    }

    /// The bars missed of the run of [`at_an_end_with_hard_bars`]: the second, the fifth, the last.
    const HARD: [usize; 3] = [1, 4, 7];

    /// The notes of the bar `bar` of [`piece`], each as it comes, a wrong key first when `wrong`.
    fn play_a_bar(table: &mut Table<'_>, bar: usize, wrong: bool) {
        for beat in 1..4 {
            table.go_to((bar * 4 + beat) as f64 * 500.);
            if wrong && beat == 1 {
                table.strike(100);
            }
            for key in [72, 48] {
                table.strike(key + beat as u8);
            }
        }
    }

    /// The page of the end of a whole run, both hands, with a wrong key in each of [`HARD`]. The run was
    /// the one the guide ends on when `guided`, else his own choice.
    fn at_an_end_with_hard_bars(cx: &mut TestAppContext, guided: bool) -> Table<'_> {
        let learnt: &[(&str, u32)] = match guided {
            true => &[("1-4", 8), ("5-8", 8), ("1-8", 8)],
            false => &[],
        };
        let mut table = Table::open(cx, learnt, true);
        table.clock().hold_time();
        if !guided {
            on_his_own(&mut table, Playing::Both);
        }
        table.press("space");
        for bar in 0..8 {
            play_a_bar(&mut table, bar, HARD.contains(&bar));
        }
        table.go_to(8. * MEASURE + 1.);
        table.tick();
        assert!(table.has("play-end"));
        table
    }

    /// What the page of the end says of the run.
    fn end_figures(table: &mut Table<'_>) -> [String; 3] {
        ["end-title", "end-line", "end-hard-title"].map(|id| table.label(id))
    }

    /// What must be the same after an exercise: where the guide is, the hands, the wait and the speed he
    /// chose, and those kept with the piece.
    fn as_he_left_it(table: &mut Table<'_>) -> String {
        let rail = table.rail().unwrap();
        let guide = rail.read_with(table.cx, |rail, _| {
            let ladder = rail.coach().ladder();
            let at = (ladder.practised(), ladder.standing(), ladder.clean());
            (rail.coach().mode(), at)
        });
        let transport = table.transport();
        let chosen = transport.read_with(table.cx, |t, _| {
            let speed = t.player().clock.speed().percent();
            (t.practice().choice(), speed, t.practice().spans())
        });
        let library = Library::at(table.home.path().join("library"));
        let kept = library.list().remove(0).practice;
        format!("{:?}", (guide, chosen, kept))
    }

    /// Whether "Guide me" is the one lit at the top, by an exercise.
    fn exercising(table: &mut Table<'_>) -> bool {
        table
            .screen
            .read_with(table.cx, |screen, cx| screen.exercising(cx))
    }

    /// The three bars, once, a wrong key in the last of them when `wrong`; the judge says it over.
    fn round(table: &mut Table<'_>, wrong: bool) {
        for bar in HARD {
            play_a_bar(table, bar, wrong && bar == HARD[2]);
            table.tick();
            table.go_to((bar + 1) as f64 * MEASURE + 150.);
            table.tick();
        }
    }

    const NO_ROUND: &str = "These 3 bars, 3 times without a mistake";

    fn an_exercise_stopped_gives_everything_back(cx: &mut TestAppContext, guided: bool) {
        let mut table = at_an_end_with_hard_bars(cx, guided);
        let backs = backs(&mut table);
        let (figures, before) = (end_figures(&mut table), as_he_left_it(&mut table));
        assert_eq!(figures[2], "Bars 2, 5 and 8 were the hardest");
        for way_out in ["stop", "back", "escape"] {
            table.click("end-main");
            assert!(table.playing() && exercising(&mut table), "{way_out}");
            assert_eq!(
                table.label("play-sentence"),
                "Where you missed the most: bars 2, 5 and 8"
            );
            assert_eq!(table.label("play-tries"), NO_ROUND);
            assert!(!table.has("play-step"), "no step of the guide is played");
            round(&mut table, false);
            assert_eq!(table.label("play-tries"), "1 of 3 times without a mistake");
            // Other hands, another speed, the wait: the count starts again, and none of it is kept.
            let transport = table.transport();
            transport.update(table.cx, |t, cx| t.set_speed(75, cx));
            table.tick();
            assert_eq!(table.label("play-tries"), NO_ROUND);
            table.click("transport-hands-right");
            transport.update(table.cx, |t, cx| t.set_wait(true, cx));
            table.tick();
            assert_eq!(table.played().0, Playing::Right);
            assert!(exercising(&mut table), "it is still the exercise");
            match way_out {
                "stop" => table.click("play-stop-repeating"),
                "back" => table.click("play-back"),
                _ => table.press("escape"),
            }
            table.tick();
            assert!(table.has("play-end") && !table.playing(), "{way_out}");
            assert_eq!(end_figures(&mut table), figures, "{way_out}");
            assert_eq!(as_he_left_it(&mut table), before, "{way_out}");
        }
        assert_eq!((backs.get(), runs_kept(&table)), (0, 1));
        // The piece can be played again from there.
        table.click("end-second");
        table.tick();
        assert!(table.playing() && !table.has("play-end"));
    }

    #[gpui_kit::test]
    fn an_exercise_stopped_after_his_own_run_gives_everything_back(cx: &mut TestAppContext) {
        an_exercise_stopped_gives_everything_back(cx, false);
    }

    #[gpui_kit::test]
    fn an_exercise_stopped_after_the_guide_s_run_gives_everything_back(cx: &mut TestAppContext) {
        an_exercise_stopped_gives_everything_back(cx, true);
    }

    #[gpui_kit::test]
    fn three_rounds_without_a_mistake_end_the_exercise_and_offer_the_whole_piece(
        cx: &mut TestAppContext,
    ) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        let before = as_he_left_it(&mut table);
        table.press("space");
        round(&mut table, false);
        round(&mut table, false);
        assert_eq!(table.label("play-tries"), "2 of 3 times without a mistake");
        let points = table.points();
        round(&mut table, true);
        assert_eq!(table.label("play-tries"), NO_ROUND);
        assert!(table.points() > points, "the points stay");
        for left in [2, 1, 0] {
            assert!(table.playing(), "{left} left");
            round(&mut table, false);
        }
        assert!(table.has("play-passed") && !table.playing());
        assert_eq!(table.label("passed-title"), "Bars 2, 5 and 8 learned");
        assert_eq!(
            table.label("passed-line"),
            "Where you missed the most, at half speed."
        );
        for key in ["v", "right", "l", "w"] {
            table.press(key);
        }
        assert!(table.has("play-passed"), "the piece does not move under it");
        // The whole piece, as he had chosen it: a run of its own.
        table.press("space");
        table.tick();
        assert!(table.playing() && !table.has("play-passed") && !exercising(&mut table));
        assert_eq!(as_he_left_it(&mut table), before);
        table.play_on(|_| {});
        table.tick();
        let transport = table.transport();
        transport.read_with(table.cx, |t, _| {
            let (summary, shown) = t.end().expect("the run has its end");
            assert!(shown && summary.feat.whole && !summary.again);
            assert_eq!(summary.feat.speed, 100);
        });
        assert_eq!(runs_kept(&table), 2, "the exercise is no run");
    }

    #[gpui_kit::test]
    fn an_exercise_learned_is_played_once_more_or_leads_back_to_its_end(cx: &mut TestAppContext) {
        let mut table = at_an_end_with_hard_bars(cx, true);
        let backs = backs(&mut table);
        let (figures, before) = (end_figures(&mut table), as_he_left_it(&mut table));
        table.press("space");
        for _ in 0..3 {
            round(&mut table, false);
        }
        for (width, height) in SIZES {
            table.fit(width, height);
            for id in ["passed-title", "rail-go-on", "passed-again", "passed-stop"] {
                table.in_reach(id, Some("play-passed"));
            }
        }
        table.click("passed-again");
        assert!(table.playing() && exercising(&mut table));
        assert_eq!(table.label("play-tries"), NO_ROUND);
        assert_eq!(table.points(), 0);
        for _ in 0..3 {
            round(&mut table, false);
        }
        assert!(table.has("play-passed"));
        table.press("escape");
        assert!(table.has("play-end"));
        assert_eq!(end_figures(&mut table), figures);
        assert_eq!(as_he_left_it(&mut table), before);
        assert_eq!(backs.get(), 0);
        table.press("escape");
        assert_eq!((backs.get(), runs_kept(&table)), (1, 1));
    }

    /// [`piece`], opened for an exercise prepared on its bars 3 and 4: the right hand at half speed, the
    /// music not waiting. `change` has a word first.
    fn on_an_exercise<'a>(
        cx: &'a mut TestAppContext,
        change: impl FnOnce(&mut Given, &mut Piece),
    ) -> Table<'a> {
        on_an_exercise_of(cx, piece(8), change)
    }

    /// [`on_an_exercise`], of another piece.
    fn on_an_exercise_of<'a>(
        cx: &'a mut TestAppContext,
        timeline: Timeline,
        change: impl FnOnce(&mut Given, &mut Piece),
    ) -> Table<'a> {
        dressed(cx);
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("library"));
        let mut listing = library.import(&fixture("a-tune.mid")).unwrap();
        let prepared = Exercise {
            first_bar: "3".to_owned(),
            last_bar: "4".to_owned(),
            measures: (2, 3),
            wait: false,
            ..prepared_on(&listing, 1)
        };
        let mut given = Given {
            set: prepared.set(),
            exercise: prepared,
            is_on: true,
            others: Vec::new(),
            instead: None,
        };
        change(&mut given, &mut listing);
        let folder = home.path().join("exercises");
        let others = given.others.iter().map(|(exercise, _)| exercise);
        for one in std::iter::once(&given.exercise).chain(others) {
            exercises::add(&folder, one.clone()).unwrap();
        }
        let offers = cx.new(|cx| Offers::new(Some(folder), cx));
        cx.update(|cx| offers::share(offers, cx));
        let id = listing.id.clone();
        let opening = Opening {
            way: Some(Way::Exercise(given.set)),
            exercise: Some(Box::new(given)),
            ..Opening::piece(library, listing)
        };
        let loaded = Loaded {
            score: None,
            passages: Arc::new(passages::of_midi(&timeline)),
            timeline,
            unfit: false,
            file: String::new(),
            written: Vec::new(),
        };
        let mut table = Table::seat(cx, home, opening, id, loaded, Arc::new(Nothing));
        table.clock().hold_time();
        table.tick();
        table
    }

    /// The exercise as its file has it.
    fn exercise_kept(table: &Table<'_>) -> Exercise {
        let kept = exercises::read(&table.home.path().join("exercises")).unwrap();
        kept.find("1").expect("it is kept").clone()
    }

    /// Whether what is played is the exercise.
    fn in_the_exercise(table: &mut Table<'_>) -> bool {
        table
            .screen
            .read_with(table.cx, |screen, cx| screen.prepared(cx).is_some())
    }

    /// These bars once, side by side, by the hands whose first keys are given; a wrong key first when
    /// `wrong`.
    fn once_round(table: &mut Table<'_>, bars: &[usize], hands: &[u8], wrong: bool) {
        for &bar in bars {
            for beat in 1..4 {
                table.go_to((bar * 4 + beat) as f64 * 500.);
                if wrong && beat == 1 && bar == bars[0] {
                    table.strike(100);
                }
                for key in hands {
                    table.strike(key + beat as u8);
                }
            }
            table.tick();
        }
        table.go_to((bars[bars.len() - 1] + 1) as f64 * MEASURE + 150.);
        table.tick();
    }

    const NO_TIME: &str = "These 2 bars, 3 times without a mistake";

    /// The exercise as it was prepared, once.
    fn once(table: &mut Table<'_>, wrong: bool) {
        once_round(table, &[2, 3], &[72], wrong);
    }

    #[gpui_kit::test]
    fn an_exercise_prepared_has_its_own_tab_and_says_why(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        assert!(table.has("play-exercise") && in_the_exercise(&mut table));
        assert_eq!(table.label("play-sentence"), "Play along, right hand");
        assert_eq!(table.label("play-tries"), NO_TIME);
        // Nothing of the guide, nor of the bars he repeats by himself.
        for id in [
            "play-step",
            "play-stop-repeating",
            "repeat-rounds",
            "repeat-choose",
        ] {
            assert!(!table.has(id), "{id}");
        }
        table.click("exercise-why-this");
        assert_eq!(
            table.label("why-facts"),
            "Bars 3 and 4, right hand, half speed"
        );
        assert_eq!(table.label("why-reason"), "Why: These bars go by too fast.");
        assert_eq!(
            table.label("why-done"),
            "It is done when you play it 3 times in a row without a mistake."
        );
    }

    #[gpui_kit::test]
    fn a_piece_opened_without_an_exercise_has_no_tab_for_one(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        assert!(table.has("play-guide") && !table.has("play-exercise"));
    }

    #[gpui_kit::test]
    fn an_exercise_is_done_after_three_times_in_a_row_and_not_before(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        once(&mut table, false);
        once(&mut table, false);
        assert_eq!(table.label("play-tries"), "2 of 3 times without a mistake");
        once(&mut table, true);
        assert_eq!(table.label("play-tries"), NO_TIME);
        once(&mut table, false);
        once(&mut table, false);
        assert_eq!(
            exercise_kept(&table).finished,
            None,
            "four times, not in a row"
        );
        assert!(!table.has("play-passed"));
        once(&mut table, false);
        assert!(table.has("play-passed") && !table.playing());
        assert_eq!(table.label("passed-title"), "Exercise done");
        let line = table.label("passed-line");
        assert!(
            line.ends_with(": bars 3 and 4, right hand, half speed."),
            "{line}"
        );
        assert_eq!(exercise_kept(&table).state(), exercises::State::Finished);
    }

    /// `change` made after two times without a mistake, then `bars` played by `hands`: the exercise does not
    /// finish. Back in its tab, it does, from nothing.
    fn changed_it_is_not_the_exercise(
        cx: &mut TestAppContext,
        bars: &[usize],
        hands: &[u8],
        change: impl FnOnce(&mut Transport, &mut gpui_kit::Context<Transport>),
    ) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        once(&mut table, false);
        once(&mut table, false);
        let transport = table.transport();
        transport.update(table.cx, change);
        table.tick();
        for _ in 0..5 {
            if !table.has("play-passed") {
                once_round(&mut table, bars, hands, false);
            }
        }
        assert!(table.has("play-passed"), "these are over too");
        assert_eq!(
            exercise_kept(&table).finished,
            None,
            "it was not the exercise"
        );
        assert_eq!(table.label("passed-title"), "Learned");
        table.click("passed-stop");
        table.tick();
        table.click("play-exercise");
        table.tick();
        assert!(in_the_exercise(&mut table), "it is not back");
        assert_eq!(table.label("play-tries"), NO_TIME);
        assert_eq!(table.clock().position_ms(), 2. * MEASURE);
        table.press("space");
        once(&mut table, false);
        once(&mut table, false);
        assert_eq!(exercise_kept(&table).finished, None);
        once(&mut table, false);
        assert_eq!(exercise_kept(&table).state(), exercises::State::Finished);
    }

    #[gpui_kit::test]
    fn with_another_hand_the_exercise_does_not_finish(cx: &mut TestAppContext) {
        changed_it_is_not_the_exercise(cx, &[2, 3], &[72, 48], |transport, cx| {
            transport.set_playing(Playing::Both, cx);
        });
    }

    #[gpui_kit::test]
    fn at_another_speed_the_exercise_does_not_finish(cx: &mut TestAppContext) {
        changed_it_is_not_the_exercise(cx, &[2, 3], &[72], |transport, cx| {
            transport.set_speed(25, cx);
        });
    }

    #[gpui_kit::test]
    fn with_the_music_waiting_the_exercise_does_not_finish(cx: &mut TestAppContext) {
        changed_it_is_not_the_exercise(cx, &[2, 3], &[72], |transport, cx| {
            transport.set_wait(true, cx);
        });
    }

    #[gpui_kit::test]
    fn on_other_bars_the_exercise_does_not_finish(cx: &mut TestAppContext) {
        changed_it_is_not_the_exercise(cx, &[2], &[72], |transport, cx| {
            let repeat = Repeat {
                passages: Passages::of([(2, 2)]),
                goal: Goal::Clean,
            };
            transport.edit(Some(repeat), None, cx);
        });
    }

    #[gpui_kit::test]
    fn an_exercise_done_and_played_again_stays_done(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        for _ in 0..3 {
            once(&mut table, false);
        }
        let done = exercise_kept(&table).finished;
        assert!(done.is_some());
        std::thread::sleep(Duration::from_millis(5));
        table.click("passed-again");
        table.tick();
        assert!(table.playing() && in_the_exercise(&mut table));
        assert_eq!(table.label("play-tries"), NO_TIME);
        once(&mut table, true);
        assert_eq!(exercise_kept(&table).finished, done, "a mistake changed it");
        for _ in 0..3 {
            once(&mut table, false);
        }
        assert!(table.has("play-passed"));
        assert_eq!(exercise_kept(&table).finished, done);
    }

    #[gpui_kit::test]
    fn the_bars_he_takes_for_his_own_are_no_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        table.click("rail-leave");
        assert!(!in_the_exercise(&mut table));
        assert_eq!(table.label("play-sentence"), "Repeating bars 3 and 4");
        assert!(!table.has("exercise-why-this"));
        for _ in 0..4 {
            once(&mut table, false);
        }
        assert!(table.playing() && !table.has("play-passed"));
        assert_eq!(exercise_kept(&table).finished, None);
    }

    #[gpui_kit::test]
    fn the_guide_and_the_piece_keep_what_they_had_through_an_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        once(&mut table, false);
        table.click("play-guide");
        table.tick();
        assert!(!in_the_exercise(&mut table));
        table.stands_at("1-4", 1, "Right hand", "Half speed");
        table.click("play-exercise");
        table.tick();
        assert!(in_the_exercise(&mut table));
        assert_eq!(table.clock().position_ms(), 2. * MEASURE);
        assert!(table.store.load(&table.id).ladder.is_empty());
        let library = Library::at(table.home.path().join("library"));
        let kept = library.list().remove(0).practice;
        assert_eq!(kept, None, "the hand of the exercise is kept as his choice");
    }

    #[gpui_kit::test]
    fn without_a_piano_there_is_no_tab_for_the_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.plug(false);
        assert!(table.has("rail-leave") && !table.has("play-exercise"));
        table.plug(true);
        assert!(table.has("play-exercise"));
    }

    /// Three times without a mistake, on the settings of the exercise but out of it.
    fn not_done_by(table: &mut Table<'_>) {
        assert!(!in_the_exercise(table), "he did not press its tab");
        for _ in 0..4 {
            if !table.has("play-passed") {
                once(table, false);
            }
        }
        assert_eq!(exercise_kept(table).finished, None);
    }

    #[gpui_kit::test]
    fn the_same_settings_put_back_by_hand_are_not_the_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        let transport = table.transport();
        for speed in [75, 50] {
            transport.update(table.cx, |transport, cx| transport.set_speed(speed, cx));
            table.tick();
        }
        not_done_by(&mut table);
    }

    #[gpui_kit::test]
    fn three_times_he_asked_for_himself_are_not_the_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        table.click("rail-leave");
        let transport = table.transport();
        transport.update(table.cx, |transport, cx| {
            transport.set_goal(Goal::Clean, cx);
        });
        table.tick();
        not_done_by(&mut table);
    }

    #[gpui_kit::test]
    fn out_of_the_guide_he_chooses_and_is_not_in_the_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.click("play-guide");
        table.tick();
        table.click("rail-leave");
        table.tick();
        assert!(!in_the_exercise(&mut table));
    }

    #[gpui_kit::test]
    fn a_wait_changed_on_the_bars_of_an_exercise_is_not_kept_with_the_piece(
        cx: &mut TestAppContext,
    ) {
        let mut table = on_an_exercise(cx, |_, _| {});
        let transport = table.transport();
        transport.update(table.cx, |transport, cx| transport.set_wait(true, cx));
        table.settle();
        let library = Library::at(table.home.path().join("library"));
        assert_eq!(library.list().remove(0).practice, None);
        // On the whole piece, it is his choice.
        transport.update(table.cx, |transport, cx| {
            transport.edit(None, None, cx);
            transport.set_playing(Playing::Both, cx);
        });
        table.settle();
        assert!(library.list().remove(0).practice.is_some());
    }

    #[gpui_kit::test]
    fn the_hands_he_had_chosen_are_back_once_the_exercise_is_given_up(cx: &mut TestAppContext) {
        let his = Choice {
            playing: Playing::Both,
            wait: false,
            speed: 75,
        };
        let mut table = on_an_exercise(cx, |_, piece| piece.practice = Some(his));
        table.press("l");
        table.settle();
        let transport = table.transport();
        transport.update(table.cx, |transport, cx| transport.set_wait(true, cx));
        table.settle();
        let library = Library::at(table.home.path().join("library"));
        let kept = library.list().remove(0).practice;
        assert_eq!(kept, Some(Choice { wait: true, ..his }));
    }

    #[gpui_kit::test]
    fn the_page_of_an_exercise_done_stays_when_the_piano_goes(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        for _ in 0..3 {
            once(&mut table, false);
        }
        table.plug(false);
        assert_eq!(table.label("passed-title"), "Exercise done");
        let asked = asked_then(&mut table);
        table.click("rail-go-on");
        table.tick();
        assert_eq!(*asked.borrow(), ["choose"]);
    }

    #[gpui_kit::test]
    fn the_arrows_stay_in_the_bars_of_a_prepared_exercise(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        for (key, bar) in [("right", 3.), ("right", 3.), ("left", 2.), ("left", 2.)] {
            table.press(key);
            assert_eq!(table.clock().position_ms(), bar * MEASURE, "{key}");
        }
        assert!(in_the_exercise(&mut table));
    }

    #[gpui_kit::test]
    fn times_before_the_piano_was_unplugged_do_not_count(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        table.press("space");
        once(&mut table, false);
        once(&mut table, false);
        table.plug(false);
        table.plug(true);
        // The new judge's count is shown from its first look.
        table.tick();
        assert!(in_the_exercise(&mut table));
        assert_eq!(table.label("play-tries"), NO_TIME);
    }

    #[gpui_kit::test]
    fn one_listened_to_starts_by_its_tab(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |given, _| given.is_on = false);
        assert!(!in_the_exercise(&mut table));
        assert_eq!(exercise_kept(&table).started, None);
        table.click("play-exercise");
        table.tick();
        assert!(in_the_exercise(&mut table));
        assert_eq!(exercise_kept(&table).state(), exercises::State::Started);
    }

    #[gpui_kit::test]
    fn parts_given_to_other_hands_leave_the_exercise_until_its_tab(cx: &mut TestAppContext) {
        let mut table = on_an_exercise_of(cx, piece_in_parts(8), |_, _| {});
        assert!(in_the_exercise(&mut table));
        table.screen.update(table.cx, |screen, cx| {
            screen.give_hand(0, PartHand::Left, cx);
        });
        table.tick();
        assert!(!in_the_exercise(&mut table), "other notes are his");
        // Nothing is left to the right hand.
        table.click("play-exercise");
        assert!(!in_the_exercise(&mut table));
        assert_eq!(
            table.label("play-message"),
            "Right hand: nothing to play in the bars of the exercise any more."
        );
    }

    /// What the end of an exercise asked for.
    fn asked_then(table: &mut Table<'_>) -> Rc<RefCell<Vec<String>>> {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (to, screen) = (asked.clone(), table.screen.clone());
        table.cx.update(|_, cx| {
            cx.subscribe(&screen, move |_, then: &Then, _| {
                to.borrow_mut().push(match then {
                    Then::Exercise(next) => format!("exercise {}", next.0.id),
                    Then::CarryOn(piece) => format!("carry on with {}", piece.title),
                    Then::Choose => "choose".to_owned(),
                });
            })
            .detach();
        });
        asked
    }

    #[gpui_kit::test]
    fn an_exercise_done_leads_to_the_next_that_still_waits(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |given, _| {
            let other = listed_piece();
            let one = |at| (prepared_on(&other, at), other.clone());
            given.others = vec![one(2), one(3)];
        });
        let asked = asked_then(&mut table);
        table.press("space");
        once(&mut table, false);
        // One was put aside since the piece was opened.
        table.cx.update(|_, cx| {
            let offers = offers::current(cx).unwrap();
            let aside = exercises::Change::PutAside(5);
            offers.update(cx, |offers, cx| offers.mark("2", aside, cx));
        });
        once(&mut table, false);
        once(&mut table, false);
        assert_eq!(table.label("passed-next"), "Next exercise: Little Song");
        table.press("space");
        assert_eq!(asked.take(), ["exercise 3"]);
    }

    #[gpui_kit::test]
    fn the_last_exercise_done_leads_back_to_the_piece_he_had_stopped_in(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |given, _| {
            given.instead = Some(Instead {
                piece: listed_piece(),
                next: None,
                learnt: false,
            });
        });
        let (asked, backs) = (asked_then(&mut table), backs(&mut table));
        table.press("space");
        for _ in 0..3 {
            once(&mut table, false);
        }
        assert_eq!(table.label("passed-next"), "Next: back to Little Song");
        table.click("rail-go-on");
        assert_eq!(asked.take(), ["carry on with Little Song"]);
        assert_eq!(backs.get(), 0);
        table.click("passed-stop");
        assert_eq!((asked.take().len(), backs.get()), (0, 1));
    }

    #[gpui_kit::test]
    fn who_never_played_is_led_from_the_exercise_to_a_first_piece(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {});
        let asked = asked_then(&mut table);
        table.press("space");
        for _ in 0..3 {
            once(&mut table, false);
        }
        assert!(!table.has("passed-next"));
        table.click("rail-go-on");
        assert_eq!(asked.take(), ["choose"]);
    }

    #[gpui_kit::test]
    fn the_longest_exercise_is_whole_and_its_last_control_in_reach(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |given, piece| {
            let long = "Twelve Small Studies for the Evening, Op. 214 No. 7: The Stream under the \
                        Old Bridge, for two hands";
            piece.title = long.to_owned();
            given.exercise.why = "slowly ".repeat(29)[..exercises::MOST_WHY].to_owned();
            let mut other = listed_piece();
            other.title = long.to_owned();
            given.others = vec![(prepared_on(&other, 2), other)];
        });
        for (width, height) in SIZES {
            table.resize(width, height);
            table.settle();
            let (pill, notes) = (
                table.bounds("exercise-why-this"),
                table.bounds("play-notes"),
            );
            assert!(pill.right() <= px(width) && pill.bottom() <= notes.top());
            table.click("exercise-why-this");
            table.settle();
            table.in_reach("why-done", Some("play-why"));
            table.shut();
            assert!(!table.has("play-why"), "it does not close");
        }
        table.press("space");
        for _ in 0..3 {
            once(&mut table, false);
        }
        let backs = backs(&mut table);
        for (at, (width, height)) in SIZES.into_iter().enumerate() {
            table.resize(width, height);
            table.settle();
            for id in ["passed-title", "passed-next", "rail-go-on", "passed-stop"] {
                table.in_reach(id, Some("play-passed"));
            }
            table.click("passed-stop");
            assert_eq!(backs.get() as usize, at + 1, "{width}x{height}");
        }
    }

    #[gpui_kit::test]
    fn the_session_an_exercise_is_played_in_is_kept_with_it(cx: &mut TestAppContext) {
        let mut table = on_an_exercise(cx, |_, _| {}).recorded();
        assert!(exercise_kept(&table).sessions.is_empty());
        table.press("space");
        once(&mut table, false);
        let since = Instant::now();
        while exercise_kept(&table).sessions.is_empty() {
            assert!(since.elapsed() < Duration::from_secs(60), "it is not named");
            std::thread::sleep(Duration::from_millis(20));
        }
        let named = exercise_kept(&table).sessions;
        let past = table.sessions().past(&table.id, None, |ms| ms).unwrap();
        let file = past.sessions[0].name.trim_end_matches(".jsonl");
        assert_eq!(named, [format!("{}/{file}", table.id)]);
    }

    /// A melody around G4 to D5 with one D4 beside the chord of the other hand, which lasts each of its
    /// four bars; the D4 is struck at 3.5 s.
    fn a_melody_with_a_low_note() -> Timeline {
        let melody = [[67, 71, 74], [72, 69, 62], [67, 71, 72], [74, 71, 67]];
        let mut notes = Vec::new();
        for (bar, keys) in melody.into_iter().enumerate() {
            let start = bar as f64 * MEASURE;
            let struck = keys.into_iter().zip(1_u8..);
            let struck = struck.map(|(key, beat)| (key, Hand::Right, f64::from(beat) * 500., 400.));
            let chord = [55, 59, 60].map(|key| (key, Hand::Left, 0., 1_900.));
            let bar = chord.into_iter().chain(struck);
            notes.extend(bar.map(|(key, hand, on, lasts)| Note {
                key,
                velocity: 90,
                on_ms: start + on,
                off_ms: start + on + lasts,
                hand,
                part: 0,
                measure: 0,
                element: None,
            }));
        }
        let starts = (0..4).map(|bar| f64::from(bar) * MEASURE).collect();
        Timeline::new(notes, starts, 4. * MEASURE)
    }

    /// What the bubbles say, and beside which key.
    fn bubbles_of(table: &mut Table<'_>) -> Vec<(u8, String, Option<String>)> {
        let screen = table.screen.clone();
        let guide = table.cx.update(|window, cx| {
            let screen = screen.read(cx);
            let State::Ready(ready) = &screen.state else {
                panic!("the piece is there");
            };
            let (now, wrong) = screen.now(ready, window, cx);
            screen.guide_on_the_notes(ready, &now, wrong, cx)
        });
        let said = guide.bubbles.iter();
        said.map(|it| {
            let line = it.line.as_ref().map(ToString::to_string);
            (it.key, it.title.to_string(), line)
        })
        .collect()
    }

    /// Right hand alone, the music waiting: he strikes each note until `key`, which is asked.
    fn played_until(table: &mut Table<'_>, key: u8) {
        table.press("space");
        let transport = table.transport();
        let timeline = transport.read_with(table.cx, |t, _| t.player().timeline.clone());
        let mut melody = timeline.notes().iter().filter(|n| n.hand == Hand::Right);
        loop {
            let note = melody.next().expect("the note is in the piece");
            table.go_to(note.on_ms);
            table.tick();
            if note.key == key {
                return;
            }
            let said = bubbles_of(table);
            assert!(said.is_empty(), "{} is under the hand: {said:?}", note.key);
            table.strike(note.key);
        }
    }

    #[gpui_kit::test]
    fn a_note_beside_the_other_hand_s_chord_names_its_hand_and_the_way(cx: &mut TestAppContext) {
        let mut table = Table::open_on(cx, &[], true, a_melody_with_a_low_note());
        played_until(&mut table, 62);
        let lower = "Right hand, lower".to_owned();
        assert_eq!(bubbles_of(&mut table), [(62, lower.clone(), None)]);
        table.strike(64);
        table.cx.run_until_parked();
        let (asked, struck) = (named(&mut table, 62), named(&mut table, 64));
        assert_eq!(
            bubbles_of(&mut table),
            [
                (62, format!("{asked} is here"), Some(lower)),
                (64, format!("You pressed {struck}"), None),
            ]
        );
    }

    /// Whether each hand strays for `keys`, after `right` and `left` one by one.
    fn strays(right: &[u8], left: &[u8], keys: &[(u8, Hand)]) -> Vec<Strayed> {
        let hands = [(right, Hand::Right), (left, Hand::Left)];
        let struck = hands.into_iter().flat_map(|(keys, hand)| {
            // The last of each hand together, half a second before `keys`.
            let from = 10 - keys.len();
            let keys = keys.iter().zip(from..);
            keys.map(move |(&key, beat)| (key, hand, beat as f64 * 500.))
        });
        let notes = struck.map(|(key, hand, on_ms)| Note {
            key,
            velocity: 90,
            on_ms,
            off_ms: on_ms + 500.,
            hand,
            part: 0,
            measure: 0,
            element: None,
        });
        let timeline = Timeline::new(notes.collect(), vec![0.], 9_000.);
        let keys = keys.iter().map(|&(key, hand)| Press {
            name: String::new(),
            key,
            hand,
            finger: None,
        });
        let keys: Vec<Press> = keys.collect();
        [Hand::Right, Hand::Left]
            .into_iter()
            .filter_map(|hand| super::strayed(&timeline, &keys, hand, (0., 5_000.)))
            .collect()
    }

    #[test]
    fn a_note_far_from_the_hand_s_last_ones_is_said_with_its_way() {
        use Hand::{Left, Right};
        let far = |key, hand, higher| vec![Strayed { key, hand, higher }];
        // More than a third under its keys, and more than a fifth under the highest.
        assert_eq!(
            strays(&[67, 72], &[], &[(62, Right)]),
            far(62, Right, false)
        );
        assert_eq!(strays(&[60, 64], &[], &[(69, Right)]), far(69, Right, true));
        assert_eq!(strays(&[], &[52, 48], &[(40, Left)]), far(40, Left, false));
        // The nearest key of a chord.
        let chord = [(76, Right), (79, Right), (84, Right)];
        assert_eq!(strays(&[60], &[], &chord), far(76, Right, true));
        // Each hand for itself.
        let both = [(36, Left), (84, Right)];
        assert_eq!(
            strays(&[67, 72], &[52, 48], &both),
            [far(84, Right, true), far(36, Left, false)].concat()
        );
    }

    #[test]
    fn a_note_among_the_other_hand_s_keys_is_said_from_less_far() {
        use Hand::{Left, Right};
        let lower = vec![Strayed {
            key: 62,
            hand: Right,
            higher: false,
        }];
        assert_eq!(strays(&[67, 65], &[55, 59, 60], &[(62, Right)]), lower);
        assert!(strays(&[67, 65], &[48, 52], &[(62, Right)]).is_empty());
        let higher = vec![Strayed {
            key: 60,
            hand: Left,
            higher: true,
        }];
        assert_eq!(strays(&[60, 64], &[57, 55], &[(60, Left)]), higher);
    }

    #[test]
    fn a_note_under_the_hand_is_not_said() {
        use Hand::Right;
        let none = |what: &str, right: &[u8], left: &[u8], keys: &[(u8, Hand)]| {
            assert_eq!(strays(right, left, keys), Vec::new(), "{what}");
        };
        none("a fifth, five fingers", &[60, 60], &[], &[(67, Right)]);
        none("a tone, by the other", &[67, 65, 64], &[60], &[(62, Right)]);
        none("a third", &[60, 64, 67, 72], &[], &[(76, Right)]);
        none("around", &[64], &[], &[(55, Right), (72, Right)]);
        none("the first", &[], &[60], &[(62, Right)]);
        // What was struck five notes ago says nothing of where the hand is.
        let moved = [84, 60, 62, 60, 62];
        assert_eq!(strays(&moved, &[], &[(76, Right)]).len(), 1);
    }

    #[gpui_kit::test]
    fn the_name_of_a_passage_is_in_the_room_the_bubbles_leave_it(cx: &mut TestAppContext) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.press("space");
        play_a_bar(&mut table, 1, false);
        table.tick();
        table.go_to(2. * MEASURE + 20.);
        table.tick();
        assert!(passage_named(&mut table).is_some());
        let name = table.bounds("play-passage");
        let screen = table.screen.clone();
        let passage = table.cx.update(|window, cx| {
            let screen = screen.read(cx);
            let State::Ready(ready) = &screen.state else {
                panic!("the piece is there");
            };
            let (now, wrong) = screen.now(ready, window, cx);
            screen.guide_on_the_notes(ready, &now, wrong, cx).passage
        });
        assert!(passage, "the bubbles know of it");
        let (wide, tall) = PASSAGE_ROOM;
        assert!(name.size.width <= px(wide) && name.size.height + space::SM <= px(tall));
    }

    /// The name of the passage that came, while it is shown.
    fn passage_named(table: &mut Table<'_>) -> Option<String> {
        table
            .has("play-passage")
            .then(|| table.label("play-passage"))
    }

    /// A round of the hard bars, a wrong key struck as each passage changes into the next.
    fn a_key_struck_as_the_passage_changes(cx: &mut TestAppContext, wait: bool) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.press("space");
        let transport = table.transport();
        transport.update(table.cx, |t, cx| t.set_wait(wait, cx));
        table.tick();
        assert_eq!(passage_named(&mut table), None, "what comes first");
        for (bar, next, named) in [(1, 4, "Bar 5"), (4, 7, "Bar 8"), (7, 1, "Again from bar 2")] {
            play_a_bar(&mut table, bar, false);
            table.tick();
            table.go_to((bar + 1) as f64 * MEASURE + 20.);
            // No time is added: the piece goes on from there as anywhere, by one tick at half speed.
            assert_eq!(table.clock().position_ms(), next as f64 * MEASURE + 20.);
            table.tick();
            let gone = table.clock().position_ms() - next as f64 * MEASURE;
            assert!((36. ..=37.).contains(&gone), "{gone}");
            assert_eq!(passage_named(&mut table).as_deref(), Some(named));
            let row = table.counted().unwrap().row;
            table.strike(100);
            assert_eq!(table.counted().unwrap().row, row, "{named}");
            table.go_to(next as f64 * MEASURE + 150.);
            table.tick();
        }
        assert_eq!(table.label("play-tries"), "1 of 3 times without a mistake");
        assert_eq!(table.counted().unwrap().row, 18, "none missed");
        // The notes are in place, 600 ms after at half speed: it is a mistake again.
        table.go_to(MEASURE + 300.);
        table.strike(100);
        assert_eq!(table.counted().unwrap().row, 0);
        table.tick();
        assert_eq!(table.label("play-tries"), NO_ROUND);
    }

    #[gpui_kit::test]
    fn each_change_of_passage_is_named_and_a_key_struck_in_it_is_no_mistake(
        cx: &mut TestAppContext,
    ) {
        a_key_struck_as_the_passage_changes(cx, false);
    }

    #[gpui_kit::test]
    fn with_the_wait_too_a_key_struck_as_the_passage_changes_is_no_mistake(
        cx: &mut TestAppContext,
    ) {
        a_key_struck_as_the_passage_changes(cx, true);
    }

    #[gpui_kit::test]
    fn with_reduced_motion_the_passage_is_named_and_its_notes_do_not_move(cx: &mut TestAppContext) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.press("space");
        play_a_bar(&mut table, 1, false);
        table.tick();
        table.go_to(2. * MEASURE + 20.);
        table.tick();
        assert!(passage_named(&mut table).is_some());
        assert_eq!(
            table.notes_painted(),
            0,
            "they are still to take their place"
        );
        table.cx.update(|_, cx| cx.set_reduce_motion(true));
        table.tick();
        assert_eq!(passage_named(&mut table).as_deref(), Some("Bar 5"));
        assert!(table.notes_painted() > 0, "there at once");
    }

    #[gpui_kit::test]
    fn the_guide_that_goes_on_to_another_step_names_its_part_and_forgives_a_key(
        cx: &mut TestAppContext,
    ) {
        let mut table = Table::open(cx, &[], true);
        table.clock().hold_time();
        table.pass_the_step();
        assert!(table.has("play-passed"));
        table.press("space");
        table.tick();
        assert!(table.playing());
        assert_eq!(passage_named(&mut table).as_deref(), Some("Bars 1 to 4"));
        table.strike(100);
        let transport = table.transport();
        let judged = transport.read_with(table.cx, |t, _| t.judged().unwrap().1.len());
        assert_eq!(judged, 0);
    }

    /// Bars he had repeated before the run ended, 2 and 3.
    fn an_exercise_after_a_repeat(cx: &mut TestAppContext) -> Table<'_> {
        let mut table = at_an_end_with_hard_bars(cx, false);
        let transport = table.transport();
        transport.update(table.cx, |t, cx| {
            t.repeat((1, 2), cx);
            t.rework(cx);
        });
        table.tick();
        assert!(table.playing() && exercising(&mut table));
        assert_eq!(
            table.clock().looped().as_slice(),
            HARD.map(|bar| (bar, bar))
        );
        table
    }

    #[gpui_kit::test]
    fn the_whole_piece_after_an_exercise_goes_round_no_bars_he_had_repeated(
        cx: &mut TestAppContext,
    ) {
        let mut table = an_exercise_after_a_repeat(cx);
        for _ in 0..3 {
            round(&mut table, false);
        }
        assert!(table.has("play-passed"));
        table.press("space");
        table.tick();
        assert!(table.playing() && !exercising(&mut table));
        assert!(table.clock().looped().is_empty());
    }

    #[gpui_kit::test]
    fn the_bars_he_had_repeated_are_back_after_an_exercise_stopped_or_the_settings(
        cx: &mut TestAppContext,
    ) {
        let mut table = an_exercise_after_a_repeat(cx);
        let settings = late(&mut table);
        table
            .screen
            .update(table.cx, |screen, cx| screen.take_settings(settings, cx));
        let again = table.screen.read_with(table.cx, |s, _| s.opening().again);
        assert_eq!(again.and_then(|free| free.looped), Some((1, 2)));
        table.click("play-stop-repeating");
        assert_eq!(heard(&mut table).1, Some((1, 2)));
    }

    #[gpui_kit::test]
    fn choosing_for_himself_during_an_exercise_keeps_its_bars_and_its_three_rounds(
        cx: &mut TestAppContext,
    ) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.click("end-main");
        round(&mut table, false);
        // It is lit already: nothing changes.
        table.click("play-guide");
        assert!(table.playing() && exercising(&mut table));
        table.click("repeat-change");
        assert!(table.playing() && !exercising(&mut table));
        assert_eq!(table.label("play-sentence"), "Repeating bars 2, 5 and 8");
        let looped = table.clock().looped();
        assert_eq!(looped.as_slice(), HARD.map(|bar| (bar, bar)));
        assert_eq!(table.label("repeat-rounds"), "1 of 3 without a mistake");
        for _ in 0..2 {
            assert!(table.playing());
            round(&mut table, false);
        }
        assert!(!table.playing() && table.has("play-passed"));
        assert_eq!(table.label("passed-title"), "Learned");
        // Back to the title, to change them.
        table.click("passed-stop");
        assert_eq!(table.label("play-sentence"), "Repeating bars 2, 5 and 8");
        table.click("play-stop-repeating");
        assert!(table.clock().looped().is_empty());
        assert!(!table.has("play-end") && !table.has("play-tries"));
    }

    #[gpui_kit::test]
    fn without_a_piano_an_exercise_counts_nothing_and_still_leads_back(cx: &mut TestAppContext) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        let figures = end_figures(&mut table);
        table.click("end-main");
        table.plug(false);
        assert!(!table.playing() && exercising(&mut table));
        assert!(!table.has("play-tries") && !table.has("play-points"));
        table.click("play-stop-repeating");
        assert_eq!(end_figures(&mut table), figures);
    }

    #[gpui_kit::test]
    fn the_arrows_stay_in_the_bars_of_an_exercise(cx: &mut TestAppContext) {
        let mut table = at_an_end_with_hard_bars(cx, false);
        table.click("end-main");
        let bar = |table: &mut Table<'_>| (table.clock().position_ms() / MEASURE) as usize;
        for (key, at) in [
            ("right", 4),
            ("right", 7),
            ("right", 7),
            ("left", 4),
            ("left", 1),
            ("left", 1),
        ] {
            table.press(key);
            assert_eq!(bar(&mut table), at, "{key}");
        }
    }

    #[gpui_kit::test]
    fn bars_half_chosen_are_given_up_with_a_click(cx: &mut TestAppContext) {
        let mut table = Table::open(cx, &[], true);
        table.click("rail-leave");
        table.press("a");
        let transport = table.transport();
        let half =
            |table: &mut Table<'_>| transport.read_with(table.cx, |t, _| t.practice().half_loop());
        assert_eq!(half(&mut table), Some(0));
        assert!(table.has("play-stop-repeating"));
        table.click("play-stop-repeating");
        assert_eq!(half(&mut table), None);
    }

    #[test]
    fn the_score_knows_the_measures_the_clock_goes_round() {
        let clock = Clock::new(1_000.);
        clock.set_loop(Some((0, 0)));
        assert_eq!(ClockHead(clock).looped().as_slice(), [(0, 0)]);
    }

    #[test]
    fn the_views_come_round_in_order() {
        assert_eq!(View::Both.next(), View::Falling);
        assert_eq!(View::Falling.next(), View::Score);
        assert_eq!(View::Score.next(), View::Both);
        assert_eq!(View::parse("score"), Some(View::Score));
    }

    #[test]
    fn only_the_latest_practice_chosen_is_written() {
        let kept = Kept::default();
        let choice = |playing| Choice {
            playing,
            ..Choice::default()
        };
        // Three choices before the first write runs: one write, of the last.
        kept.wants(choice(Playing::Right));
        kept.wants(choice(Playing::Left));
        kept.wants(choice(Playing::Both));
        let mut written = Vec::new();
        for _ in 0..3 {
            kept.write(|choice| written.push(choice.playing));
        }
        assert_eq!(written, [Playing::Both]);
        kept.wants(choice(Playing::Listen));
        kept.write(|choice| written.push(choice.playing));
        assert_eq!(written, [Playing::Both, Playing::Listen]);
    }
}
