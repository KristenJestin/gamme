//! The rail (design §4.1): the practice ladder, always in view beside the piece. The passage and
//! its eight steps, the three clean runs, the map of the passages, and the way out.
//!
//! - It shows its [`Coach`] and passes on what comes of it: what to play, keep or pause is an
//!   [`Ask`], an event the play screen answers. The transport tells it what the judge said, at each
//!   tick ([`Rail::follow`]).
//! - **Looking around** changes nothing that is played: a passage of the map shows its steps, a
//!   step passed asks before it is practised again. Going on comes back to what is practised.
//! - **The warm-up** on the notes of the passage practised (`warm_up.rs`) is offered where there is
//!   a score to read; it needs a keyboard. It is the play screen's: the rail waits as it was.
//! - **The look**: it is read and set, so its texts and controls are the kit's; only the three
//!   boxes and the words of a step passed, which are won, are in the game's pixel art (`pixel.rs`).
//! - **On a low window** only the steps scroll, to the one that counts: the passage stays above
//!   them; the three runs, what to do next, the map and the way out under them.
//! - **On a long piece** the map's cells are too narrow to click: two buttons go from one passage to
//!   the next.
//!
//! The rungs and the map's cells are not in the kit yet: they are waiting here to be.

use gpui_design_system::{
    Button, Icon, Palette, Type as _, hoverable, icon, palette, space, tipped,
};
use gpui_kit::*;

use crate::coach::{Coach, Drive, Heard, Mode, Said};
use crate::icons;
use crate::judge::Judgement;
use crate::ladder::{CLEAN_RUNS, Climb, STEPS, usual_words};
use crate::pixel::{self, RunBox};
use crate::run_end::capitalised;
use crate::transport::Transport;

/// The rail's width: the three boxes, and the longest step.
pub const WIDTH: Pixels = px(268.);

/// A rung's height, and what is between two.
const RUNG: f32 = 26.;
const RUNG_GAP: f32 = 4.;

/// How far the rungs are from the posts.
const POST: f32 = 12.;

/// A cell's height in the map.
const CELL: f32 = 12.;

/// The most passages of a row of the map whose cells are wide enough to click.
const CLICKABLE: usize = 14;

/// What the rail asks of the play screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Play this from its first measure, looped, with another judge.
    Drive(Drive),
    /// A step was passed: the piece pauses until the player goes on.
    Pause,
    /// `step` of `passage` was passed for the first time: it is kept.
    Keep { passage: String, step: u32 },
    /// Play the whole piece, out of the ladder.
    Whole,
    /// Out of the ladder, paused, the player's own settings back.
    Leave,
    /// Warm up on the notes of the passage practised.
    WarmUp,
}

pub struct Rail {
    coach: Coach,
    /// What plays the piece, looked at a last time before what it plays is left.
    transport: Option<Entity<Transport>>,
    /// Each measure's name as the score prints it, in the order of play; empty when they are
    /// counted.
    names: Vec<SharedString>,
    /// Whether the piece has a score: without one its falling notes never fade.
    engraved: bool,
    /// How high the window must be for the falling notes to show under the score; none in the views
    /// that do not have both.
    notes_from: Option<Pixels>,
    /// Whether a keyboard is there for the warm-up; none when the passage practised has no note to
    /// read.
    warm_up: Option<bool>,
    /// The passage looked at, when it is not the one practised.
    looking: Option<usize>,
    /// The step chosen in the passage shown, before it is practised.
    picked: Option<usize>,
    /// Where the steps are scrolled to, on a low window.
    scroll: ScrollHandle,
    /// What the steps were last scrolled for.
    scrolled: Option<InView>,
}

/// What says which step must be in view, and how much room the steps have: they are scrolled
/// again when it changes, and left where the player scrolls them until then.
#[derive(Clone, Copy, PartialEq)]
struct InView {
    passage: usize,
    step: usize,
    /// The window's height, and the steps' own as they were last laid out.
    height: Pixels,
    room: Pixels,
    opening: bool,
    waiting: bool,
}

impl EventEmitter<Ask> for Rail {}

impl Rail {
    pub fn new(coach: Coach, names: Vec<SharedString>, engraved: bool) -> Self {
        Self {
            coach,
            transport: None,
            names,
            engraved,
            notes_from: None,
            warm_up: None,
            looking: None,
            picked: None,
            scroll: ScrollHandle::new(),
            scrolled: None,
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

    /// The falling notes show under the score in a window at least `from` high; none: not in the view
    /// chosen.
    pub fn set_notes_from(&mut self, from: Option<Pixels>, cx: &mut Context<Self>) {
        if self.notes_from != from {
            self.notes_from = from;
            cx.notify();
        }
    }

    /// Whether the warm-up is offered, and can be had ([`Rail::warm_up`]).
    pub fn set_warm_up(&mut self, warm_up: Option<bool>, cx: &mut Context<Self>) {
        if self.warm_up != warm_up {
            self.warm_up = warm_up;
            cx.notify();
        }
    }

    /// The passage practised, by its place in the ladder: "Measures 9–12".
    pub fn practised(&self) -> (usize, String) {
        let passage = self.coach.ladder().practised().0;
        (passage, self.title(passage))
    }

    /// Whether it is on screen: out of the ladder, it is not.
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
            self.look_away();
            cx.emit(Ask::Pause);
        }
        if heard.changed {
            cx.notify();
        }
    }

    /// What play does when it is asked for while the rail waits for the player: starts the step,
    /// goes on, or plays the whole piece once it is learnt. False when the rail waits for nothing.
    pub fn play(&mut self, cx: &mut Context<Self>) -> bool {
        let waits = self.coach.mode() == Mode::Opening || self.coach.ladder().waiting();
        if !self.shown() || !waits {
            return false;
        }
        let again = matches!(self.coach.said(), Some(Said::Passed { again: true, .. }));
        match self.coach.ladder().learnt() && !again {
            true => self.whole(cx),
            false => self.go_on(cx),
        }
        true
    }

    fn look_away(&mut self) {
        self.looking = None;
        self.picked = None;
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.look_away();
        let drive = self.coach.go_on();
        cx.emit(Ask::Drive(drive));
        cx.notify();
    }

    fn practise(&mut self, passage: usize, step: usize, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.look_away();
        if let Some(drive) = self.coach.practise(passage, step) {
            cx.emit(Ask::Drive(drive));
        }
        cx.notify();
    }

    fn whole(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.look_away();
        self.coach.leave();
        cx.emit(Ask::Whole);
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.catch_up(cx);
        self.look_away();
        self.coach.leave();
        cx.emit(Ask::Leave);
        cx.notify();
    }

    /// Back in the ladder, where the player stands; nothing is played yet.
    pub fn come_back(&mut self, cx: &mut Context<Self>) {
        self.look_away();
        self.coach.come_back();
        cx.emit(Ask::Pause);
        cx.notify();
    }

    /// The passage shown: the one looked at, else the one practised.
    fn passage(&self) -> usize {
        self.looking.unwrap_or(self.coach.ladder().practised().0)
    }

    fn look(&mut self, passage: usize, cx: &mut Context<Self>) {
        let practised = self.coach.ladder().practised().0;
        self.looking = (passage != practised).then_some(passage);
        self.picked = None;
        cx.notify();
    }

    fn pick(&mut self, step: usize, cx: &mut Context<Self>) {
        let here = (self.passage(), step) == self.coach.ladder().practised();
        self.picked = (!here).then_some(step);
        cx.notify();
    }

    /// "Measures 9–12".
    fn title(&self, passage: usize) -> String {
        capitalised(&self.coach.ladder().name(passage, &self.names))
    }

    /// What a passage has come to, in a few words.
    fn state(&self, passage: usize) -> String {
        let ladder = self.coach.ladder();
        let climb = &ladder.climbs()[passage];
        let (passed, all) = climb.climbed();
        match () {
            () if climb.learnt() => "learnt".to_owned(),
            () if passed == 0 && passage > ladder.standing().0 => "comes later".to_owned(),
            () => format!("{passed} of {all} steps passed"),
        }
    }

    /// The title and the line under it (over it as the piece opens).
    fn head(&self, p: &Palette) -> Div {
        let ladder = self.coach.ladder();
        let shown = self.passage();
        let line = |id: &'static str, text: String| said(id, text, p.mute);
        let head = div().flex().flex_col().flex_none();
        if self.coach.mode() == Mode::Opening && self.looking.is_none() {
            let passed = |climb: &Climb| (0..STEPS.len()).any(|step| climb.passed(step));
            let new = !ladder.climbs().iter().any(passed);
            let over = match ladder.learnt() {
                true => "Every passage is learnt",
                false if new => "A new piece. You start at",
                false => "You are at",
            };
            let sentence = capitalised(&ladder.sentence(&self.names));
            return head
                .child(line("rail-over", over.to_owned()))
                .child(titled(sentence, p.text));
        }
        let (_, step) = ladder.practised();
        let under = match self.looking {
            Some(passage) => capitalised(&self.state(passage)),
            None if self.coach.mode() == Mode::Climbing => {
                let again = match self.coach.at_standing() || ladder.waiting() {
                    true => "",
                    false => ", again",
                };
                format!("Step {} of {}{again}", step + 1, STEPS.len())
            }
            None => String::new(),
        };
        head.child(titled(self.title(shown), p.text))
            .child(line("rail-under", under))
    }

    /// The rail has another height, the window the same: the step that counts is brought into view
    /// again.
    pub fn reveal(&mut self, cx: &mut Context<Self>) {
        self.scrolled = None;
        cx.notify();
    }

    /// Scrolls the steps to the one that counts: the one picked, the one practised, else where he
    /// stands in the passage looked at.
    fn keep_in_view(&mut self, window: &mut Window) {
        let ladder = self.coach.ladder();
        let passage = self.passage();
        let step = match (self.picked, self.looking) {
            (Some(step), _) => step,
            (None, None) => ladder.practised().1,
            (None, Some(_)) if ladder.standing().0 == passage => ladder.standing().1,
            (None, Some(_)) => 0,
        };
        let now = InView {
            passage,
            step,
            height: window.viewport_size().height,
            room: self.scroll.bounds().size.height,
            opening: self.coach.mode() == Mode::Opening,
            waiting: ladder.waiting(),
        };
        if self.scrolled != Some(now) {
            self.scrolled = Some(now);
            // The last step is the first of the list.
            self.scroll.scroll_to_item(STEPS.len() - 1 - step);
            // It scrolls by the room of the frame before: once more, with this frame's.
            window.request_animation_frame();
        }
    }

    /// The steps of the passage shown between two posts, the first at the bottom.
    fn ladder(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let shown = self.passage();
        let [left, right] = posts(p);
        let rungs: Vec<AnyElement> = (0..STEPS.len())
            .rev()
            .map(|step| self.rung(shown, step, p, cx))
            .collect();
        div()
            .relative()
            .flex_initial()
            .min_h(px(RUNG + 2. * RUNG_GAP))
            .flex()
            .flex_col()
            .child(left)
            .child(right)
            .child(
                div()
                    .id("rail-steps")
                    .flex_initial()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(RUNG_GAP))
                    .py(px(RUNG_GAP))
                    .px(px(POST))
                    .children(rungs)
                    .test_support(),
            )
    }

    fn rung(&self, passage: usize, step: usize, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let ladder = self.coach.ladder();
        let climb: &Climb = &ladder.climbs()[passage];
        let (open, passed) = (ladder.open(passage, step), climb.passed(step));
        // Where he is: the step practised, or where he stands in a passage looked at.
        let now = match self.looking {
            None => ladder.practised().1 == step,
            Some(_) => ladder.standing() == (passage, step) && !ladder.learnt(),
        };
        let picked = self.picked == Some(step);
        let words = climb.step_words(step);
        let state = match () {
            () if now => ", here",
            () if passed => ", passed",
            () if !climb.has(step) => ", not needed",
            () => ", locked",
        };
        let ink = match () {
            () if now => p.on_acc,
            () if passed => p.text,
            () if climb.has(step) => p.mute,
            () => p.faint,
        };
        let label = format!("Step {}: {words}{state}", step + 1);
        let hover = p.hover;
        let id = ElementId::Name(format!("rail-step-{}", step + 1).into());
        let rung = rung(id, step, &words, (now, passed), p)
            .aria_label(SharedString::from(label))
            .border_color(if picked { p.run } else { transparent_black() })
            .text_color(ink);
        if !open {
            return rung.test_support().into_any_element();
        }
        let rung = rung
            .cursor_pointer()
            .on_click(cx.listener(move |rail, _, _, cx| rail.pick(step, cx)));
        hoverable(rung, move |rung, t| match now {
            true => rung,
            false => rung.bg(hover.opacity(t)),
        })
        .into_any_element()
    }

    /// The three boxes of the clean runs in a row.
    fn boxes(&self, cx: &App) -> impl IntoElement {
        let (clean, lost) = (self.coach.ladder().clean(), self.coach.lost());
        div()
            .id("rail-boxes")
            .aria_label(SharedString::from(format!(
                "{clean} of {CLEAN_RUNS} clean runs in a row"
            )))
            .flex_none()
            .flex()
            .gap(space::SM)
            .children((0..CLEAN_RUNS).map(|at| {
                let state = match () {
                    () if at < clean => RunBox::Clean,
                    () if at < lost => RunBox::Lost,
                    () => RunBox::Empty,
                };
                pixel::run_box(state, cx)
            }))
            .test_support()
    }

    /// Under the ladder: the runs and what came last, or the question of what is looked at.
    fn below(&self, p: &Palette, window: &Window, cx: &mut Context<Self>) -> Div {
        let ladder = self.coach.ladder();
        let shown = self.passage();
        let below = div().flex_none().flex().flex_col().gap(space::SM);
        let mute = |id: &'static str, text: String| said(id, text, p.mute);
        let go_on = |label: String| {
            Button::primary("rail-go-on", label)
                .leading(Icon::Play)
                .full_width()
                .on_click(cx.listener(|rail, _, _, cx| rail.go_on(cx)))
        };
        let whole = |button: Button| {
            button
                .full_width()
                .on_click(cx.listener(|rail, _, _, cx| rail.whole(cx)))
        };
        // The last step had none: once the piece is learnt, playing it whole shows them all. Said
        // only where they are under the score: alone they never faded, and the score has none.
        let height = window.viewport_size().height;
        let under_the_score = self.notes_from.is_some_and(|from| height >= from);
        let notes_back = || {
            let text = "The falling notes come back whole; the Score view plays without them.";
            (self.engraved && under_the_score).then(|| mute("rail-notes-back", text.to_owned()))
        };
        let look_away = |label: String| {
            Button::secondary("rail-look-away", label)
                .full_width()
                .on_click(cx.listener(|rail, _, _, cx| {
                    rail.look_away();
                    cx.notify();
                }))
        };
        if let Some(step) = self.picked {
            if (shown, step) == ladder.standing() && !ladder.learnt() {
                return below
                    .child(mute("rail-said", "This is where you are.".to_owned()))
                    .child(go_on("Go on".to_owned()))
                    .child(look_away("Cancel".to_owned()));
            }
            let practise = Button::primary("rail-practise", format!("Practise step {}", step + 1))
                .leading(icons::REPEAT)
                .full_width()
                .on_click(cx.listener(move |rail, _, _, cx| rail.practise(shown, step, cx)));
            return below
                .child(mute(
                    "rail-said",
                    format!(
                        "Practise step {} again? What you passed stays passed.",
                        step + 1
                    ),
                ))
                .child(practise)
                .child(look_away("Cancel".to_owned()));
        }
        if self.looking.is_some() {
            let text = match ladder.climbs()[shown].climbed().0 {
                0 if shown > ladder.standing().0 => "The passages before it come first.",
                _ => "Choose a step to practise it again.",
            };
            let back = ladder.name(ladder.practised().0, &self.names);
            return below
                .child(mute("rail-said", text.to_owned()))
                .child(look_away(format!("Back to {back}")));
        }
        let warm_up = || {
            self.warm_up.map(|keyboard| {
                Button::secondary("rail-warm-up", "Warm up on its notes")
                    .leading(icons::KEYBOARD)
                    .full_width()
                    .disabled(!keyboard)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Ask::WarmUp)))
            })
        };
        if self.coach.mode() == Mode::Opening {
            let label = "Play the whole piece";
            return match ladder.learnt() {
                true => below
                    .children(notes_back())
                    .child(whole(
                        Button::primary("rail-whole", label).leading(Icon::Play),
                    ))
                    .children(warm_up()),
                false => below
                    .child(mute(
                        "rail-said",
                        "Three clean runs in a row pass a step.".to_owned(),
                    ))
                    .child(go_on("Start here".to_owned()))
                    .children(warm_up())
                    .child(whole(Button::secondary("rail-whole", label))),
            };
        }
        let below = below.child(self.boxes(cx));
        if let Some(passed @ Said::Passed { again, learnt }) = self.coach.said() {
            let words = passed.words(&self.names);
            let won = div()
                .id("rail-won")
                .aria_label(SharedString::from(words.clone()))
                .child(pixel::figure(&words, p.ok))
                .test_support();
            let below = below.child(won);
            if ladder.learnt() && !again {
                return below
                    .child(mute("rail-said", "You know the whole piece.".to_owned()))
                    .children(notes_back())
                    .child(whole(
                        Button::primary("rail-whole", "Play the whole piece").leading(Icon::Play),
                    ));
            }
            let (passage, step) = ladder.standing();
            let next = match passage == shown {
                true => ladder.climbs()[passage].step_words(step),
                false => ladder.sentence(&self.names),
            };
            let (lead, label) = match (again, learnt) {
                (true, _) => ("Back to", "Go on"),
                (_, true) => ("Next:", "Next passage"),
                _ => ("Next:", "Go on"),
            };
            return below
                .child(mute("rail-said", format!("{lead} {next}")))
                .child(go_on(label.to_owned()));
        }
        let last = match self.coach.said() {
            None => mute(
                "rail-said",
                "Three clean runs in a row pass the step.".to_owned(),
            ),
            Some(last) => {
                let ink = match last {
                    Said::Fault { .. } => p.fail,
                    _ => p.ok,
                };
                said("rail-said", last.words(&self.names), ink)
            }
        };
        // Two lines, so that what is under it does not move as the words change.
        let below = below.child(div().min_h(px(42.)).child(last));
        let back = (!self.coach.at_standing()).then(|| {
            Button::secondary("rail-go-on", "Return where you were")
                .full_width()
                .on_click(cx.listener(|rail, _, _, cx| rail.go_on(cx)))
        });
        below.children(back).children(warm_up())
    }

    /// The passages of each level, the whole piece above, the short ones below.
    fn map(&self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ladder = self.coach.ladder();
        let shown = self.passage();
        let levels = ladder.levels();
        let many = levels.iter().any(|level| level.len() > CLICKABLE);
        let mut rows = Vec::new();
        for (level, passages) in levels.iter().enumerate().rev() {
            let long = |&passage: &usize| ladder.climbs()[passage].measures.len();
            let measures: usize = passages.iter().map(long).sum();
            let gap = if passages.len() > CLICKABLE { 1. } else { 4. };
            let mut row = div().flex().w_full().gap(px(gap));
            for (at, &passage) in passages.iter().enumerate() {
                let climb = &ladder.climbs()[passage];
                let (passed, all) = climb.climbed();
                let (share, ink) = match climb.learnt() {
                    true => (1., p.ok),
                    false => (passed as f32 / all.max(1) as f32, p.acc),
                };
                let text = format!("{}: {}", self.title(passage), self.state(passage));
                let id = ElementId::Name(format!("rail-cell-{level}-{at}").into());
                let cell = cell(share, ink, p)
                    .id(id)
                    .aria_label(SharedString::from(text.clone()))
                    .w(relative(
                        climb.measures.len() as f32 / measures.max(1) as f32,
                    ))
                    .border_color(if passage == shown { p.text } else { p.line2 })
                    .cursor_pointer()
                    .on_click(cx.listener(move |rail, _, _, cx| rail.look(passage, cx)));
                row = row.child(tipped(cell, text, CELL, window, cx));
            }
            rows.push(row);
        }
        let last = ladder.climbs().len() - 1;
        let step = |id: &'static str, glyph: Icon, tip: &'static str, to: Option<usize>| {
            Button::icon(id, glyph, tip)
                .disabled(to.is_none())
                .on_click(cx.listener(move |rail, _, _, cx| {
                    if let Some(to) = to {
                        rail.look(to, cx);
                    }
                }))
        };
        let steps = many.then(|| {
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .ui_text()
                        .text_color(p.mute)
                        .child("Passages"),
                )
                .child(step(
                    "rail-previous",
                    Icon::Previous,
                    "The passage before",
                    shown.checked_sub(1),
                ))
                .child(step(
                    "rail-next",
                    Icon::Next,
                    "The passage after",
                    (shown < last).then_some(shown + 1),
                ))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(space::XS)
            .children(steps)
            .children(rows)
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

/// A text of the rail, found by its words.
fn said(id: &'static str, text: String, ink: Hsla) -> AnyElement {
    words(id, text, ink).test_support().into_any_element()
}

/// The same, for the name of what is shown.
fn titled(text: String, ink: Hsla) -> AnyElement {
    words("rail-title", text, ink)
        .semibold()
        .test_support()
        .into_any_element()
}

fn words(id: &'static str, text: String, ink: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .aria_label(SharedString::from(text.clone()))
        .ui_text()
        .text_color(ink)
        .child(text)
}

impl Render for Rail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let rail = div()
            .id("rail")
            .aria_label("The ladder")
            .flex_none()
            .h_full()
            .flex()
            .flex_col();
        if !self.shown() {
            return rail.test_support();
        }
        self.keep_in_view(window);
        let leave = Button::quiet("rail-leave", "Leave the ladder")
            .tooltip("Play freely, with your own settings")
            .on_click(cx.listener(|rail, _, _, cx| rail.leave(cx)));
        rail.w(WIDTH)
            .bg(p.side)
            .border_l_1()
            .border_color(p.line)
            .px(space::LG)
            .pt(space::LG)
            .pb(space::SM)
            .gap(space::SM)
            .child(self.head(&p))
            .child(
                div()
                    .id("rail-middle")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(self.ladder(&p, cx))
                    .child(self.below(&p, window, cx)),
            )
            .child(self.map(&p, window, cx))
            .child(div().flex_none().flex().child(leave))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};

    use super::{Ask, Rail};
    use crate::coach::{Coach, Drive, Mode};
    use crate::judge::{Grade, Judgement};
    use crate::ladder::{Ladder, STEPS};
    use crate::timeline::{Hand, Note, Timeline};
    use crate::{passages, pixel, theme};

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

    type Asks = Rc<RefCell<Vec<Ask>>>;

    /// The rail of a piece of `measures` measures, the first steps of each passage passed as
    /// `passed` says, in a window as high as the play screen's at 1100 × 760.
    fn rail<'a>(
        cx: &'a mut TestAppContext,
        measures: u32,
        passed: &[(&str, u32)],
    ) -> (Entity<Rail>, Asks, &'a mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            pixel::register(cx);
        });
        let timeline = timeline(measures);
        let passed: BTreeMap<String, BTreeSet<u32>> = passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect();
        let ladder = Ladder::new(&passages::of_midi(&timeline), &timeline, &passed).unwrap();
        let (rail, cx) = cx.add_window_view(|_, _| Rail::new(Coach::new(ladder), Vec::new(), true));
        cx.simulate_resize(size(px(268.), px(620.)));
        let asks = Asks::default();
        let heard = asks.clone();
        cx.update(|_, cx| {
            cx.subscribe(&rail, move |_, ask: &Ask, _| {
                heard.borrow_mut().push(ask.clone());
            })
            .detach();
        });
        cx.run_until_parked();
        (rail, asks, cx)
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.update(|window, cx| window.click(id, cx));
        cx.run_until_parked();
    }

    fn label(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
        cx.update(|window, _| Some(window.try_find(id)?.label()?.to_owned()))
    }

    fn says(cx: &mut VisualTestContext, words: &str) -> bool {
        cx.update(|window, _| window.try_find_by_label(words).is_some())
    }

    /// The judge's run so far: `runs` passes over the passage, each of its notes good, then a
    /// wrong key when `wrong`.
    fn judged(rail: &Entity<Rail>, cx: &mut VisualTestContext, runs: u32, wrong: bool) {
        rail.update(cx, |rail, cx| {
            let (passage, step) = rail.coach().ladder().practised();
            let measures = rail.coach().ladder().climbs()[passage].measures.clone();
            let hands = match step {
                0 | 1 => 1,
                _ => 2,
            };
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
        cx.run_until_parked();
    }

    /// One pass after the other, as the ticks tell them.
    fn runs(rail: &Entity<Rail>, cx: &mut VisualTestContext, runs: u32) {
        for run in 1..=runs {
            judged(rail, cx, run, false);
        }
    }

    fn drive(measures: std::ops::Range<usize>, step: usize) -> Ask {
        Ask::Drive(Drive {
            measures,
            step: STEPS[step],
        })
    }

    #[gpui_kit::test]
    fn opening_a_piece_says_where_he_stands_and_starts_there(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[("1-4", 8), ("5-8", 5)]);
        assert_eq!(label(cx, "rail-over").unwrap(), "You are at");
        assert!(says(cx, "Measures 5\u{2013}8, both hands, 75 %"));
        assert!(asks.borrow().is_empty(), "nothing plays by itself");
        click(cx, "rail-go-on");
        assert_eq!(asks.take(), [drive(4..8, 5)]);
        assert_eq!(label(cx, "rail-title").unwrap(), "Measures 5\u{2013}8");
        assert_eq!(label(cx, "rail-under").unwrap(), "Step 6 of 8");
        assert_eq!(rail.read_with(cx, |r, _| r.coach().mode()), Mode::Climbing);
    }

    #[gpui_kit::test]
    fn a_new_piece_starts_at_the_first_step_or_is_played_whole(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[]);
        assert!(says(cx, "A new piece. You start at"));
        assert!(says(cx, "Measures 1\u{2013}4, right hand, 50 %"));
        click(cx, "rail-whole");
        assert_eq!(asks.take(), [Ask::Whole]);
        assert!(!rail.read_with(cx, |r, _| r.shown()));
        assert_eq!(label(cx, "rail-title"), None, "gone from the screen");
        // Back: where he stands, nothing played.
        rail.update(cx, |rail, cx| rail.come_back(cx));
        cx.run_until_parked();
        assert_eq!(asks.take(), [Ask::Pause]);
        assert!(says(cx, "Measures 1\u{2013}4, right hand, 50 %"));
    }

    #[gpui_kit::test]
    fn a_piece_learnt_offers_the_whole_piece(cx: &mut TestAppContext) {
        let all = [("1-4", 8), ("5-8", 8), ("1-8", 8)];
        let (rail, asks, cx) = rail(cx, 8, &all);
        assert!(says(cx, "Every passage is learnt"));
        assert!(says(cx, "The whole piece, both hands, 100 %"));
        assert_eq!(label(cx, "rail-go-on"), None);
        // Space does what the button does.
        assert!(rail.update(cx, |rail, cx| rail.play(cx)));
        cx.run_until_parked();
        assert_eq!(asks.take(), [Ask::Whole]);
    }

    #[gpui_kit::test]
    fn the_boxes_fill_with_clean_runs_and_a_fault_empties_them(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[]);
        click(cx, "rail-go-on");
        asks.take();
        assert!(says(cx, "0 of 3 clean runs in a row"));
        runs(&rail, cx, 2);
        assert!(says(cx, "2 of 3 clean runs in a row"));
        assert!(says(cx, "Clean run! One more passes the step."));
        judged(&rail, cx, 2, true);
        assert!(says(cx, "0 of 3 clean runs in a row"));
        assert!(says(cx, "Wrong key in measure 1. The count starts again."));
        assert!(asks.borrow().is_empty());
        assert!(
            !rail.update(cx, |rail, cx| rail.play(cx)),
            "play is the transport's"
        );
    }

    #[gpui_kit::test]
    fn a_step_passed_is_kept_and_pauses_until_he_goes_on(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[]);
        click(cx, "rail-go-on");
        asks.take();
        runs(&rail, cx, 3);
        let kept = Ask::Keep {
            passage: "1-4".to_owned(),
            step: 0,
        };
        assert_eq!(asks.take(), [kept, Ask::Pause]);
        assert_eq!(label(cx, "rail-won").unwrap(), "Step passed!");
        assert!(says(cx, "Next: left hand, wait"));
        assert!(says(cx, "Step 1: right hand, wait, here"));
        click(cx, "rail-go-on");
        assert_eq!(asks.take(), [drive(0..4, 1)]);
        assert!(says(cx, "Step 1: right hand, wait, passed"));
        assert!(says(cx, "Step 2: left hand, wait, here"));
    }

    #[gpui_kit::test]
    fn a_passage_learnt_leads_to_the_next_and_the_last_to_the_whole_piece(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[("1-4", 7), ("5-8", 8), ("1-8", 7)]);
        click(cx, "rail-go-on");
        runs(&rail, cx, 3);
        assert_eq!(label(cx, "rail-won").unwrap(), "Passage learnt!");
        assert!(says(cx, "Next: the whole piece, both hands, 100 %"));
        asks.take();
        click(cx, "rail-go-on");
        assert_eq!(asks.take(), [drive(0..8, 7)]);
        runs(&rail, cx, 3);
        assert!(says(cx, "You know the whole piece."));
        asks.take();
        click(cx, "rail-whole");
        assert_eq!(asks.take(), [Ask::Whole]);
    }

    #[gpui_kit::test]
    fn an_earlier_step_is_asked_before_it_is_practised_and_a_locked_one_is_not(
        cx: &mut TestAppContext,
    ) {
        let (rail, asks, cx) = rail(cx, 8, &[("1-4", 5)]);
        click(cx, "rail-go-on");
        asks.take();
        click(cx, "rail-step-7");
        assert_eq!(label(cx, "rail-practise"), None, "locked");
        click(cx, "rail-step-2");
        assert!(says(
            cx,
            "Practise step 2 again? What you passed stays passed."
        ));
        assert!(asks.borrow().is_empty(), "not yet");
        click(cx, "rail-look-away");
        assert!(says(cx, "0 of 3 clean runs in a row"));
        click(cx, "rail-step-2");
        click(cx, "rail-practise");
        assert_eq!(asks.take(), [drive(0..4, 1)]);
        assert_eq!(label(cx, "rail-under").unwrap(), "Step 2 of 8, again");
        runs(&rail, cx, 3);
        assert_eq!(asks.take(), [Ask::Pause], "not kept again");
        assert!(says(cx, "Back to both hands, 75 %"));
        click(cx, "rail-go-on");
        assert_eq!(asks.take(), [drive(0..4, 5)]);
    }

    #[gpui_kit::test]
    fn the_map_shows_each_passage_and_what_it_has_come_to(cx: &mut TestAppContext) {
        let (_, asks, cx) = rail(cx, 8, &[("1-4", 8), ("5-8", 5)]);
        assert_eq!(
            label(cx, "rail-cell-1-0").unwrap(),
            "The whole piece: comes later"
        );
        assert_eq!(
            label(cx, "rail-cell-0-1").unwrap(),
            "Measures 5\u{2013}8: 5 of 8 steps passed"
        );
        click(cx, "rail-cell-0-0");
        assert_eq!(label(cx, "rail-title").unwrap(), "Measures 1\u{2013}4");
        assert_eq!(label(cx, "rail-under").unwrap(), "Learnt");
        assert!(says(cx, "Step 8: both hands, 100 %, passed"));
        click(cx, "rail-cell-1-0");
        assert!(says(cx, "The passages before it come first."));
        assert!(says(cx, "Step 1: right hand, wait, not needed"));
        click(cx, "rail-look-away");
        assert!(says(cx, "Measures 5\u{2013}8, both hands, 75 %"));
        assert!(asks.borrow().is_empty(), "looking plays nothing");
    }

    #[gpui_kit::test]
    fn he_can_leave_the_ladder_whatever_is_shown(cx: &mut TestAppContext) {
        let (rail, asks, cx) = rail(cx, 8, &[("1-4", 5)]);
        click(cx, "rail-go-on");
        click(cx, "rail-step-2");
        asks.take();
        click(cx, "rail-leave");
        assert_eq!(asks.take(), [Ask::Leave]);
        assert_eq!(rail.read_with(cx, |r, _| r.coach().mode()), Mode::Free);
        judged(&rail, cx, 1, false);
        assert!(asks.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn a_low_window_keeps_the_passage_the_map_and_the_way_out(cx: &mut TestAppContext) {
        let (_, _, cx) = rail(cx, 32, &[]);
        for height in [620., 320.] {
            cx.simulate_resize(size(px(268.), px(height)));
            cx.run_until_parked();
            for id in ["rail-title", "rail-cell-0-0", "rail-leave"] {
                let bounds = cx.update(|window, _| window.find(id).bounds());
                assert!(bounds.top() >= px(0.), "{id} at {height}");
                assert!(bounds.bottom() <= px(height), "{id} at {height}");
                assert!(bounds.right() <= px(268.), "{id} at {height}");
            }
        }
    }

    /// The rail of a window of 560: what to do next is never under the edge, and the step it is
    /// about is in view, on a long piece too.
    #[gpui_kit::test]
    fn a_low_window_keeps_what_to_do_next_and_the_step_in_view(cx: &mut TestAppContext) {
        let (rail, _, cx) = rail(cx, 120, &[("1-4", 4)]);
        cx.simulate_resize(size(px(268.), px(420.)));
        cx.run_until_parked();
        let bounds = |cx: &mut VisualTestContext, id: &'static str| {
            cx.update(|window, _| window.find(id).bounds())
        };
        let in_view = |cx: &mut VisualTestContext, step: &'static str, below: &[&'static str]| {
            // The frames that follow a change.
            for _ in 0..3 {
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let (steps, rung) = (bounds(cx, "rail-steps"), bounds(cx, step));
            assert!(rung.top() >= steps.top(), "{step}: {rung:?} in {steps:?}");
            assert!(
                rung.bottom() <= steps.bottom(),
                "{step}: {rung:?} in {steps:?}"
            );
            let map = bounds(cx, "rail-next");
            for &id in below {
                let bounds = bounds(cx, id);
                assert!(bounds.top() >= steps.bottom(), "{id}: {bounds:?}");
                assert!(bounds.bottom() <= map.top(), "{id}: {bounds:?}");
            }
        };
        in_view(
            cx,
            "rail-step-5",
            &["rail-said", "rail-go-on", "rail-whole"],
        );
        click(cx, "rail-go-on");
        in_view(cx, "rail-step-5", &["rail-boxes", "rail-said"]);
        runs(&rail, cx, 3);
        assert!(says(cx, "Step passed!"));
        in_view(
            cx,
            "rail-step-5",
            &["rail-boxes", "rail-won", "rail-said", "rail-go-on"],
        );
        click(cx, "rail-go-on");
        in_view(cx, "rail-step-6", &["rail-boxes", "rail-said"]);
    }

    #[gpui_kit::test]
    fn a_long_piece_is_gone_through_with_two_buttons(cx: &mut TestAppContext) {
        let (_, _, cx) = rail(cx, 120, &[]);
        click(cx, "rail-next");
        click(cx, "rail-next");
        assert_eq!(label(cx, "rail-title").unwrap(), "Measures 9\u{2013}12");
        click(cx, "rail-previous");
        assert_eq!(label(cx, "rail-title").unwrap(), "Measures 5\u{2013}8");
        // The last cell of the map is still inside the rail.
        let bounds = cx.update(|window, _| window.find("rail-cell-0-29").bounds());
        assert!(bounds.right() <= px(268.) && bounds.size.width > px(0.));
    }
}
