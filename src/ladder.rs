//! The practice ladder (design §4.1): the passages of a piece (`passages.rs`), each climbed step by
//! step, and where the player stands on it. Pure: it is told the judgements (`judge.rs`) and when
//! a pass is over, and says what comes of them; `progress.rs` keeps the steps passed.
//!
//! - **The order**: every passage of the first cut, in the order of play, then those that join
//!   them, level by level, up to the whole piece. The player stands at the first one not learnt,
//!   at its first step not passed; what comes after is locked. A passage played again by a repeat
//!   has the same id: it is climbed once.
//! - **The steps** are [`STEPS`]. A joined passage starts at [`JOINED`], both hands without the
//!   wait: its hands were learnt apart already. A step whose hand has no note in the passage is
//!   passed over: there is nothing to play in it. It is not one passed: once the hand has notes
//!   (the player corrected the hands of the piece), it is the next to play, and the steps
//!   passed after it still are. So is a step that only plays again what an earlier one did: both
//!   hands, when one of them has no note, are the other alone.
//! - **A run** is one pass over the passage, every note it owes judged. It is clean without a note
//!   missed or a wrong key and, once the wait is off, without a late note either. [`CLEAN_RUNS`]
//!   clean ones in a row pass the step. A fault starts the count again as soon as it is made. A
//!   run stopped midway (left, or a seek) has notes never judged: it counts for nothing, and takes
//!   nothing away. A pause is no stop: resumed where it stood, the run is the same.
//! - **A miss is said late**, some 350 ms after its note, when the next pass may have begun: the
//!   runs are told apart by the pass of each judgement, and a pass that is over waits for the
//!   notes it still owes. The count is read from the runs in the order they were played, not in
//!   the order they were judged: a fault takes nothing from the run before it.
//! - **A step passed** stops the climb ([`Ladder::waiting`]) until the player goes on
//!   ([`Ladder::go_on`]).
//! - **A step passed** can be played again ([`Ladder::practise`]), of any passage: it takes nothing
//!   away, and going on comes back to where the player stood.
//! - **What is kept** is the steps passed of each passage, by [`Passage::id`]. The count
//!   of clean runs is not: they are in a row in one sitting. An id no passage has any more (the
//!   cutting changed) is not looked at.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use crate::judge::{Grade, Judgement};
use crate::passages::Passage;
use crate::practice::Playing;
use crate::run_end::measure_name;
use crate::timeline::{Hand, Timeline};

/// What the design calls slow, in percent.
const SLOW: u32 = 50;

/// How many clean runs in a row pass a step.
pub const CLEAN_RUNS: u32 = 3;

/// One step of the ladder: what the player plays, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub playing: Playing,
    /// In percent.
    pub speed: u32,
    pub wait: bool,
}

const fn step(playing: Playing, speed: u32, wait: bool) -> Step {
    Step {
        playing,
        speed,
        wait,
    }
}

/// The steps of a passage, the first one first. What is kept of a passage is the places of those
/// passed: another list of steps is another format of the progress (`progress.rs`).
pub const STEPS: [Step; 8] = [
    step(Playing::Right, SLOW, true),
    step(Playing::Left, SLOW, true),
    step(Playing::Both, SLOW, true),
    step(Playing::Both, SLOW, false),
    step(Playing::Both, 60, false),
    step(Playing::Both, 75, false),
    step(Playing::Both, 90, false),
    step(Playing::Both, 100, false),
];

/// The first step of a joined passage, by its place in [`STEPS`]: both hands, the wait off.
const JOINED: usize = 3;

impl Step {
    /// Whether a note judged `grade` is a fault at this step.
    fn faults(&self, grade: Grade) -> bool {
        match grade {
            Grade::Missed | Grade::Wrong => true,
            Grade::Late => !self.wait,
            Grade::Perfect | Grade::Good => false,
        }
    }
}

/// `step`, by its place in [`STEPS`], played with `hands`: "both hands, 75 %".
fn step_words(hands: &str, step: usize) -> String {
    let how = match STEPS[step] {
        Step { wait: true, .. } => "wait".to_owned(),
        Step { speed: SLOW, .. } => "slow".to_owned(),
        Step { speed, .. } => format!("{speed} %"),
    };
    format!("{hands}, {how}")
}

/// The same, in a passage where each hand has notes.
pub fn usual_words(step: usize) -> String {
    let hands = match STEPS[step].playing {
        Playing::Right => "right hand",
        Playing::Left => "left hand",
        _ => "both hands",
    };
    step_words(hands, step)
}

/// A passage as it is climbed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Climb {
    /// [`Passage::id`].
    pub id: String,
    /// In the order of play, the first time it is played.
    pub measures: Range<usize>,
    /// The first of its steps: [`JOINED`] for a joined passage, which has none before it.
    pub first: usize,
    /// Which of its steps were passed, played that is.
    passed: [bool; STEPS.len()],
    /// The notes of each hand in it: right, left.
    notes: [usize; 2],
}

impl Climb {
    /// Whether `step` was passed: one passed over is not.
    pub fn passed(&self, step: usize) -> bool {
        self.passed.get(step).is_some_and(|&passed| passed)
    }

    /// Its first step left: not passed, and one it has.
    pub fn next(&self) -> Option<usize> {
        (self.first..STEPS.len()).find(|&step| !self.passed[step] && self.has(step))
    }

    /// Whether `step` is one of its own: from its first on, with something to play that no
    /// earlier one plays the same way. The others are passed over.
    pub fn has(&self, step: usize) -> bool {
        let exercise = |step: usize| {
            let [right, left] = self.notes;
            let notes = match STEPS[step].playing {
                Playing::Right => [right, 0],
                Playing::Left => [0, left],
                Playing::Both => [right, left],
                Playing::Listen => [0, 0],
            };
            (notes, STEPS[step].speed, STEPS[step].wait)
        };
        (self.first..STEPS.len()).contains(&step)
            && self.owed(step) > 0
            && (self.first..step).all(|earlier| exercise(earlier) != exercise(step))
    }

    pub fn learnt(&self) -> bool {
        self.next().is_none()
    }

    /// How many notes a run at `step` owes.
    fn owed(&self, step: usize) -> usize {
        let [right, left] = self.notes;
        match STEPS[step].playing {
            Playing::Right => right,
            Playing::Left => left,
            Playing::Both => right + left,
            Playing::Listen => 0,
        }
    }

    /// The hands that have notes in a step.
    pub fn hands(&self, step: usize) -> &'static str {
        match (STEPS[step].playing, self.notes) {
            (Playing::Right, _) | (_, [_, 0]) => "right hand",
            (Playing::Left, _) | (_, [0, _]) => "left hand",
            _ => "both hands",
        }
    }

    /// "both hands, 75 %".
    #[cfg(test)]
    fn words(&self, step: usize) -> String {
        format!("{}, {} %", self.hands(step), STEPS[step].speed)
    }

    /// A step told from the others in a few words: "left hand, wait", "both hands, slow", "both
    /// hands, 75 %".
    #[cfg(test)]
    pub fn step_words(&self, step: usize) -> String {
        step_words(self.hands(step), step)
    }

    /// How many of its own steps are passed, and how many it has.
    pub fn climbed(&self) -> (usize, usize) {
        let own = (0..STEPS.len()).filter(|&step| self.has(step));
        own.fold((0, 0), |(passed, all), step| {
            (passed + usize::from(self.passed[step]), all + 1)
        })
    }
}

/// What came of a judgement or of the end of a pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    /// The first fault of a run, in this measure (in the order of play): the count starts again.
    Fault { grade: Grade, measure: u32 },
    /// A clean run, the `n`th in a row.
    Clean(u32),
    /// The step is passed. `again`: it was already. `learnt`: it was the passage's last.
    Passed { again: bool, learnt: bool },
}

/// A run being played: one pass over the passage.
#[derive(Clone, Copy, Debug, Default)]
struct Run {
    /// Its notes judged so far; a wrong key is none.
    judged: usize,
    faulted: bool,
    /// Whether the clock played it to its end.
    over: bool,
}

impl Run {
    /// Whether it counts, when it owes `owed` notes: played to its end without a fault.
    fn clean(&self, owed: usize) -> bool {
        self.over && !self.faulted && self.judged >= owed
    }
}

/// Where the player stands in a piece, and the step he practises.
#[derive(Clone, Debug)]
pub struct Ladder {
    /// In the order they are climbed.
    climbs: Vec<Climb>,
    /// The passages of each level, by their place in `climbs`: a repeated one each time.
    levels: Vec<Vec<usize>>,
    /// The passage and the step practised.
    passage: usize,
    step: usize,
    waiting: bool,
    /// The runs of the step practised, in the order they were played: by judge, then pass.
    runs: BTreeMap<(u32, u32), Run>,
    /// How many times the judge's passes started again from 0.
    judge: u32,
}

impl Ladder {
    /// The ladder of the passages of `levels`, as `passages.rs` cuts them, with the steps passed
    /// that `passed` keeps by passage; the player stands at the first step left. None for a piece
    /// with no passage.
    pub fn new(
        levels: &[Vec<Passage>],
        timeline: &Timeline,
        passed: &BTreeMap<String, BTreeSet<u32>>,
    ) -> Option<Self> {
        let mut climbs: Vec<Climb> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        let levels: Vec<Vec<usize>> = levels
            .iter()
            .enumerate()
            .map(|(level, passages)| {
                let place = |passage: &Passage| {
                    let id = passage.id();
                    *places.entry(id.clone()).or_insert_with(|| {
                        let kept = passed.get(&id);
                        climbs.push(Climb {
                            measures: passage.measures.clone(),
                            first: if level == 0 { 0 } else { JOINED },
                            passed: std::array::from_fn(|step| {
                                kept.is_some_and(|kept| kept.contains(&(step as u32)))
                            }),
                            notes: notes(timeline, &passage.measures),
                            id,
                        });
                        climbs.len() - 1
                    })
                };
                passages.iter().map(place).collect()
            })
            .collect();
        if climbs.is_empty() {
            return None;
        }
        let mut ladder = Self {
            climbs,
            levels,
            passage: 0,
            step: 0,
            waiting: false,
            runs: BTreeMap::new(),
            judge: 0,
        };
        ladder.go_on();
        Some(ladder)
    }

    /// The passages, in the order they are climbed.
    pub fn climbs(&self) -> &[Climb] {
        &self.climbs
    }

    /// The passages of each level, the shortest first, by their place in [`Ladder::climbs`].
    pub fn levels(&self) -> &[Vec<usize>] {
        &self.levels
    }

    /// Where the player stands: the first passage not learnt and its first step left; the last
    /// step of the whole piece once everything is learnt.
    pub fn standing(&self) -> (usize, usize) {
        self.climbs
            .iter()
            .enumerate()
            .find_map(|(passage, climb)| Some((passage, climb.next()?)))
            .unwrap_or((self.climbs.len() - 1, STEPS.len() - 1))
    }

    /// The passage practised and its step, by their places in [`Ladder::climbs`] and [`STEPS`].
    pub fn practised(&self) -> (usize, usize) {
        (self.passage, self.step)
    }

    /// The clean runs in a row, up to [`CLEAN_RUNS`].
    pub fn clean(&self) -> u32 {
        let owed = self.owed();
        let mut clean = 0;
        for run in self.runs.values() {
            if run.faulted {
                clean = 0;
            } else if run.clean(owed) {
                clean += 1;
            }
            // The step was passed there: what was played after it takes nothing away.
            if clean == CLEAN_RUNS {
                break;
            }
        }
        clean
    }

    /// How many notes a run of the step practised owes.
    fn owed(&self) -> usize {
        self.climbs[self.passage].owed(self.step)
    }

    /// Whether the step practised was just passed: nothing counts until the player goes on.
    pub fn waiting(&self) -> bool {
        self.waiting
    }

    /// Whether the whole piece is learnt.
    pub fn learnt(&self) -> bool {
        self.climbs.iter().all(Climb::learnt)
    }

    /// Goes on, or back, to where the player stands, the count at 0.
    pub fn go_on(&mut self) {
        let (passage, step) = self.standing();
        self.start(passage, step);
    }

    /// Whether the player may practise `step` of `passage`: he stands there, or passed it, and it
    /// is not passed over.
    pub fn open(&self, passage: usize, step: usize) -> bool {
        self.climbs.get(passage).is_some_and(|climb| {
            climb.has(step) && ((passage, step) == self.standing() || climb.passed(step))
        })
    }

    /// Practises a step again, the count at 0; false, and nothing done, for one that is not
    /// [`Ladder::open`].
    pub fn practise(&mut self, passage: usize, step: usize) -> bool {
        let open = self.open(passage, step);
        if open {
            self.start(passage, step);
        }
        open
    }

    fn start(&mut self, passage: usize, step: usize) {
        (self.passage, self.step) = (passage, step);
        self.waiting = false;
        self.runs.clear();
    }

    /// The judge counts its passes from 0 again (another judge, or another of its runs): those
    /// to come are not those it said before. The count stays.
    pub fn judged_anew(&mut self) {
        self.judge += 1;
    }

    /// A judgement of the step practised.
    pub fn judged(&mut self, judgement: &Judgement) -> Option<News> {
        if self.waiting {
            return None;
        }
        let owed = self.owed();
        let run = self.runs.entry((self.judge, judgement.pass)).or_default();
        let counted = run.clean(owed);
        run.judged += usize::from(judgement.note.is_some());
        if STEPS[self.step].faults(judgement.grade) {
            let first = !run.faulted;
            run.faulted = true;
            return first.then_some(News::Fault {
                grade: judgement.grade,
                measure: judgement.measure,
            });
        }
        match !counted && run.clean(owed) {
            true => self.count(),
            false => None,
        }
    }

    /// The clock played `pass` to the end of the passage, and no key struck in it is still to be
    /// read (`Judge::played`). Told again, it changes nothing.
    pub fn over(&mut self, pass: u32) -> Option<News> {
        if self.waiting {
            return None;
        }
        let owed = self.owed();
        let run = self.runs.entry((self.judge, pass)).or_default();
        let told = std::mem::replace(&mut run.over, true);
        match !told && run.clean(owed) {
            true => self.count(),
            false => None,
        }
    }

    /// What comes of one more clean run: nothing to say when a fault was made since.
    fn count(&mut self) -> Option<News> {
        match self.clean() {
            0 => return None,
            clean if clean < CLEAN_RUNS => return Some(News::Clean(clean)),
            _ => self.waiting = true,
        }
        let climb = &mut self.climbs[self.passage];
        let again = std::mem::replace(&mut climb.passed[self.step], true);
        Some(News::Passed {
            again,
            learnt: !again && climb.learnt(),
        })
    }

    /// Where the player stands, in a line for the tests: "measures 9–12, both hands, 75 %". `names`
    /// are the measures' as the score prints them, in the order of play.
    #[cfg(test)]
    pub fn sentence(&self, names: &[impl AsRef<str>]) -> String {
        let (passage, step) = self.standing();
        let words = self.climbs[passage].words(step);
        format!("{}, {words}", self.name(passage, names))
    }

    /// "measures 9–12", "measure 9", "the whole piece".
    pub fn name(&self, passage: usize, names: &[impl AsRef<str>]) -> String {
        if passage + 1 == self.climbs.len() {
            return "the whole piece".to_owned();
        }
        let measures = &self.climbs[passage].measures;
        let first = measure_name(measures.start, names);
        match measures.len() {
            1 => format!("measure {first}"),
            _ => format!(
                "measures {first}\u{2013}{}",
                measure_name(measures.end - 1, names)
            ),
        }
    }
}

/// The notes of each hand in `measures`: right, left.
fn notes(timeline: &Timeline, measures: &Range<usize>) -> [usize; 2] {
    let of = |hand: Hand| {
        timeline
            .notes()
            .iter()
            .filter(|note| note.hand == hand && measures.contains(&(note.measure as usize)))
            .count()
    };
    [of(Hand::Right), of(Hand::Left)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{Expected, GRACE_MS, Judge, Moment, Windows, expected};
    use crate::passages;
    use crate::progress::Store;
    use crate::timeline::Note;

    /// A measure lasts 2 s, a beat 500 ms.
    const MEASURE_MS: f64 = 2_000.;

    const NONE: [&str; 0] = [];

    /// `measures` measures of four beats, each hand a note on each beat but where `silent` says
    /// it has none.
    fn piece(measures: usize, silent: impl Fn(usize, Hand) -> bool) -> Timeline {
        let mut notes = Vec::new();
        for beat in 0..measures * 4 {
            for (hand, key) in [(Hand::Right, 72), (Hand::Left, 48)] {
                if silent(beat / 4, hand) {
                    continue;
                }
                let on_ms = beat as f64 * 500.;
                notes.push(Note {
                    key: key + (beat % 4) as u8,
                    velocity: 90,
                    on_ms,
                    off_ms: on_ms + 400.,
                    hand,
                    part: 0,
                    measure: 0,
                    element: None,
                });
            }
        }
        let starts = (0..measures).map(|m| m as f64 * MEASURE_MS).collect();
        Timeline::new(notes, starts, measures as f64 * MEASURE_MS)
    }

    fn full(measures: usize) -> Timeline {
        piece(measures, |_, _| false)
    }

    /// The first `passed` steps of each passage.
    fn kept(passed: &[(&str, u32)]) -> BTreeMap<String, BTreeSet<u32>> {
        passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect()
    }

    fn ladder(timeline: &Timeline, passed: &[(&str, u32)]) -> Ladder {
        Ladder::new(&passages::of_midi(timeline), timeline, &kept(passed)).unwrap()
    }

    fn ids(ladder: &Ladder) -> Vec<&str> {
        ladder.climbs().iter().map(|c| c.id.as_str()).collect()
    }

    /// How a run is played: each note owed, by its rank in the passage, struck this much real time
    /// after it is due, or not at all; and a key that is for no note, after the note of that rank.
    #[derive(Clone, Copy)]
    struct Play {
        missed: Option<usize>,
        late: Option<usize>,
        wrong: Option<usize>,
        /// A key for no note, struck just before the loop comes round and read just after.
        seam: bool,
        /// Paused after this many notes, then resumed there.
        paused: Option<usize>,
        /// Stopped after this many notes.
        stopped: Option<usize>,
    }

    const CLEAN: Play = Play {
        missed: None,
        late: None,
        wrong: None,
        seam: false,
        paused: None,
        stopped: None,
    };

    fn judgement(note: Option<usize>, pass: u32, grade: Grade) -> Judgement {
        Judgement {
            grade,
            key: 60,
            note,
            measure: 3,
            pass,
            offset_ms: None,
            timed: true,
            speed: 1.,
            at_ms: 0.,
        }
    }

    /// The notes `notes` of `pass`, all good: what came of the last one.
    fn good(ladder: &mut Ladder, pass: u32, notes: Range<usize>) -> Option<News> {
        let mut news = None;
        for note in notes {
            news = ladder.judged(&judgement(Some(note), pass, Grade::Good));
        }
        news
    }

    /// A scripted player: the real judge, fed the keys he strikes as the clock loops the passage.
    struct Player {
        judge: Judge,
        owed: Vec<Expected>,
        step: Step,
        start: f64,
        end: f64,
        seeks: u32,
        heard: usize,
        /// In ms of real time.
        latency: f64,
    }

    impl Player {
        /// Sits down at the step `ladder` practises.
        fn at(ladder: &Ladder, timeline: &Timeline) -> Self {
            Self::with_latency(ladder, timeline, 0.)
        }

        /// The same, each key arriving `latency` ms after it was struck.
        fn with_latency(ladder: &Ladder, timeline: &Timeline, latency: f64) -> Self {
            let (passage, step) = ladder.practised();
            let (step, measures) = (STEPS[step], ladder.climbs()[passage].measures.clone());
            let start = measures.start as f64 * MEASURE_MS;
            let end = measures.end as f64 * MEASURE_MS;
            let all = expected(timeline, step.playing);
            let starts = (0..timeline.measure_count())
                .map(|m| m as f64 * MEASURE_MS)
                .collect();
            let mut judge = Judge::new(
                all.clone(),
                starts,
                timeline.duration_ms(),
                Windows::DEFAULT,
                latency,
            );
            judge.set_loop([(start, end)]);
            let mut player = Self {
                judge,
                owed: all
                    .into_iter()
                    .filter(|note| note.on_ms >= start && note.on_ms < end)
                    .collect(),
                step,
                start,
                end,
                seeks: 0,
                heard: 0,
                latency,
            };
            player.judge.at(player.moment(start));
            player
        }

        fn moment(&self, ms: f64) -> Moment {
            Moment {
                seeks: self.seeks,
                ms,
                published_ms: ms,
                speed: f64::from(self.step.speed) / 100.,
                wait: self.step.wait,
                playing: true,
            }
        }

        /// What the ladder makes of what the judge said since it was last heard, and of the pass
        /// it last said over.
        fn hear(&mut self, ladder: &mut Ladder) -> Vec<News> {
            let new = &self.judge.run().judgements()[self.heard..];
            let mut news: Vec<News> = new.iter().filter_map(|j| ladder.judged(j)).collect();
            self.heard += new.len();
            news.extend(self.judge.played().and_then(|pass| ladder.over(pass)));
            news
        }

        /// One pass, then the next one's start, until the judge says this one over. The keys of
        /// the next are read after that, from its start: a key is always read a little late.
        fn run(&mut self, ladder: &mut Ladder, play: Play) -> Vec<News> {
            let mut news = Vec::new();
            let speed = f64::from(self.step.speed) / 100.;
            let latency = match self.step.wait {
                true => 0.,
                false => self.latency * speed,
            };
            for (rank, note) in self.owed.clone().into_iter().enumerate() {
                if play.stopped == Some(rank) {
                    // A seek back to the start: neither a wrap nor the end of the pass.
                    self.seeks += 2;
                    self.judge.at(self.moment(self.start));
                    news.extend(self.hear(ladder));
                    return news;
                }
                if play.paused == Some(rank) {
                    for playing in [false, false, true] {
                        self.judge.at(Moment {
                            playing,
                            ..self.moment(note.on_ms - 200.)
                        });
                        news.extend(self.hear(ladder));
                    }
                }
                let after = latency
                    + match play.late == Some(rank) {
                        true => 200. * speed,
                        false => 0.,
                    };
                if play.missed != Some(rank) {
                    self.judge.strike(note.key, self.moment(note.on_ms + after));
                }
                if play.wrong == Some(rank) {
                    self.judge.strike(100, self.moment(note.on_ms + after));
                }
                news.extend(self.hear(ladder));
            }
            self.judge.at(self.moment(self.end - 1.));
            news.extend(self.hear(ladder));
            self.seeks += 1;
            self.judge.at(self.moment(self.start));
            news.extend(self.hear(ladder));
            if play.seam {
                self.judge
                    .strike(100, self.moment(self.start + latency - 20. * speed));
                news.extend(self.hear(ladder));
            }
            let closed = self.start + latency + (GRACE_MS + 1.) * speed;
            self.judge.at(self.moment(closed));
            news.extend(self.hear(ladder));
            news
        }
    }

    /// Three clean runs of the step practised, then on to the next.
    fn climb(ladder: &mut Ladder, timeline: &Timeline) -> Vec<News> {
        let mut player = Player::at(ladder, timeline);
        let news = (0..CLEAN_RUNS)
            .flat_map(|_| player.run(ladder, CLEAN))
            .collect();
        ladder.go_on();
        news
    }

    #[test]
    fn a_piece_never_practised_starts_with_the_right_hand_of_its_first_passage() {
        let timeline = full(8);
        let ladder = ladder(&timeline, &[]);
        assert_eq!(ids(&ladder), ["1-4", "5-8", "1-8"]);
        assert_eq!(ladder.levels(), [vec![0, 1], vec![2]]);
        assert_eq!(ladder.practised(), (0, 0));
        assert_eq!(ladder.clean(), 0);
        assert_eq!(STEPS[0], step(Playing::Right, 50, true));
        assert_eq!(
            ladder.sentence(&NONE),
            "measures 1\u{2013}4, right hand, 50 %"
        );
    }

    #[test]
    fn a_piece_without_a_note_has_no_ladder() {
        let timeline = Timeline::new(Vec::new(), vec![0.], MEASURE_MS);
        let levels = passages::of_midi(&timeline);
        assert!(Ladder::new(&levels, &timeline, &BTreeMap::new()).is_none());
    }

    #[test]
    fn three_clean_runs_in_a_row_pass_the_step_which_waits_to_go_on() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[]);
        let mut player = Player::at(&ladder, &timeline);
        assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(1)]);
        assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(2)]);
        assert_eq!(
            player.run(&mut ladder, CLEAN),
            [News::Passed {
                again: false,
                learnt: false
            }]
        );
        assert!(ladder.waiting());
        assert_eq!(ladder.climbs()[0].next(), Some(1));
        // Nothing counts until the player goes on, and the step shown is the one passed.
        assert!(player.run(&mut ladder, CLEAN).is_empty());
        assert_eq!((ladder.practised(), ladder.clean()), ((0, 0), 3));
        ladder.go_on();
        assert!(!ladder.waiting());
        assert_eq!((ladder.practised(), ladder.clean()), ((0, 1), 0));
    }

    #[test]
    fn a_note_missed_or_a_wrong_key_starts_the_count_again_at_once() {
        let timeline = full(8);
        for (step, play, grade) in [
            (
                0,
                Play {
                    missed: Some(9),
                    ..CLEAN
                },
                Grade::Missed,
            ),
            (
                0,
                Play {
                    wrong: Some(9),
                    ..CLEAN
                },
                Grade::Wrong,
            ),
            (
                5,
                Play {
                    missed: Some(17),
                    ..CLEAN
                },
                Grade::Missed,
            ),
            (
                5,
                Play {
                    wrong: Some(17),
                    ..CLEAN
                },
                Grade::Wrong,
            ),
        ] {
            let mut ladder = ladder(&timeline, &[("1-4", step)]);
            let mut player = Player::at(&ladder, &timeline);
            player.run(&mut ladder, CLEAN);
            player.run(&mut ladder, CLEAN);
            // The third measure, counted from 0; one piece of news for the run, not two.
            assert_eq!(
                player.run(&mut ladder, play),
                [News::Fault { grade, measure: 2 }],
                "step {step}"
            );
            assert_eq!(ladder.clean(), 0, "step {step}, {grade:?}");
            assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(1)]);
            assert_eq!(ladder.climbs()[0].next(), Some(step as usize), "not passed");
        }
    }

    #[test]
    fn a_late_note_is_a_fault_once_the_wait_is_off_only() {
        let timeline = full(8);
        let late = Play {
            late: Some(6),
            ..CLEAN
        };
        for (step, played) in STEPS.iter().enumerate() {
            let mut ladder = ladder(&timeline, &[("1-4", step as u32)]);
            let news = Player::at(&ladder, &timeline).run(&mut ladder, late);
            match played.wait {
                true => assert_eq!(news, [News::Clean(1)], "step {step}"),
                false => assert!(
                    matches!(
                        news[..],
                        [News::Fault {
                            grade: Grade::Late,
                            ..
                        }]
                    ),
                    "step {step}: {news:?}"
                ),
            }
        }
    }

    #[test]
    fn a_miss_of_the_last_note_said_after_the_loop_came_round_is_of_its_own_run() {
        // A note 60 ms before the end of measure 4: its miss is said 290 ms into the next pass.
        let mut notes = full(8).notes().to_vec();
        let first = notes[0];
        notes.push(Note {
            key: 80,
            on_ms: 7_940.,
            off_ms: 7_990.,
            ..first
        });
        let starts = (0..8).map(|m| f64::from(m) * MEASURE_MS).collect();
        let timeline = Timeline::new(notes, starts, 8. * MEASURE_MS);
        let mut ladder = ladder(&timeline, &[("1-4", 7)]);
        let mut player = Player::at(&ladder, &timeline);
        let last = player.owed.iter().position(|note| note.key == 80).unwrap();
        assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(1)]);
        let missed = Play {
            missed: Some(last),
            ..CLEAN
        };
        assert!(player.run(&mut ladder, missed).is_empty(), "not said yet");
        assert_eq!(
            player.run(&mut ladder, CLEAN),
            [
                News::Fault {
                    grade: Grade::Missed,
                    measure: 3
                },
                News::Clean(1)
            ],
            "the run after it is clean, and counted"
        );
    }

    #[test]
    fn a_pass_that_is_over_waits_for_the_notes_it_still_owes() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 7)]);
        good(&mut ladder, 0, 0..31);
        assert_eq!(ladder.over(0), None, "a note is still owed");
        // The next pass's first note comes before the miss of the last one's.
        ladder.judged(&judgement(Some(0), 1, Grade::Good));
        assert_eq!(
            ladder.judged(&judgement(Some(31), 0, Grade::Missed)),
            Some(News::Fault {
                grade: Grade::Missed,
                measure: 3
            })
        );
        good(&mut ladder, 1, 1..32);
        // A wrong key after the last note is still in the run.
        assert_eq!(ladder.clean(), 0);
        ladder.judged(&judgement(None, 1, Grade::Wrong));
        assert_eq!(ladder.over(1), None);
        assert_eq!(ladder.clean(), 0);
    }

    #[test]
    fn a_fault_takes_nothing_from_the_run_before_it_judged_after() {
        let timeline = full(8);
        let passed = Some(News::Passed {
            again: false,
            learnt: true,
        });
        // The third run still owes its last note, or is not said over yet, when the fourth has
        // a wrong key.
        for owes in [true, false] {
            let mut ladder = ladder(&timeline, &[("1-4", 7)]);
            for pass in 0..2 {
                good(&mut ladder, pass, 0..32);
                assert_eq!(ladder.over(pass), Some(News::Clean(pass + 1)));
            }
            good(&mut ladder, 2, 0..31);
            match owes {
                true => assert_eq!(ladder.over(2), None),
                false => assert_eq!(good(&mut ladder, 2, 31..32), None),
            }
            assert!(ladder.judged(&judgement(None, 3, Grade::Wrong)).is_some());
            assert_eq!(ladder.clean(), 0, "at once");
            let news = match owes {
                true => good(&mut ladder, 2, 31..32),
                false => ladder.over(2),
            };
            assert_eq!(news, passed, "owes {owes}");
            assert_eq!(ladder.clean(), 3);
        }
        // Short of the third, the fault is the last word.
        let mut ladder = ladder(&timeline, &[("1-4", 7)]);
        good(&mut ladder, 0, 0..31);
        ladder.over(0);
        ladder.judged(&judgement(None, 1, Grade::Wrong));
        assert_eq!(good(&mut ladder, 0, 31..32), None);
        assert_eq!(ladder.clean(), 0);
    }

    #[test]
    fn a_wrong_key_struck_before_the_seam_and_read_after_it_is_of_the_run_it_was_struck_in() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 7)]);
        let mut player = Player::with_latency(&ladder, &timeline, 80.);
        player.run(&mut ladder, CLEAN);
        assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(2)]);
        let seam = Play {
            seam: true,
            ..CLEAN
        };
        assert_eq!(
            player.run(&mut ladder, seam),
            [News::Fault {
                grade: Grade::Wrong,
                measure: 3
            }]
        );
        assert_eq!((ladder.clean(), ladder.waiting()), (0, false), "not passed");
        assert_eq!(player.run(&mut ladder, CLEAN), [News::Clean(1)]);
    }

    #[test]
    fn halves_of_two_runs_of_the_judge_do_not_make_one() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 7)]);
        good(&mut ladder, 0, 0..32);
        assert_eq!(ladder.over(0), Some(News::Clean(1)));
        good(&mut ladder, 1, 0..16);
        ladder.judged_anew();
        good(&mut ladder, 1, 16..32);
        assert_eq!(ladder.over(1), None);
        assert_eq!(ladder.clean(), 1, "and nothing taken away");
        good(&mut ladder, 2, 0..32);
        assert_eq!(ladder.over(2), Some(News::Clean(2)));
        assert_eq!(ladder.over(2), None, "told again");
        assert_eq!(ladder.clean(), 2);
    }

    #[test]
    fn a_run_stopped_midway_does_not_count_and_takes_nothing_away() {
        let timeline = full(8);
        for step in [0, 6] {
            let mut ladder = ladder(&timeline, &[("1-4", step)]);
            let mut player = Player::at(&ladder, &timeline);
            player.run(&mut ladder, CLEAN);
            player.run(&mut ladder, CLEAN);
            let stopped = Play {
                stopped: Some(7),
                ..CLEAN
            };
            assert!(player.run(&mut ladder, stopped).is_empty());
            assert_eq!(ladder.clean(), 2, "step {step}");
            assert!(matches!(
                player.run(&mut ladder, CLEAN)[..],
                [News::Passed { .. }]
            ));
        }
    }

    #[test]
    fn a_run_paused_and_resumed_where_it_stood_is_the_same_run() {
        let timeline = full(8);
        for step in [0, 6] {
            let mut ladder = ladder(&timeline, &[("1-4", step)]);
            let mut player = Player::at(&ladder, &timeline);
            let paused = Play {
                paused: Some(8),
                ..CLEAN
            };
            assert_eq!(player.run(&mut ladder, paused), [News::Clean(1)]);
            // What was played before the pause is still of the run.
            let wrong = Play {
                wrong: Some(3),
                ..paused
            };
            assert!(matches!(
                player.run(&mut ladder, wrong)[..],
                [News::Fault { .. }]
            ));
            assert_eq!(ladder.clean(), 0, "step {step}");
        }
    }

    #[test]
    fn a_player_climbs_the_whole_piece_in_order() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[]);
        let mut climbed = Vec::new();
        let mut last = Vec::new();
        while !ladder.learnt() {
            climbed.push(ladder.practised());
            last = climb(&mut ladder, &timeline);
        }
        let mut wanted: Vec<(usize, usize)> = Vec::new();
        wanted.extend((0..8).map(|step| (0, step)));
        wanted.extend((0..8).map(|step| (1, step)));
        // Joined: from both hands, the wait off.
        wanted.extend((3..8).map(|step| (2, step)));
        assert_eq!(climbed, wanted);
        assert_eq!(
            last.last(),
            Some(&News::Passed {
                again: false,
                learnt: true
            })
        );
        assert_eq!(ladder.practised(), (2, 7));
        assert_eq!(ladder.sentence(&NONE), "the whole piece, both hands, 100 %");
    }

    #[test]
    fn what_comes_after_where_the_player_stands_is_locked() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 8), ("5-8", 5)]);
        assert_eq!(ladder.practised(), (1, 5));
        for (passage, step) in [(1, 6), (1, 7), (2, 0), (2, 3), (3, 0), (0, 8)] {
            assert!(!ladder.practise(passage, step), "{passage}, {step}");
            assert_eq!(ladder.practised(), (1, 5), "nothing changed");
        }
        for (passage, step) in [(0, 0), (0, 7), (1, 0), (1, 5)] {
            assert!(ladder.open(passage, step), "{passage}, {step}");
        }
    }

    #[test]
    fn a_joined_passage_has_no_step_before_its_first() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 8), ("5-8", 8), ("1-8", 5)]);
        assert_eq!(ladder.practised(), (2, 5));
        for step in 0..JOINED {
            assert!(!ladder.practise(2, step), "{step}");
        }
        assert!(ladder.practise(2, JOINED));
    }

    #[test]
    fn going_back_to_an_earlier_step_loses_nothing_and_comes_back() {
        let timeline = full(8);
        let mut ladder = ladder(&timeline, &[("1-4", 8), ("5-8", 5)]);
        let before = ladder.climbs().to_vec();
        for (passage, step) in [(1, 2), (0, 7)] {
            Player::at(&ladder, &timeline).run(&mut ladder, CLEAN);
            assert!(ladder.practise(passage, step));
            assert_eq!(ladder.clean(), 0, "the count is of one step");
            assert_eq!(ladder.standing(), (1, 5));
            let news = climb(&mut ladder, &timeline);
            assert_eq!(
                news.last(),
                Some(&News::Passed {
                    again: true,
                    learnt: false
                })
            );
            assert_eq!(ladder.climbs(), before);
            assert_eq!(ladder.practised(), (1, 5), "back where he stood");
        }
        // Without passing it, too.
        assert!(ladder.practise(1, 0));
        ladder.go_on();
        assert_eq!(ladder.practised(), (1, 5));
    }

    #[test]
    fn a_repeated_passage_is_climbed_once() {
        let timeline = full(12);
        // Measures 1 to 4 twice, then 5 to 8.
        let mut levels = passages::of_midi(&timeline);
        let again = levels[0][0].clone();
        levels[0][1] = again;
        let ladder = Ladder::new(&levels, &timeline, &kept(&[("1-4", 8)])).unwrap();
        assert_eq!(ladder.levels()[0], [0, 0, 1], "shown each time");
        assert_eq!(ids(&ladder), ["1-4", "9-12", "1-8", "1-12"]);
        assert_eq!(ladder.practised(), (1, 0));
    }

    #[test]
    fn an_odd_passage_that_goes_up_as_it_is_is_not_climbed_again() {
        // Ten measures: 1-4, 5-8, 9-10; then 1-8 and 9-10 again; then the whole.
        let timeline = full(10);
        let ladder = ladder(&timeline, &[]);
        assert_eq!(ids(&ladder), ["1-4", "5-8", "9-10", "1-8", "1-10"]);
        assert_eq!(ladder.levels()[1], [3, 2]);
        assert_eq!(ladder.climbs()[2].next(), Some(0), "from its first step");
        assert_eq!(ladder.climbs()[3].next(), Some(JOINED));
    }

    #[test]
    fn a_step_whose_hand_has_nothing_to_play_is_passed_over() {
        // The right hand comes in at measure 5; nobody plays in measures 9 to 12.
        let timeline = piece(16, |measure, hand| {
            (measure < 4 && hand == Hand::Right) || (8..12).contains(&measure)
        });
        let mut ladder = ladder(&timeline, &[]);
        assert_eq!(ladder.practised(), (0, 1), "the left hand first");
        assert!(!ladder.practise(0, 0), "nothing to play");
        assert!(ladder.climbs()[2].learnt());
        while ladder.practised().0 == 0 {
            climb(&mut ladder, &timeline);
        }
        assert_eq!(ladder.practised(), (1, 0));
    }

    #[test]
    fn both_hands_are_passed_over_where_they_only_repeat_the_one_that_plays() {
        for (silent, alone) in [(Hand::Left, 0), (Hand::Right, 1)] {
            let timeline = piece(4, |_, hand| hand == silent);
            let mut ladder = ladder(&timeline, &[]);
            let mut climbed = Vec::new();
            while !ladder.learnt() {
                climbed.push(ladder.practised().1);
                climb(&mut ladder, &timeline);
            }
            // The wait off is another exercise, and so is each speed.
            assert_eq!(climbed, [alone, 3, 4, 5, 6, 7]);
            assert!(!ladder.climbs()[0].passed(2), "nor kept as passed");
            assert!(!ladder.open(0, 2));
        }
    }

    #[test]
    fn a_step_passed_over_opens_again_once_its_hand_has_notes() {
        const ID: &str = "0123456789abcdef01234567";
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(&home.path().join("state/gamme"));
        // The hands of a MIDI file, all given to the right at first.
        let before = piece(8, |_, hand| hand == Hand::Left);
        let mut ladder = ladder(&before, &[]);
        let mut climbed = Vec::new();
        for _ in 0..3 {
            let (passage, step) = ladder.practised();
            climbed.push(step);
            climb(&mut ladder, &before);
            let id = &ladder.climbs()[passage].id;
            store.pass_step(ID, id, step as u32).unwrap();
        }
        assert_eq!(
            climbed,
            [0, 3, 4],
            "the left hand's, then both, passed over"
        );
        assert!(!ladder.climbs()[0].passed(1), "which is not passed");
        // Corrected: the left hand has notes.
        let after = full(8);
        let levels = passages::of_midi(&after);
        let mut ladder = Ladder::new(&levels, &after, &store.load(ID).ladder).unwrap();
        assert_eq!(ladder.practised(), (0, 1), "the step opened again first");
        for step in [0, 3, 4] {
            assert!(ladder.climbs()[0].passed(step), "{step} still passed");
            assert!(ladder.open(0, step), "{step}");
        }
        assert!(!ladder.open(0, 5), "what was not passed stays locked");
        climb(&mut ladder, &after);
        assert_eq!(ladder.practised(), (0, 2), "both hands are two now");
        climb(&mut ladder, &after);
        assert_eq!(ladder.practised(), (0, 5), "on past those passed");
    }

    #[test]
    fn a_piece_for_one_hand_never_says_both() {
        for (silent, hand) in [(Hand::Left, "right hand"), (Hand::Right, "left hand")] {
            let timeline = piece(8, |_, hand| hand == silent);
            for (passed, speed) in [(0, 50), (2, 50), (5, 75)] {
                let ladder = ladder(&timeline, &[("1-4", passed)]);
                assert_eq!(
                    ladder.sentence(&NONE),
                    format!("measures 1\u{2013}4, {hand}, {speed} %")
                );
            }
        }
    }

    #[test]
    fn the_steps_are_told_apart_in_words_and_counted_from_those_there_are() {
        let timeline = full(8);
        let ladder = ladder(&timeline, &[("1-4", 3), ("1-8", 4)]);
        let climb = &ladder.climbs()[0];
        let words: Vec<String> = (0..STEPS.len()).map(|s| climb.step_words(s)).collect();
        assert_eq!(
            words[..5],
            [
                "right hand, wait",
                "left hand, wait",
                "both hands, wait",
                "both hands, slow",
                "both hands, 60 %"
            ]
        );
        assert_eq!(climb.climbed(), (3, 8));
        assert_eq!(ladder.climbs()[2].climbed(), (1, 5), "joined");
    }

    #[test]
    fn progress_of_a_passage_that_is_no_more_is_not_looked_at() {
        let timeline = full(8);
        let ladder = ladder(&timeline, &[("1-5", 8), ("6-8", 3), ("", 2), ("5-8", 2)]);
        assert_eq!(ids(&ladder), ["1-4", "5-8", "1-8"]);
        assert_eq!(ladder.practised(), (0, 0));
        assert_eq!(
            ladder.climbs()[1].next(),
            Some(2),
            "kept for when he gets there"
        );
    }

    #[test]
    fn steps_there_are_not_are_not_looked_at() {
        let timeline = full(8);
        let mut passed = kept(&[("1-4", 8), ("1-8", 1)]);
        passed.insert("5-8".to_owned(), BTreeSet::from([0, 8, u32::MAX]));
        let ladder = Ladder::new(&passages::of_midi(&timeline), &timeline, &passed).unwrap();
        assert!(ladder.climbs()[0].learnt());
        assert_eq!(ladder.practised(), (1, 1));
        assert_eq!(
            ladder.climbs()[2].next(),
            Some(JOINED),
            "never before its first"
        );
    }

    #[test]
    fn the_sentence_on_opening_matches_the_stored_state() {
        const ID: &str = "0123456789abcdef01234567";
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(&home.path().join("state/gamme"));
        let timeline = full(16);
        let open = || {
            let levels = passages::of_midi(&timeline);
            Ladder::new(&levels, &timeline, &store.load(ID).ladder).unwrap()
        };
        for (id, passed, wanted) in [
            ("1-4", 1, "measures 1\u{2013}4, left hand, 50 %"),
            ("1-4", 8, "measures 5\u{2013}8, right hand, 50 %"),
            ("5-8", 8, "measures 9\u{2013}12, right hand, 50 %"),
            ("9-12", 5, "measures 9\u{2013}12, both hands, 75 %"),
            ("9-12", 8, "measures 13\u{2013}16, right hand, 50 %"),
            ("13-16", 8, "measures 1\u{2013}8, both hands, 50 %"),
            ("1-8", 8, "measures 9\u{2013}16, both hands, 50 %"),
            ("9-16", 8, "the whole piece, both hands, 50 %"),
            ("1-16", 8, "the whole piece, both hands, 100 %"),
        ] {
            for step in 0..passed {
                store.pass_step(ID, id, step).unwrap();
            }
            let ladder = open();
            assert_eq!(ladder.sentence(&NONE), wanted);
            assert_eq!(ladder.clean(), 0, "the count is not kept");
        }
        assert!(open().learnt());
    }

    #[test]
    fn a_passage_is_named_as_the_score_names_its_measures() {
        let timeline = full(9);
        let ladder = ladder(&timeline, &[]);
        // A pickup counted 0, and a last measure played again.
        let names = ["0", "1", "2", "3", "4", "5", "6", "7", "5"];
        assert_eq!(ids(&ladder), ["1-4", "5-9", "1-9"]);
        assert_eq!(ladder.name(0, &names), "measures 0\u{2013}3");
        assert_eq!(ladder.name(1, &names), "measures 4\u{2013}5 (2nd time)");
        assert_eq!(ladder.name(2, &names), "the whole piece");
        // A passage of one measure.
        let mut levels = passages::of_midi(&timeline);
        levels[0][0].measures = 0..1;
        let one = Ladder::new(&levels, &timeline, &BTreeMap::new()).unwrap();
        assert_eq!(one.name(0, &names), "measure 0");
    }
}
