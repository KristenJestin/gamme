//! Where the player stands in the pieces a page shows, without opening them: how many of their parts
//! are learnt, what comes next, and the few bars it is on (`excerpt.rs`). The home screen says it; the
//! play screen's own ladder (`rail.rs`) stands at the same place, as both read the same progress.
//!
//! A piece is read as the play screen reads it: engraved in a process of its own, its passages, then
//! its ladder. That is slow, and done off the main thread, one piece at a time, the first asked first.
//! What the file gives is kept while the window is open; the progress is read again each time.
//!
//! Its words are those of the redesign (design §2): a bar, a part.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;

use crate::excerpt::Excerpt;
use crate::ladder::{Climb, Ladder, STEPS};
use crate::library::{self, Piece};
use crate::passages::{self, Passage};
use crate::piece_file::{self, Kind};
use crate::progress::Store;
use crate::run_end::measure_name;
use crate::score::Score;
use crate::score_process::Left;
use crate::timeline::{Hand, PartHand, Timeline};

/// The file of the piece a new player starts with, Gamme's own first one: its bars are drawn before it
/// is downloaded. It is the one the list of `pieces/` names, held to its sum.
const FIRST: &[u8] = include_bytes!("../pieces/scores/czerny-recreation-1.mxl");

/// The id it is known by here, which is no piece's of the library.
pub const FIRST_ID: &str = "first";

/// Whether the file of this sum is [`FIRST`].
pub fn is_first(sha256: &str) -> bool {
    library::sum(FIRST) == sha256
}

/// What comes next in a piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    /// "the left hand", "both hands".
    pub hands: &'static str,
    /// "bars 9 to 12", "bar 9", "the whole piece". Where bars are drawn beside it, those and no other,
    /// though what is played may go on past them.
    pub bars: String,
    /// "bar 9": where it starts.
    pub from: String,
    /// "slowly", "at 75 % speed".
    pub how: String,
    /// Whether the music waits for the player.
    pub waits: bool,
    /// When it starts, in ms.
    pub at: f64,
}

/// Where the player stands in a piece.
#[derive(Clone)]
pub struct Standing {
    /// How many of its parts are learnt, of how many: those of the first cut, joined ones left out.
    pub learnt: usize,
    pub parts: usize,
    /// How many bars it has, those a repeat plays again counted once.
    pub count: usize,
    /// Whether the right hand has notes, then the left.
    pub hands: [bool; 2],
    /// None once the whole piece is learnt.
    pub next: Option<Next>,
    /// The bars of what comes next, when the piece has a score and its bars were asked for.
    pub bars: Option<Arc<Excerpt>>,
}

/// What a file gives, whatever was played of it.
struct Read {
    timeline: Timeline,
    passages: Vec<Vec<Passage>>,
    /// The bars as the score prints them, in the order of play.
    names: Vec<String>,
    /// Kept only for the piece whose bars are shown: it may be large.
    score: Option<Score>,
}

/// Where a piece's file is.
#[derive(Clone)]
enum File {
    At(PathBuf),
    First,
}

/// A piece to be read.
#[derive(Clone)]
pub struct Wanted {
    id: String,
    file: File,
    hands: Option<Vec<PartHand>>,
    /// Whether its bars are shown.
    bars: bool,
}

impl Wanted {
    pub fn piece(library: &library::Library, piece: &Piece, bars: bool) -> Self {
        Self {
            id: piece.id.clone(),
            file: File::At(library.file(piece)),
            hands: piece.hands.clone(),
            bars,
        }
    }

    pub fn first() -> Self {
        Self {
            id: FIRST_ID.to_owned(),
            file: File::First,
            hands: None,
            bars: true,
        }
    }

    /// Whether what was read for `kept` does for this one.
    fn is_met_by(&self, kept: &Wanted) -> bool {
        self.hands == kept.hands && (kept.bars || !self.bars)
    }
}

struct Known {
    wanted: Wanted,
    /// None when the file could not be read: it is not tried again.
    read: Option<Arc<Read>>,
    standing: Option<Standing>,
}

#[derive(Default)]
pub struct Learning {
    known: HashMap<String, Known>,
    queue: VecDeque<Wanted>,
    store: Option<Store>,
    /// The number of the reading under way, and the way to give it up.
    reading: Option<(u64, Left)>,
    readings: u64,
}

/// The window's engraver.
#[cfg(not(test))]
fn engraver() -> &'static crate::engraver::Engraver {
    crate::engraver::shared()
}

/// The tests' own, whose resources are in a temporary folder.
#[cfg(test)]
fn engraver() -> &'static crate::engraver::Engraver {
    use std::sync::OnceLock;

    use crate::engraver::Engraver;

    static APART: OnceLock<(tempfile::TempDir, Engraver)> = OnceLock::new();
    let (_, engraver) = APART.get_or_init(|| {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        (cache, engraver)
    });
    engraver
}

impl Read {
    /// Blocking. The error is not shown: the page says less.
    fn of(wanted: &Wanted, left: &Left) -> Result<Self, String> {
        let (kind, score) = match &wanted.file {
            File::At(file) => library::open_score(file).map_err(|error| error.to_string())?,
            File::First => piece_file::read_imported("first.mxl", FIRST)
                .map(|(read, score)| (read.kind, score))?,
        };
        let mut read = match kind {
            Kind::Midi => {
                let timeline = Timeline::from_smf(&score)?;
                Self {
                    passages: passages::of_midi(&timeline),
                    names: Vec::new(),
                    timeline,
                    score: None,
                }
            }
            kind => {
                let score = String::from_utf8(score).map_err(|error| error.to_string())?;
                let engraved = engraver().engrave_until(kind, score, left)?;
                let timeline =
                    Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?;
                let passages = passages::of_engraved(&engraved);
                let score = Score::place(engraved)?;
                Self {
                    timeline,
                    passages,
                    names: score.measures().iter().map(|m| m.name.clone()).collect(),
                    score: wanted.bars.then_some(score),
                }
            }
        };
        if let Some(hands) = &wanted.hands {
            read.timeline = read.timeline.with_hands(hands);
        }
        Ok(read)
    }

    /// Where the player stands in the piece `id`, with the steps passed that `passed` keeps. None for
    /// a piece with nothing to play.
    fn standing(&self, id: &str, passed: &BTreeMap<String, BTreeSet<u32>>) -> Option<Standing> {
        let ladder = Ladder::new(&self.passages, &self.timeline, passed)?;
        let climbs = ladder.climbs();
        // A part a repeat plays again is one part.
        let parts: BTreeSet<usize> = ladder.levels().first()?.iter().copied().collect();
        let (passage, step) = ladder.standing();
        let measures = &climbs[passage].measures;
        // A piece learnt shows its start.
        let learnt = ladder.learnt();
        let shown = if learnt {
            &climbs[0].measures
        } else {
            measures
        };
        let score = self.score.as_ref();
        let excerpt = score.and_then(|score| Excerpt::of(id, score, shown.clone()));
        let named = excerpt.as_ref().map_or(measures, |it| &it.measures);
        let next = (!learnt).then(|| Next {
            hands: hands(&climbs[passage], step),
            bars: match passage + 1 == climbs.len() && climbs.len() > 1 {
                true => "the whole piece".to_owned(),
                false => bars(named, &self.names),
            },
            from: format!("bar {}", measure_name(measures.start, &self.names)),
            how: how(step),
            waits: STEPS[step].wait,
            at: self
                .timeline
                .measure_start_ms(measures.start)
                .unwrap_or_default(),
        });
        let bars = (0..self.timeline.measure_count()).map(|at| measure_name(at, &self.names));
        let notes = self.timeline.notes();
        Some(Standing {
            learnt: parts.iter().filter(|&&at| climbs[at].learnt()).count(),
            parts: parts.len(),
            count: bars.collect::<BTreeSet<_>>().len(),
            hands: [Hand::Right, Hand::Left].map(|hand| notes.iter().any(|note| note.hand == hand)),
            next,
            bars: excerpt.map(Arc::new),
        })
    }
}

/// The hands of a step, as a sentence says them.
fn hands(climb: &Climb, step: usize) -> &'static str {
    match climb.hands(step) {
        "right hand" => "the right hand",
        "left hand" => "the left hand",
        _ => "both hands",
    }
}

/// "bars 9 to 12", "bar 9".
fn bars(measures: &Range<usize>, names: &[String]) -> String {
    let first = measure_name(measures.start, names);
    match measures.len() {
        1 => format!("bar {first}"),
        _ => format!("bars {first} to {}", measure_name(measures.end - 1, names)),
    }
}

/// How a step is played, after what it plays.
fn how(step: usize) -> String {
    match STEPS[step] {
        step if step.wait => "slowly".to_owned(),
        step if step.speed == 50 => "slowly, in time".to_owned(),
        step if step.speed == 100 => "at full speed".to_owned(),
        step => format!("at {} % speed", step.speed),
    }
}

impl Learning {
    /// Where the player stands in the piece `id`; none while it is not known, or cannot be.
    pub fn standing(&self, id: &str) -> Option<&Standing> {
        self.known.get(id)?.standing.as_ref()
    }

    /// Whether the piece `id` was read, whatever came of it.
    pub fn is_known(&self, id: &str) -> bool {
        self.known.contains_key(id)
    }

    /// How many times a piece was read, or its progress.
    #[cfg(test)]
    pub fn readings(&self) -> u64 {
        self.readings
    }

    /// These are the pieces shown, the first the one that matters most: they are read, or their
    /// progress alone when their files were. The others are forgotten.
    pub fn show(&mut self, wanted: Vec<Wanted>, store: Option<Store>, cx: &mut Context<Self>) {
        self.known
            .retain(|id, _| wanted.iter().any(|wanted| wanted.id == *id));
        self.store = store;
        self.queue = wanted.into();
        self.read_next(cx);
    }

    /// Nothing more is read, for the piece being opened to be alone; [`Learning::show`] starts again.
    pub fn rest(&mut self) {
        self.queue.clear();
        if let Some((_, left)) = self.reading.take() {
            left.leave();
        }
    }

    fn read_next(&mut self, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        let Some(wanted) = self.queue.pop_front() else {
            return;
        };
        let kept = self.known.get(&wanted.id);
        let kept = kept.filter(|known| wanted.is_met_by(&known.wanted));
        let read = kept.map(|known| known.read.clone());
        // What the known one was read with stays true of it.
        let wanted = kept.map_or(wanted, |known| known.wanted.clone());
        self.readings += 1;
        let number = self.readings;
        let left = Left::default();
        self.reading = Some((number, left.clone()));
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let (known, id) = cx
                .background_executor()
                .spawn(async move {
                    let read = read.unwrap_or_else(|| Read::of(&wanted, &left).ok().map(Arc::new));
                    // The one Gamme has is not a piece of the library: nothing is kept of it.
                    let store = store.filter(|_| matches!(wanted.file, File::At(_)));
                    let passed = store.map(|store| store.load(&wanted.id).ladder);
                    let standing = read
                        .as_ref()
                        .and_then(|read| read.standing(&wanted.id, &passed.unwrap_or_default()));
                    let id = wanted.id.clone();
                    let known = Known {
                        wanted,
                        read,
                        standing,
                    };
                    (known, id)
                })
                .await;
            this.update(cx, |this, cx| {
                // Given up meanwhile: what it could not read may well be read.
                if this.reading.as_ref().is_none_or(|(now, _)| *now != number) {
                    return;
                }
                this.reading = None;
                this.known.insert(id, known);
                cx.notify();
                this.read_next(cx);
            })
            .ok();
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::collections::{BTreeMap, BTreeSet};

    use super::{FIRST, Next, Read, Standing, Wanted, how, is_first};
    use crate::score_process::Left;

    /// The steps before `passed` of each passage are passed.
    fn kept(passed: &[(&str, u32)]) -> BTreeMap<String, BTreeSet<u32>> {
        passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect()
    }

    fn says(standing: &Standing) -> String {
        let Next {
            hands, bars, how, ..
        } = standing.next.as_ref().expect("something comes next");
        format!("{hands} of {bars}, {how}")
    }

    #[test]
    fn the_first_piece_is_the_one_the_list_names() {
        let list: serde_json::Value =
            serde_json::from_str(include_str!("../pieces/pieces-1.json")).unwrap();
        let first = &list["pieces"][0];
        assert_eq!(first["level"], 1);
        assert!(is_first(first["sha256"].as_str().unwrap()));
        assert_eq!(first["bytes"], FIRST.len());
    }

    #[test]
    fn a_piece_says_what_comes_next_and_shows_its_bars() {
        let first = Read::of(&Wanted::first(), &Left::default()).unwrap();
        let new = first.standing("a", &BTreeMap::new()).unwrap();
        assert_eq!((new.learnt, new.parts), (0, 6));
        assert_eq!(says(&new), "the right hand of bars 1 to 4, slowly");
        assert_eq!(new.next.as_ref().unwrap().at, 0.);
        assert!(new.bars.is_some());

        let begun = kept(&[("1-4", 8), ("5-8", 8), ("9-12", 1)]);
        let begun = first.standing("a", &begun).unwrap();
        assert_eq!((begun.learnt, begun.parts), (2, 6));
        // The line ends with bar 11: bar 12 is not drawn, and not named.
        assert_eq!(says(&begun), "the left hand of bars 9 to 11, slowly");
        assert_eq!(begun.bars.as_ref().unwrap().measures.len(), 3);
        let next = begun.next.as_ref().unwrap();
        assert_eq!(next.from, "bar 9");
        assert!(next.at > 0.);
        // With no bars drawn, all of them are named.
        let unseen = Read {
            score: None,
            ..Read::of(&Wanted::first(), &Left::default()).unwrap()
        };
        let passed = kept(&[("1-4", 8), ("5-8", 8), ("9-12", 1)]);
        let unseen = unseen.standing("a", &passed).unwrap();
        assert_eq!(says(&unseen), "the left hand of bars 9 to 12, slowly");

        let all = first.passages.iter().flatten();
        let all: Vec<_> = all.map(|passage| passage.id()).collect();
        let learnt: Vec<_> = all.iter().map(|id| (id.as_str(), 8)).collect();
        let learnt = first.standing("a", &kept(&learnt)).unwrap();
        assert_eq!((learnt.learnt, learnt.parts), (6, 6));
        assert_eq!(learnt.next, None);
        assert!(learnt.bars.is_some());
    }

    #[test]
    fn a_step_is_said_without_a_word_of_the_ladder() {
        let said: Vec<_> = (0..8).map(how).collect();
        assert_eq!(said[..3], ["slowly", "slowly", "slowly"]);
        assert_eq!(said[3], "slowly, in time");
        assert_eq!(
            said[4..7],
            ["at 60 % speed", "at 75 % speed", "at 90 % speed"]
        );
        assert_eq!(said[7], "at full speed");
    }
}
