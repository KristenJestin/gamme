//! Where the player stands in the pieces a page shows, without opening them: how many of their parts
//! are learnt, what comes next, and the few bars it is on (`excerpt.rs`). The home screen says it; the
//! play screen's own ladder (`rail.rs`) stands at the same place, as both read the same progress.
//!
//! A piece is read as the play screen reads it: engraved in a process of its own, its passages, then
//! its ladder. That is slow, and done off the main thread, one piece at a time, the first asked first.
//! The bars shown are then engraved apart, in a second process, for those said to be those drawn; when
//! that fails, the rest is said without them.
//! What the file gives is kept while the window is open, whatever hands its parts are given then; the
//! progress is read again each time, and the bars are engraved again only when others come next.
//!
//! Its words are those of the redesign (design §2): a bar, a part.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::*;

use crate::engraver::Layout;
use crate::excerpt::Excerpt;
use crate::ladder::{Climb, Ladder, STEPS};
use crate::library::{self, Piece};
use crate::meter;
use crate::passages::{self, Passage};
use crate::piece_file::{self, Kind};
use crate::progress::Store;
use crate::run_end::measure_name;
use crate::score::Score;
use crate::score_process::{Fault, Left};
use crate::timeline::{Hand, Part, PartHand, Timeline};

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
    /// Its staves, or the tracks of a MIDI file, each with the hand that plays it.
    pub rows: Vec<Part>,
    /// None once the whole piece is learnt.
    pub next: Option<Next>,
    /// The bars of what comes next, when the piece has a score and its bars were asked for.
    pub bars: Option<Arc<Excerpt>>,
}

/// What a file gives, whatever was played of it.
struct Read {
    /// The hands of its parts as they are guessed.
    timeline: Timeline,
    passages: Vec<Vec<Passage>>,
    /// The bars as the score prints them, in the order of play.
    names: Vec<String>,
    /// What its bars are engraved from, kept only for the piece whose bars are shown.
    source: Option<(Kind, String)>,
    drawn: Mutex<Option<Drawn>>,
}

/// The bars engraved last, by those asked: none when they could not be, which is not tried again.
type Drawn = (Range<usize>, Option<Arc<Excerpt>>);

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

    /// Whether what was read for `kept` does for this one, be its parts given to other hands.
    fn is_met_by(&self, kept: &Wanted) -> bool {
        kept.bars || !self.bars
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
pub fn engraver() -> &'static crate::engraver::Engraver {
    crate::engraver::shared()
}

/// The tests' own, whose resources are in a temporary folder.
#[cfg(test)]
pub fn engraver() -> &'static crate::engraver::Engraver {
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
        let started = meter::start();
        let score = match &wanted.file {
            File::At(file) => library::open_score(file).map_err(|error| error.to_string())?,
            File::First => piece_file::read_imported("first.mxl", FIRST)
                .map(|(read, score)| (read.kind, score))?,
        };
        let read = Self::made_of(score, wanted, left)?;
        meter::work(started, "a piece read");
        Ok(read)
    }

    /// What the score of `wanted` gives. Blocking.
    fn made_of(
        (kind, score): (Kind, Vec<u8>),
        wanted: &Wanted,
        left: &Left,
    ) -> Result<Self, String> {
        let read = match kind {
            Kind::Midi => {
                let timeline = Timeline::from_smf(&score)?;
                Self {
                    passages: passages::of_midi(&timeline),
                    names: Vec::new(),
                    timeline,
                    source: None,
                    drawn: Mutex::default(),
                }
            }
            kind => {
                let score = String::from_utf8(score).map_err(|error| error.to_string())?;
                let source = wanted.bars.then(|| (kind, score.clone()));
                let engraved = engraver().engrave_until(kind, score, left)?;
                let timeline =
                    Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?;
                let passages = passages::of_engraved(&engraved);
                let score = Score::place(engraved)?;
                Self {
                    timeline,
                    passages,
                    names: score.measures().iter().map(|m| m.name.clone()).collect(),
                    source,
                    drawn: Mutex::default(),
                }
            }
        };
        Ok(read)
    }

    /// The notes, the parts given to `hands` when the player chose them.
    fn played(&self, hands: Option<&[PartHand]>) -> Cow<'_, Timeline> {
        match hands {
            Some(hands) => Cow::Owned(self.timeline.with_hands(hands)),
            None => Cow::Borrowed(&self.timeline),
        }
    }

    /// The bars `measures` of the piece `id` engraved apart, or the first ones of them. Blocking.
    fn draw(&self, id: &str, measures: &Range<usize>, left: &Left) -> Option<Arc<Excerpt>> {
        let (kind, score) = self.source.as_ref()?;
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, bars)) = drawn.as_ref().filter(|(of, _)| of == measures) {
            return bars.clone();
        }
        let started = meter::start();
        let engraved = engraver().draw_as(*kind, score, Layout::Bars(measures.clone()), left);
        meter::work(started, "the bars of what comes next engraved");
        if engraved.as_ref().is_err_and(|fault| *fault == Fault::Left) {
            return None;
        }
        let bars = engraved.ok().and_then(Result::ok);
        let bars = bars.and_then(|bars| Excerpt::apart(id, bars, measures.start));
        let bars = bars.map(Arc::new);
        *drawn = Some((measures.clone(), bars.clone()));
        bars
    }

    /// Where the player stands in the piece `id`, its parts given to `hands_given`, with the steps passed
    /// that `passed` keeps. None for a piece with nothing to play. Blocking.
    fn standing(
        &self,
        id: &str,
        hands_given: Option<&[PartHand]>,
        passed: &BTreeMap<String, BTreeSet<u32>>,
        left: &Left,
    ) -> Option<Standing> {
        let timeline = self.played(hands_given);
        let ladder = Ladder::new(&self.passages, &timeline, passed)?;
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
        let excerpt = self.draw(id, shown, left);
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
            at: timeline
                .measure_start_ms(measures.start)
                .unwrap_or_default(),
        });
        let count = match self.names.is_empty() {
            true => timeline.measure_count(),
            false => self.names.iter().collect::<BTreeSet<_>>().len(),
        };
        let notes = timeline.notes();
        Some(Standing {
            learnt: parts.iter().filter(|&&at| climbs[at].learnt()).count(),
            parts: parts.len(),
            count,
            hands: [Hand::Right, Hand::Left].map(|hand| notes.iter().any(|note| note.hand == hand)),
            rows: timeline.parts().to_vec(),
            next,
            bars: excerpt,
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

/// Where the player stands in a piece of the library, for who only looks at it (`cli.rs`), and whether
/// the bars it names are known to be the window's: they are those drawn there, so they are engraved here
/// too, and that may fail. None for a piece with nothing to play. The error is why it is not told: it
/// could not be read, or that would write in the cache folder ([`crate::engraver::is_unpacked`]).
/// Blocking.
pub fn standing_in(
    library: &library::Library,
    piece: &Piece,
    passed: &BTreeMap<String, BTreeSet<u32>>,
) -> Result<Option<(Standing, bool)>, String> {
    // What the file is, whatever the library says it is: only a score is engraved.
    let score = library::open_score(&library.file(piece)).map_err(|error| error.to_string())?;
    let is_unpacked = || crate::paths::cache().is_some_and(|it| crate::engraver::is_unpacked(&it));
    if score.0.engraved() && !is_unpacked() {
        return Err("open a piece in the window once first".to_owned());
    }
    let left = Left::default();
    let read = Read::made_of(score, &Wanted::piece(library, piece, true), &left)?;
    let standing = read.standing(&piece.id, piece.hands.as_deref(), passed, &left);
    // A MIDI file has no bars to draw: all those of the part are named.
    let is_drawn = |it: &Standing| read.source.is_none() || it.bars.is_some();
    Ok(standing.map(|it| {
        let is_drawn = is_drawn(&it);
        (it, is_drawn)
    }))
}

/// The notes of a piece of the library in time, and the names of its bars in the order of play, none for
/// a file that has no score: for who checks bars of it (`exercises.rs`). Blocking.
pub fn made_of(
    library: &library::Library,
    piece: &Piece,
) -> Result<(Timeline, Vec<String>), String> {
    let read = Read::of(&Wanted::piece(library, piece, false), &Left::default())?;
    let timeline = read.played(piece.hands.as_deref()).into_owned();
    Ok((timeline, read.names))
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
        // What the known one was read with stays true of it, but the hands.
        let wanted = match kept {
            Some(known) => Wanted {
                hands: wanted.hands,
                ..known.wanted.clone()
            },
            None => wanted,
        };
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
                    let standing = read.as_ref().and_then(|read| {
                        let (hands, passed) = (wanted.hands.as_deref(), passed.unwrap_or_default());
                        read.standing(&wanted.id, hands, &passed, &left)
                    });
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

    use super::{FIRST, File, Next, Read, Standing, Wanted, engraver, how, is_first};
    use crate::engraver::Layout;
    use crate::piece_file::Kind;
    use crate::score::Score;
    use crate::score_process::Left;
    use crate::timeline::PartHand;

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

    /// The bars on the first line of what `source` gives for `measures`, as the score prints them.
    fn on_the_line(source: &(Kind, String), measures: std::ops::Range<usize>) -> Vec<String> {
        let layout = Layout::Bars(measures);
        let engraved = engraver().draw_as(source.0, &source.1, layout, &Left::default());
        let score = Score::place(engraved.unwrap().unwrap()).unwrap();
        let line = score.measures()[0].clone();
        let of_line = score
            .measures()
            .iter()
            .filter(|it| it.area.top == line.area.top);
        of_line.map(|it| it.name.clone()).collect()
    }

    /// Four bars for two hands, each of `notes` notes a hand, an eighth or shorter.
    fn four_bars(notes: usize) -> String {
        let kind = if notes == 8 { "eighth" } else { "32nd" };
        let hand = |staff: usize| {
            let note = |at: usize| {
                let step = ["C", "D", "E", "F"][at % 4];
                format!(
                    "<note><pitch><step>{step}</step><octave>{}</octave></pitch>\
                     <duration>{}</duration><voice>{staff}</voice><type>{kind}</type>\
                     <staff>{staff}</staff></note>",
                    6 - staff,
                    32 / notes,
                )
            };
            (0..notes).map(note).collect::<String>()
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
        let bars: String = (1..=4).map(bar).collect();
        format!(
            "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name/>\
             </score-part></part-list><part id=\"P1\">{bars}</part></score-partwise>"
        )
    }

    #[test]
    fn the_bars_said_are_the_bars_drawn() {
        let folder = tempfile::tempdir().unwrap();
        for (notes, all) in [(8, true), (32, false)] {
            let file = folder.path().join(format!("{notes}.musicxml"));
            std::fs::write(&file, four_bars(notes)).unwrap();
            let wanted = Wanted {
                file: File::At(file),
                ..Wanted::first()
            };
            let read = Read::of(&wanted, &Left::default()).unwrap();
            let asked = read.passages[0][0].measures.clone();
            assert_eq!(asked, 0..4);
            let source = read.source.as_ref().unwrap();
            let drawn = on_the_line(source, asked);
            assert_eq!(drawn.len() == 4, all, "{notes} notes a bar: {drawn:?}");
            let left = Left::default();
            let standing = read.standing("a", None, &BTreeMap::new(), &left).unwrap();
            assert_eq!(standing.bars.as_ref().unwrap().measures, 0..drawn.len());
            let said = match drawn.last().unwrap().as_str() {
                "1" => "bar 1".to_owned(),
                last => format!("bars 1 to {last}"),
            };
            assert_eq!(standing.next.unwrap().bars, said);
        }
    }

    #[test]
    fn bars_that_cannot_be_engraved_leave_the_rest_said() {
        let mut read = Read::of(&Wanted::first(), &Left::default()).unwrap();
        read.source = Some((Kind::MusicXml, "<score-partwise/>".to_owned()));
        let left = Left::default();
        let standing = read.standing("a", None, &BTreeMap::new(), &left).unwrap();
        assert!(standing.bars.is_none());
        assert_eq!(says(&standing), "the right hand of bars 1 to 4, slowly");
        // Given up, they may be drawn the next time.
        let read = Read::of(&Wanted::first(), &Left::default()).unwrap();
        left.leave();
        let standing = |left: &Left| read.standing("a", None, &BTreeMap::new(), left).unwrap();
        assert!(standing(&left).bars.is_none());
        assert!(standing(&Left::default()).bars.is_some());
    }

    #[test]
    fn a_piece_says_what_comes_next_and_shows_its_bars() {
        let left = Left::default();
        let first = Read::of(&Wanted::first(), &left).unwrap();
        let new = first.standing("a", None, &BTreeMap::new(), &left).unwrap();
        assert_eq!((new.learnt, new.parts), (0, 6));
        assert_eq!(says(&new), "the right hand of bars 1 to 4, slowly");
        assert_eq!(new.next.as_ref().unwrap().at, 0.);
        assert!(new.bars.is_some());

        let begun = kept(&[("1-4", 8), ("5-8", 8), ("9-12", 1)]);
        let begun = first.standing("a", None, &begun, &left).unwrap();
        assert_eq!((begun.learnt, begun.parts), (2, 6));
        assert_eq!(says(&begun), "the left hand of bars 9 to 12, slowly");
        let bars = begun.bars.as_ref().unwrap();
        assert_eq!(bars.measures.len(), 4);
        // On the play screen, the line ends with bar 11; here, the four are on one.
        let (kind, score) = first.source.clone().unwrap();
        let pages = engraver().engrave_until(kind, score, &left).unwrap();
        let pages = Score::place(pages).unwrap();
        let played = &pages.measures()[bars.measures.clone()];
        assert_ne!(played[2].area.top, played[3].area.top);
        let source = first.source.as_ref().unwrap();
        let drawn = on_the_line(source, bars.measures.clone());
        assert_eq!(drawn, ["9", "10", "11", "12"]);
        let next = begun.next.as_ref().unwrap();
        assert_eq!(next.from, "bar 9");
        assert!(next.at > 0.);
        // With no bars drawn, all of them are named.
        let unseen = Read {
            source: None,
            ..Read::of(&Wanted::first(), &Left::default()).unwrap()
        };
        let passed = kept(&[("1-4", 8), ("5-8", 8), ("9-12", 1)]);
        let unseen = unseen.standing("a", None, &passed, &left).unwrap();
        assert_eq!(says(&unseen), "the left hand of bars 9 to 12, slowly");

        let all = first.passages.iter().flatten();
        let all: Vec<_> = all.map(|passage| passage.id()).collect();
        let learnt: Vec<_> = all.iter().map(|id| (id.as_str(), 8)).collect();
        let learnt = first.standing("a", None, &kept(&learnt), &left).unwrap();
        assert_eq!((learnt.learnt, learnt.parts), (6, 6));
        assert_eq!(learnt.next, None);
        assert!(learnt.bars.is_some());
    }

    /// What was read once does for whatever hands the player gives after.
    #[test]
    fn the_rows_have_the_hands_they_are_given_and_those_that_do_not_fit_change_nothing() {
        use PartHand::{Left as L, Right as R};
        let read = Read::of(&Wanted::first(), &Left::default()).unwrap();
        let rows = |hands: Option<&[PartHand]>| {
            let standing = read.standing("a", hands, &BTreeMap::new(), &Left::default());
            let standing = standing.unwrap();
            let rows: Vec<_> = standing.rows.iter().map(|row| row.hand).collect();
            (rows, standing.hands)
        };
        let guess = (vec![R, L], [true, true]);
        assert_eq!(rows(None), guess);
        assert_eq!(rows(Some(&[L, L])), (vec![L, L], [false, true]));
        assert_eq!(rows(Some(&[PartHand::Split])), guess);
        assert_eq!(rows(None), guess, "the guess is still there");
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
