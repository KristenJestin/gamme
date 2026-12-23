//! The guide (design §4.1): it leads the player up the practice ladder, and says where he is. It is on
//! screen as one line near the music; its steps open on demand, and a full pause comes between two of
//! them (`play_panels.rs` draws both, from what is said here).
//!
//! - It holds its [`Coach`] and passes on what comes of it: what to play, keep or pause is an
//!   [`Ask`], an event the play screen answers. The transport tells it what the judge said, at each
//!   tick ([`Rail::follow`]).
//! - **Looking around** changes nothing that is played: a part of the page of the steps shows its own.
//!   A step done is played again on a click, and takes nothing away; going on comes back to where the
//!   player stands.
//! - **Its words** are the redesign's: a measure is a bar, a passage a part, a clean run a time without
//!   a mistake.
//!
//! The ladder as a picture is the help's (`help.rs`).

use gpui_design_system::{Icon, Palette, Type as _, icon, space};
use gpui_kit::*;

use crate::coach::{Coach, Drive, Heard, Mode, Said};
use crate::instruction::bars;
use crate::judge::Judgement;
use crate::ladder::{CLEAN_RUNS, STEPS, usual_words};
use crate::play_panels::{Part, StepLine, Steps};
use crate::run_end::{capitalised, measure_name};
use crate::transport::Transport;

/// The width of the warm-up's column, and of the help's ladder.
pub const WIDTH: Pixels = px(268.);

/// A rung's height, and what is between two.
const RUNG: f32 = 26.;
const RUNG_GAP: f32 = 4.;

/// How far the rungs are from the posts.
const POST: f32 = 12.;

/// A cell's height in the map of the help.
const CELL: f32 = 12.;

/// What each step is called, and what it means.
const NAMES: [(&str, &str); STEPS.len()] = [
    ("Right hand", "Half speed. The music waits for you."),
    ("Left hand", "Half speed. The music waits for you."),
    ("Both hands", "Half speed. The music waits for you."),
    (
        "Both hands, in time",
        "Half speed. The music keeps going, even if you miss a note.",
    ),
    ("A little faster", "60 % of full speed"),
    ("Faster", "75 % of full speed"),
    ("Almost full speed", "90 % of full speed"),
    ("Full speed", "Without the falling notes"),
];

/// What the guide asks of the play screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Play this from its first measure, looped, with another judge.
    Drive(Drive),
    /// Play this once for the player to hear, before he plays it.
    Hear(Drive),
    /// A step was passed: the piece pauses until the player goes on.
    Pause,
    /// `step` of `passage` was passed for the first time: it is kept.
    Keep { passage: String, step: u32 },
    /// Play the whole piece, out of the guide.
    Whole,
    /// Out of the guide, paused, the player's own settings back.
    Leave,
}

/// A step just passed, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassedWords {
    /// "Right hand learned", "Bars 1 to 4 learned".
    pub title: String,
    /// "Bars 1 to 4, slowly."
    pub line: String,
    /// "Next: the left hand, same bars", and "Step 2 of 8"; none once the whole piece is learned.
    pub next: Option<(String, String)>,
    /// "Play the right hand again".
    pub again: String,
}

pub struct Rail {
    coach: Coach,
    /// What plays the piece, looked at a last time before what it plays is left.
    transport: Option<Entity<Transport>>,
    /// Each measure's name as the score prints it, in the order of play; empty when they are
    /// counted.
    names: Vec<SharedString>,
    /// The passage looked at, when it is not the one practised.
    looking: Option<usize>,
}

impl EventEmitter<Ask> for Rail {}

/// "the right hand", "both hands".
fn the(hands: &str) -> String {
    match hands {
        "both hands" => hands.to_owned(),
        hand => format!("the {hand}"),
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

impl Rail {
    pub fn new(coach: Coach, names: Vec<SharedString>) -> Self {
        Self {
            coach,
            transport: None,
            names,
            looking: None,
        }
    }

    pub fn coach(&self) -> &Coach {
        &self.coach
    }

    pub fn set_transport(&mut self, transport: Entity<Transport>) {
        self.transport = Some(transport);
    }

    /// Hears what the judge has to say since the last tick, before the step played is left: a run
    /// that ended counts.
    pub fn catch_up(&mut self, cx: &mut Context<Self>) {
        let playing = self.coach.mode() == Mode::Climbing;
        let Some(transport) = self.transport.clone().filter(|_| playing) else {
            return;
        };
        transport.update(cx, Transport::leave);
        let judged = transport.read(cx).judged();
        let heard = judged.map(|(run, said, over)| self.coach.follow(run, said, over));
        self.hear(heard.unwrap_or_default(), cx);
    }

    /// The passage practised, by its place in the ladder: "Measures 9–12".
    pub fn practised(&self) -> (usize, String) {
        let ladder = self.coach.ladder();
        let passage = ladder.practised().0;
        (passage, capitalised(&ladder.name(passage, &self.names)))
    }

    /// Whether it leads: once the player chose for himself, it does not.
    pub fn shown(&self) -> bool {
        self.coach.mode() != Mode::Free
    }

    /// What the judge said, all of its run (see [`Coach::follow`]).
    pub fn follow(
        &mut self,
        run: u64,
        judgements: &[Judgement],
        over: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        let heard = self.coach.follow(run, judgements, over);
        self.hear(heard, cx);
    }

    fn hear(&mut self, heard: Heard, cx: &mut Context<Self>) {
        if let Some((passage, step)) = heard.passed {
            cx.emit(Ask::Keep { passage, step });
        }
        if heard.pause {
            // What he passed is what is shown.
            self.looking = None;
            cx.emit(Ask::Pause);
        }
        if heard.changed {
            cx.notify();
        }
    }

    /// Whether the guide waits for the player to start or to go on.
    fn waits(&self) -> bool {
        let waits = self.coach.mode() == Mode::Opening || self.coach.ladder().waiting();
        self.shown() && waits
    }

    /// Whether what play gives next is the whole piece, out of the guide: every part is learnt.
    pub fn whole_next(&self) -> bool {
        let again = matches!(self.coach.said(), Some(Said::Passed { again: true, .. }));
        self.waits() && self.coach.ladder().learnt() && !again
    }

    /// What play does when it is asked for while the guide waits for the player: starts the step,
    /// goes on, or plays the whole piece once it is learnt. False when it waits for nothing.
    pub fn play(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.waits() {
            return false;
        }
        match self.whole_next() {
            true => self.whole(cx),
            false => self.go_on(cx),
        }
        true
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.looking = None;
        let drive = self.coach.go_on();
        cx.emit(Ask::Drive(drive));
        cx.notify();
    }

    /// Plays `step` of the part shown, when it is open.
    pub fn practise(&mut self, step: usize, cx: &mut Context<Self>) {
        let passage = self.passage();
        self.catch_up(cx);
        self.looking = None;
        if let Some(drive) = self.coach.practise(passage, step) {
            cx.emit(Ask::Drive(drive));
        }
        cx.notify();
    }

    /// The step just passed is played again.
    pub fn play_again(&mut self, cx: &mut Context<Self>) {
        self.looking = None;
        self.practise(self.coach.ladder().practised().1, cx);
    }

    /// The step practised is played for the player to hear, once. Its count stays.
    pub fn hear_first(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        // What just ended may have passed it.
        if self.coach.ladder().waiting() {
            return;
        }
        self.looking = None;
        let drive = self.coach.same_again();
        cx.emit(Ask::Hear(drive));
        cx.notify();
    }

    fn whole(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.looking = None;
        self.coach.leave();
        cx.emit(Ask::Whole);
        cx.notify();
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.looking = None;
        self.coach.leave();
        cx.emit(Ask::Leave);
        cx.notify();
    }

    /// Back in the guide, where the player stands; nothing is played yet.
    pub fn come_back(&mut self, cx: &mut Context<Self>) {
        self.looking = None;
        self.coach.come_back();
        cx.emit(Ask::Pause);
        cx.notify();
    }

    /// The passage shown: the one looked at, else the one practised.
    fn passage(&self) -> usize {
        self.looking.unwrap_or(self.coach.ladder().practised().0)
    }

    /// The page of the steps shows those of `passage`; none, of the one practised.
    pub fn look(&mut self, passage: Option<usize>, cx: &mut Context<Self>) {
        let practised = self.coach.ladder().practised().0;
        self.looking = passage.filter(|&passage| passage != practised);
        cx.notify();
    }

    /// "bars 9 to 12", "the whole piece".
    fn bars(&self, passage: usize) -> String {
        let climbs = self.coach.ladder().climbs();
        if passage + 1 == climbs.len() && climbs.len() > 1 {
            return "the whole piece".to_owned();
        }
        let measures = &climbs[passage].measures;
        let name = |measure| measure_name(measure, &self.names);
        let last = measures.end.saturating_sub(1);
        bars(&name(measures.start), &name(last), measures.len())
    }

    /// The measure the part practised starts with, by its place in the order of play.
    pub fn start(&self) -> usize {
        let ladder = self.coach.ladder();
        ladder.climbs()[ladder.practised().0].measures.start
    }

    /// The bar the part practised starts at.
    pub fn first_bar(&self) -> String {
        measure_name(self.start(), &self.names)
    }

    /// "Missed note in bar 3", when the last thing said is a mistake.
    pub fn fault(&self) -> Option<String> {
        use crate::judge::Grade;
        let Some(Said::Fault { grade, measure }) = self.coach.said() else {
            return None;
        };
        let what = match grade {
            Grade::Wrong => "A wrong key",
            Grade::Late => "A late note",
            _ => "A missed note",
        };
        let bar = measure_name(measure as usize, &self.names);
        Some(format!("{what} in bar {bar}"))
    }

    /// What a passage has come to, in a few words.
    fn state(&self, passage: usize) -> String {
        let ladder = self.coach.ladder();
        let climb = &ladder.climbs()[passage];
        let (standing, _) = ladder.standing();
        let (passed, all) = climb.climbed();
        match () {
            () if climb.learnt() => "Learned".to_owned(),
            () if passage == standing => "You are here".to_owned(),
            () if passed > 0 => format!("{passed} of {all} steps"),
            () if passage == standing + 1 => "Next".to_owned(),
            () => "Later".to_owned(),
        }
    }

    /// The page of the steps: the parts of the piece, and the steps of the one shown.
    pub fn steps(&self) -> Steps {
        let ladder = self.coach.ladder();
        let shown = self.passage();
        let climb = &ladder.climbs()[shown];
        let parts = (0..ladder.climbs().len()).map(|passage| Part {
            words: capitalised(&self.bars(passage)).into(),
            state: self.state(passage).into(),
            shown: passage == shown,
        });
        let steps = NAMES.iter().enumerate().map(|(step, &(words, means))| {
            let now = ladder.practised() == (shown, step);
            let means = match () {
                () if now && ladder.clean() > 0 => format!(
                    "Now. {} of {CLEAN_RUNS} times without a mistake.",
                    ladder.clean()
                ),
                () if now => format!("Now. {means}"),
                () if !climb.has(step) => "Not needed for these bars.".to_owned(),
                () => means.to_owned(),
            };
            StepLine {
                words,
                means: means.into(),
                now,
                done: climb.passed(step),
                open: !now && ladder.open(shown, step),
            }
        });
        Steps {
            parts: parts.collect(),
            steps: steps.collect(),
        }
    }

    /// The step just passed, while the guide waits for the player to go on.
    pub fn passed(&self) -> Option<PassedWords> {
        let ladder = self.coach.ladder();
        let Some(Said::Passed { again, learnt }) = self.coach.said() else {
            return None;
        };
        if !self.shown() || !ladder.waiting() {
            return None;
        }
        let (passage, step) = ladder.practised();
        let hands = ladder.climbs()[passage].hands(step);
        let title = match (again, learnt) {
            (true, _) => format!("{} played again", capitalised(hands)),
            (_, true) => format!("{} learned", capitalised(&self.bars(passage))),
            _ => format!("{} learned", capitalised(hands)),
        };
        let next = (!ladder.learnt() || again).then(|| {
            let (to, at) = ladder.standing();
            let lead = if again { "Back to" } else { "Next:" };
            let hands = the(ladder.climbs()[to].hands(at));
            let how = match STEPS[at].wait {
                true => String::new(),
                false => format!(", {}", how(at)),
            };
            let bars = match to == passage {
                true => "same bars".to_owned(),
                false => self.bars(to),
            };
            (
                format!("{lead} {hands}{how}, {bars}"),
                format!("Step {} of {}", at + 1, STEPS.len()),
            )
        });
        Some(PassedWords {
            title,
            line: format!("{}, {}.", capitalised(&self.bars(passage)), how(step)),
            next,
            again: format!("Play {} again", the(hands)),
        })
    }
}

/// The two posts of the ladder, at the sides of what holds its rungs.
fn posts(p: &Palette) -> [Div; 2] {
    let post = || div().absolute().top_0().bottom_0().w(px(2.)).bg(p.line2);
    [post().left_0(), post().right_0()]
}

/// A rung as it is drawn, `words` its step's: `now` where the player is, `passed` with its mark.
fn rung(
    id: ElementId,
    step: usize,
    words: &str,
    (now, passed): (bool, bool),
    p: &Palette,
) -> Stateful<Div> {
    let (side, ink) = match () {
        () if now => (p.acc, p.on_acc),
        () if passed => (p.line2, p.text),
        () => (p.line2, p.mute),
    };
    let tick = || {
        div()
            .absolute()
            .top(px(RUNG / 2. - 1.))
            .w(px(POST))
            .h(px(2.))
            .bg(side)
    };
    let mark = div()
        .flex_none()
        .w(px(14.))
        .children((passed && !now).then(|| {
            icon(Icon::Check)
                .size(px(14.))
                .text_color(p.ok)
                .into_any_element()
        }));
    let rung = div()
        .id(id)
        .relative()
        .flex_none()
        .h(px(RUNG))
        .px(space::SM)
        .flex()
        .items_center()
        .gap(space::SM)
        .rounded(px(7.))
        .border_1()
        .border_color(transparent_black())
        .ui_text()
        .whitespace_nowrap()
        .text_color(ink)
        .child(tick().left(px(-POST - 1.)))
        .child(tick().right(px(-POST - 1.)))
        .child(mark)
        .child(format!("{}  {}", step + 1, capitalised(words)));
    match now {
        true => rung.bg(p.acc),
        false => rung,
    }
}

/// A cell of the map, `share` of it filled with `ink`.
pub fn cell(share: f32, ink: Hsla, p: &Palette) -> Div {
    div()
        .h(px(CELL))
        .min_w_0()
        .rounded(px(3.))
        .border_1()
        .border_color(p.line2)
        .bg(p.line2)
        .child(div().h_full().w(relative(share)).rounded(px(2.)).bg(ink))
}

/// The ladder as a picture, for the help (`help.rs`): the steps before `at` passed, `at` the one
/// played.
pub fn picture(at: usize, p: &Palette) -> Div {
    let [left, right] = posts(p);
    let rungs = (0..STEPS.len()).rev().map(|step| {
        let id = ElementId::Name(format!("ladder-picture-{}", step + 1).into());
        rung(id, step, &usual_words(step), (step == at, step < at), p).test_support()
    });
    div()
        .relative()
        .w(WIDTH - space::LG * 2.)
        .flex()
        .flex_col()
        .gap(px(RUNG_GAP))
        .py(px(RUNG_GAP))
        .px(px(POST))
        .child(left)
        .child(right)
        .children(rungs)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, Context, Entity, TestAppContext};

    use super::{Ask, Rail};
    use crate::coach::{Coach, Drive, Mode};
    use crate::judge::{Grade, Judgement};
    use crate::ladder::{Ladder, STEPS};
    use crate::passages;
    use crate::timeline::{Hand, Note, Timeline};

    /// A note of each hand in each measure of 2 s.
    fn timeline(measures: u32) -> Timeline {
        let notes = (0..measures)
            .flat_map(|measure| [(Hand::Right, 72), (Hand::Left, 48)].map(|hand| (measure, hand)))
            .map(|(measure, (hand, key))| Note {
                key,
                velocity: 80,
                on_ms: f64::from(measure) * 2000.,
                off_ms: f64::from(measure) * 2000. + 500.,
                hand,
                part: 0,
                measure,
                element: None,
            })
            .collect();
        let starts = (0..measures).map(|m| f64::from(m) * 2000.).collect();
        Timeline::new(notes, starts, f64::from(measures) * 2000.)
    }

    /// The guide of a piece of 8 measures, and what it asked since it was last looked at.
    struct Led<'a> {
        rail: Entity<Rail>,
        asks: Rc<RefCell<Vec<Ask>>>,
        cx: &'a mut TestAppContext,
    }

    /// The first steps of each passage passed as `passed` says.
    fn led<'a>(cx: &'a mut TestAppContext, passed: &[(&str, u32)]) -> Led<'a> {
        let timeline = timeline(8);
        let passed: BTreeMap<String, BTreeSet<u32>> = passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect();
        let ladder = Ladder::new(&passages::of_midi(&timeline), &timeline, &passed).unwrap();
        let rail = cx.new(|_| Rail::new(Coach::new(ladder), Vec::new()));
        let asks = Rc::new(RefCell::new(Vec::new()));
        let heard = asks.clone();
        cx.update(|cx| {
            cx.subscribe(&rail, move |_, ask: &Ask, _| {
                heard.borrow_mut().push(ask.clone());
            })
            .detach();
        });
        Led { rail, asks, cx }
    }

    impl Led<'_> {
        fn does<R>(&mut self, what: impl FnOnce(&mut Rail, &mut Context<Rail>) -> R) -> R {
            let done = self.rail.update(self.cx, what);
            self.cx.run_until_parked();
            done
        }

        fn asked(&self) -> Vec<Ask> {
            self.asks.take()
        }

        /// The judge's run so far: `runs` passes over the passage, each of its notes good, then a
        /// wrong key when `wrong`.
        fn judged(&mut self, runs: u32, wrong: bool) {
            self.does(|rail, cx| {
                let (passage, step) = rail.coach().ladder().practised();
                let measures = rail.coach().ladder().climbs()[passage].measures.clone();
                let hands = if step < 2 { 1 } else { 2 };
                let judgement = |grade, note, pass| Judgement {
                    grade,
                    key: 60,
                    note,
                    measure: measures.start as u32,
                    pass,
                    offset_ms: None,
                    timed: true,
                    speed: 1.,
                    at_ms: 0.,
                };
                let mut said: Vec<Judgement> = Vec::new();
                for pass in 0..runs {
                    let notes = 0..measures.len() * hands;
                    said.extend(notes.map(|note| judgement(Grade::Good, Some(note), pass)));
                }
                if wrong {
                    said.push(judgement(Grade::Wrong, None, runs));
                }
                rail.follow(0, &said, runs.checked_sub(1), cx);
            });
        }

        /// One pass after the other, as the ticks tell them.
        fn runs(&mut self, runs: u32) {
            for run in 1..=runs {
                self.judged(run, false);
            }
        }
    }

    fn drive(measures: std::ops::Range<usize>, step: usize) -> Drive {
        Drive {
            measures,
            step: STEPS[step],
        }
    }

    #[gpui_kit::test]
    fn a_piece_opens_where_he_stands_and_play_starts_there(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 8), ("5-8", 5)]);
        assert!(led.asked().is_empty(), "nothing plays by itself");
        assert!(led.does(|rail, cx| rail.play(cx)));
        assert_eq!(led.asked(), [Ask::Drive(drive(4..8, 5))]);
        assert!(
            !led.does(|rail, cx| rail.play(cx)),
            "play is the transport's"
        );
        assert_eq!(led.does(|rail, _| rail.first_bar()), "5");
    }

    #[gpui_kit::test]
    fn a_piece_learnt_is_played_whole(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 8), ("5-8", 8), ("1-8", 8)]);
        assert!(led.does(|rail, cx| rail.play(cx)));
        assert_eq!(led.asked(), [Ask::Whole]);
        assert!(!led.does(|rail, _| rail.shown()));
        // Back: where he stands, nothing played.
        led.does(|rail, cx| rail.come_back(cx));
        assert_eq!(led.asked(), [Ask::Pause]);
    }

    #[gpui_kit::test]
    fn a_mistake_starts_the_count_again_and_is_said(cx: &mut TestAppContext) {
        let mut led = led(cx, &[]);
        led.does(|rail, cx| rail.play(cx));
        led.runs(2);
        assert_eq!(led.does(|rail, _| rail.coach().ladder().clean()), 2);
        assert_eq!(led.does(|rail, _| rail.fault()), None);
        let means = led.does(|rail, _| rail.steps().steps[0].means.clone());
        assert_eq!(means, "Now. 2 of 3 times without a mistake.");
        led.judged(2, true);
        assert_eq!(led.does(|rail, _| rail.coach().ladder().clean()), 0);
        let said = led.does(|rail, _| rail.fault());
        assert_eq!(said.as_deref(), Some("A wrong key in bar 1"));
    }

    #[gpui_kit::test]
    fn a_step_passed_is_kept_and_pauses_until_he_goes_on(cx: &mut TestAppContext) {
        let mut led = led(cx, &[]);
        led.does(|rail, cx| rail.play(cx));
        led.asked();
        assert_eq!(led.does(|rail, _| rail.passed()), None);
        led.runs(3);
        let kept = Ask::Keep {
            passage: "1-4".to_owned(),
            step: 0,
        };
        assert_eq!(led.asked(), [kept, Ask::Pause]);
        let said = led.does(|rail, _| rail.passed()).unwrap();
        assert_eq!(said.title, "Right hand learned");
        assert_eq!(said.line, "Bars 1 to 4, slowly.");
        let next = ("Next: the left hand, same bars", "Step 2 of 8");
        assert_eq!(said.next, Some((next.0.to_owned(), next.1.to_owned())));
        assert_eq!(said.again, "Play the right hand again");
        led.does(|rail, cx| rail.play(cx));
        assert_eq!(led.asked(), [Ask::Drive(drive(0..4, 1))]);
        assert_eq!(led.does(|rail, _| rail.passed()), None);
    }

    #[gpui_kit::test]
    fn a_step_passed_is_played_again_and_takes_nothing_away(cx: &mut TestAppContext) {
        let mut led = led(cx, &[]);
        led.does(|rail, cx| rail.play(cx));
        led.runs(3);
        led.asked();
        led.does(|rail, cx| rail.play_again(cx));
        assert_eq!(led.asked(), [Ask::Drive(drive(0..4, 0))]);
        led.runs(3);
        assert_eq!(led.asked(), [Ask::Pause], "not kept again");
        let said = led.does(|rail, _| rail.passed()).unwrap();
        assert_eq!(said.title, "Right hand played again");
        assert_eq!(said.next.unwrap().0, "Back to the left hand, same bars");
    }

    #[gpui_kit::test]
    fn a_part_learned_leads_to_the_next_and_the_last_to_the_whole_piece(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 7), ("5-8", 8), ("1-8", 7)]);
        led.does(|rail, cx| rail.play(cx));
        led.runs(3);
        let said = led.does(|rail, _| rail.passed()).unwrap();
        assert_eq!(said.title, "Bars 1 to 4 learned");
        let next = said.next.unwrap();
        assert_eq!(next.0, "Next: both hands, at full speed, the whole piece");
        led.asked();
        led.does(|rail, cx| rail.play(cx));
        assert_eq!(led.asked(), [Ask::Drive(drive(0..8, 7))]);
        led.runs(3);
        assert_eq!(led.does(|rail, _| rail.passed()).unwrap().next, None);
        led.asked();
        led.does(|rail, cx| rail.play(cx));
        assert_eq!(led.asked(), [Ask::Whole]);
    }

    #[gpui_kit::test]
    fn the_steps_done_are_open_and_those_to_come_are_not(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 5)]);
        led.does(|rail, cx| rail.play(cx));
        led.asked();
        let steps = led.does(|rail, _| rail.steps()).steps;
        let open: Vec<bool> = steps.iter().map(|step| step.open).collect();
        assert_eq!(open, [true, true, true, true, true, false, false, false]);
        assert!(steps[5].now && steps[4].done);
        led.does(|rail, cx| rail.practise(6, cx));
        assert!(led.asked().is_empty(), "to come");
        led.does(|rail, cx| rail.practise(1, cx));
        assert_eq!(led.asked(), [Ask::Drive(drive(0..4, 1))]);
        assert!(
            led.does(|rail, _| rail.steps()).steps[5].open,
            "the way back"
        );
    }

    #[gpui_kit::test]
    fn each_part_says_what_it_has_come_to_and_looking_plays_nothing(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 8), ("5-8", 5)]);
        let parts = led.does(|rail, _| rail.steps()).parts;
        let said: Vec<(&str, &str, bool)> = parts
            .iter()
            .map(|part| (part.words.as_ref(), part.state.as_ref(), part.shown))
            .collect();
        let parts = [
            ("Bars 1 to 4", "Learned", false),
            ("Bars 5 to 8", "You are here", true),
            ("The whole piece", "Next", false),
        ];
        assert_eq!(said, parts);
        led.does(|rail, cx| rail.look(Some(2), cx));
        let whole = led.does(|rail, _| rail.steps());
        assert!(whole.parts[2].shown);
        assert_eq!(whole.steps[0].means, "Not needed for these bars.");
        led.does(|rail, cx| rail.look(None, cx));
        assert!(led.does(|rail, _| rail.steps()).parts[1].shown);
        assert!(led.asked().is_empty(), "looking plays nothing");
    }

    #[gpui_kit::test]
    fn a_step_is_heard_first_and_its_count_stays(cx: &mut TestAppContext) {
        let mut led = led(cx, &[]);
        led.does(|rail, cx| rail.play(cx));
        led.runs(1);
        led.asked();
        led.does(|rail, cx| rail.hear_first(cx));
        assert_eq!(led.asked(), [Ask::Hear(drive(0..4, 0))]);
        assert_eq!(led.does(|rail, _| rail.coach().ladder().clean()), 1);
    }

    #[gpui_kit::test]
    fn out_of_the_guide_what_is_judged_is_not_its_own(cx: &mut TestAppContext) {
        let mut led = led(cx, &[("1-4", 5)]);
        led.does(|rail, cx| rail.play(cx));
        led.asked();
        led.does(|rail, cx| rail.leave(cx));
        assert_eq!(led.asked(), [Ask::Leave]);
        assert_eq!(led.does(|rail, _| rail.coach().mode()), Mode::Free);
        led.judged(1, false);
        assert!(led.asked().is_empty());
    }
}
