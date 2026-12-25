//! The exercises prepared for the player (`exercises.rs`) as the home screen shows them: which are shown
//! ([`Offered`]), what the main card says of the first one, the rows of the others, the lines under the
//! card, and the bars of the first one, engraved off the main thread. `home.rs` puts them in the page and
//! does what their buttons ask.
//!
//! The word "exercise" is for these alone: bars that the player repeats by himself are never called one.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_design_system::{Button, Icon, Palette, Type as _, icon, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Air, Display as _, Face, surface};
use crate::engraver::Layout;
use crate::excerpt::Excerpt;
use crate::exercises::Exercise;
use crate::learning::{self, Next};
use crate::library::{self, Piece};
use crate::piece_file::shown;
use crate::play_parts::hand_mark;
use crate::score_process::Left;
use crate::shelf::{Place, Shelf};
use crate::way::Set;

/// How many are shown before "Show 2 more".
pub const SHOWN: usize = 3;

/// What the page has of the exercises, looked for when the shelf or they change.
#[derive(Clone, Default)]
pub struct Offered {
    /// Those that can be played, the first prepared first.
    pub ready: Vec<(Exercise, Piece)>,
    /// Those whose piece was removed, and where it can be downloaded again.
    pub gone: Vec<(Exercise, Option<Place>)>,
    /// The last one finished today, while none waits.
    pub done: Option<(Exercise, Piece)>,
}

impl Offered {
    /// What the page shows of `all`: those that wait among the ones `taken` on it, as `shelf` has their
    /// pieces. `is_today` tells whether a moment, in ms, is of today.
    pub fn of(
        all: &[Exercise],
        taken: &[String],
        shelf: &Shelf,
        is_today: impl Fn(u64) -> bool,
    ) -> Self {
        let mut offered = Self::default();
        let waiting = all.iter().filter(|it| it.is_offered());
        for exercise in waiting.filter(|it| taken.contains(&it.id)) {
            match exercise.piece_in(&shelf.pieces) {
                Some(piece) => offered.ready.push((exercise.clone(), piece.clone())),
                None => offered
                    .gone
                    .push((exercise.clone(), listed(exercise, shelf))),
            }
        }
        if offered.ready.is_empty() {
            let done = all.iter().filter(|it| !it.hidden);
            let done = done.filter(|it| it.finished.is_some_and(&is_today));
            let done = done.max_by_key(|it| it.finished);
            offered.done = done.and_then(|done| {
                let piece = done.piece_in(&shelf.pieces)?;
                Some((done.clone(), piece.clone()))
            });
        }
        offered
    }
}

/// An exercise as the play screen is given it, with what it offers once it is done.
#[derive(Clone, Debug)]
pub struct Given {
    pub exercise: Exercise,
    /// What it sets, on the piece as it is now.
    pub set: Set,
    /// Whether he is in it: from the start or by its tab, until he changes what it sets.
    pub is_on: bool,
    /// Those that waited beside it on the home screen, the first prepared first.
    pub others: Vec<(Exercise, Piece)>,
    /// What the home screen would go on with; none for who never played.
    pub instead: Option<Instead>,
}

/// The piece the player would go on with, and where he stands in it.
#[derive(Clone, Debug)]
pub struct Instead {
    pub piece: Piece,
    /// None once it is learnt, or when it could not be read.
    pub next: Option<Next>,
    pub learnt: bool,
}

impl Instead {
    /// What the page of an exercise done says comes next, on a piece with the id `id`: a title, more about
    /// it, and the words of its button.
    pub fn words(&self, id: &str) -> (String, String, &'static str) {
        let title = self.piece.shown_title();
        if self.learnt {
            let title = format!("Next: {title}, which you know");
            return (title, "The whole piece".to_owned(), "Play it again");
        }
        let title = match self.piece.id == id {
            true => "Next: back to where you stopped".to_owned(),
            false => format!("Next: back to {title}"),
        };
        let next = self.next.as_ref().map(|next| {
            let hands = next.hands.trim_start_matches("the ");
            crate::run_end::capitalised(&format!("{hands}, {}", next.bars))
        });
        (title, next.unwrap_or_default(), "Carry on")
    }
}

/// Where the piece of `exercise` is in a list, when one still has it.
fn listed(exercise: &Exercise, shelf: &Shelf) -> Option<Place> {
    let origin = exercise.origin.as_ref()?;
    let entries = shelf.source(&origin.repository)?.entries();
    let is_there = entries.iter().any(|entry| entry.key == origin.key);
    is_there.then(|| (origin.repository.clone(), origin.key.clone()))
}

/// "An exercise is ready for you", "Three exercises are ready for you".
pub fn title(count: usize) -> String {
    let word = match count {
        0 | 1 => return "An exercise is ready for you".to_owned(),
        2 => "Two".to_owned(),
        3 => "Three".to_owned(),
        4 => "Four".to_owned(),
        5 => "Five".to_owned(),
        count => count.to_string(),
    };
    format!("{word} exercises are ready for you")
}

/// The line under it.
pub fn line(count: usize, piano: bool) -> &'static str {
    match (count, piano) {
        (0 | 1, true) => "Play it now, later, or not at all: you choose.",
        (_, true) => "Play them when you like, in any order.",
        // What a piano is needed for is said by the button.
        (0 | 1, false) => "Listen to it now, later, or not at all: you choose.",
        (_, false) => "Listen to them when you like, in any order.",
    }
}

/// What is to play, in pills, then why, between the title of the main card and its bars.
pub fn about(exercise: &Exercise, piano: bool, air: Air, p: &Palette) -> AnyElement {
    let pill = || {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(air.pick([27., 30., 30., 30.])))
            .px(px(13.))
            .rounded_full()
            .bg(p.card2)
            .face(Face(14., 20.))
            .medium()
            .whitespace_nowrap()
    };
    // The bars are named as the score prints them, whatever that is: that pill may be cut.
    let bars = div()
        .max_w_full()
        .overflow_hidden()
        .child(pill().child(exercise.bars()));
    let hand = pill().child(hand_mark(exercise.hands, p));
    let wait = exercise.waits();
    let facts = match piano {
        true => format!("{}. {wait}", exercise.facts()),
        false => exercise.facts(),
    };
    let why = shown(&exercise.why);
    let pills = div()
        .id("exercise-facts")
        .aria_label(facts)
        .mt(px(air.pick([7., 9., 12., 12.])))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(px(8.))
        .child(bars)
        .child(hand.child(exercise.hand()))
        .child(pill().child(exercise.pace()))
        .when(piano, |pills| pills.child(pill().child(wait)))
        .test_support();
    let label = format!("Why: {why}");
    // One text, for it to wrap as one: its first word alone is stronger.
    let words = StyledText::new(label.clone()).with_highlights([(
        0.."Why:".len(),
        HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        },
    )]);
    let why = div()
        .id("exercise-why")
        .aria_label(label)
        .mt(px(air.pick([8., 10., 14., 14.])))
        .max_w(px(680.))
        .face(air.pick([Face(14.5, 21.), display::BODY, display::BODY, display::BODY]))
        .child(words)
        .test_support();
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .child(pills)
        .child(why)
        .into_any_element()
}

/// One line in a card of its own, under the main one: a few words, more about them, and what can be done.
pub fn strip(
    id: String,
    glyph: Option<(Icon, Hsla)>,
    title: String,
    words: String,
    buttons: Vec<Button>,
    air: Air,
    p: &Palette,
) -> AnyElement {
    let of_words = SharedString::from(format!("{id}-words"));
    div()
        .id(SharedString::from(id))
        .aria_label(title.clone())
        .w_full()
        .mt(px(air.pick([12., 16., 16., 16.])))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(18.))
        .px(px(22.))
        .py(px(air.pick([10., 14., 14., 14.])))
        .rounded(px(18.))
        .bg(surface(p))
        .border_1()
        .border_color(p.line)
        .face(display::BODY)
        .text_color(p.text)
        .children(glyph.map(|(glyph, ink)| icon(glyph).size(px(24.)).text_color(ink)))
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .child(div().semibold().child(title))
                .child(
                    div()
                        .id(of_words)
                        .aria_label(words.clone())
                        .text_color(p.mute)
                        .child(words)
                        .test_support(),
                ),
        )
        .child(div().flex_none().flex().gap(space::SM).children(buttons))
        .test_support()
        .into_any_element()
}

/// `facts` as they go on in a sentence.
pub fn lower(facts: &str) -> String {
    let mut chars = facts.chars();
    let first = chars.next().into_iter().flat_map(char::to_lowercase);
    first.chain(chars).collect()
}

/// A row of the other exercises.
pub fn row(
    exercise: &Exercise,
    piece: &Piece,
    first: bool,
    buttons: [Button; 2],
    p: &Palette,
) -> AnyElement {
    let title = piece.shown_title();
    let facts = exercise.facts();
    let why = format!("Why: {}", shown(&exercise.why));
    div()
        .id(SharedString::from(format!("exercise-{}", exercise.id)))
        .aria_label(format!("{title}, {facts}. {why}"))
        .flex()
        .items_center()
        .gap(space::LG)
        .px(px(22.))
        .py(px(14.))
        .when(!first, |row| row.border_t_1().border_color(p.line))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().semibold().truncate().child(title))
                .child(div().truncate().child(facts))
                .child(div().text_color(p.mute).truncate().child(why)),
        )
        .child(div().flex_none().flex().gap(space::SM).children(buttons))
        .test_support()
        .into_any_element()
}

/// The bars of an exercise: which, of which piece.
#[derive(Clone, PartialEq)]
struct Asked {
    piece: String,
    file: PathBuf,
    measures: (usize, usize),
}

/// An exercise, and the piece it is on.
struct On {
    exercise: Exercise,
    piece: Piece,
    library: library::Library,
}

/// The bars of the exercise on the main card, engraved off the main thread.
#[derive(Default)]
pub struct Bars {
    asked: Option<Asked>,
    /// The way to give up the engraving under way.
    left: Option<Left>,
    known: bool,
    drawn: Option<Arc<Excerpt>>,
}

impl Bars {
    /// The bars to show are those of `exercise`, or none.
    pub fn show(
        &mut self,
        wanted: Option<(&Exercise, &Piece, &library::Library)>,
        cx: &mut Context<Self>,
    ) {
        let asked = wanted.map(|(exercise, piece, library)| Asked {
            piece: piece.id.clone(),
            file: library.file(piece),
            measures: exercise.measures,
        });
        if asked == self.asked {
            return;
        }
        self.rest();
        (self.known, self.drawn) = (false, None);
        self.asked = asked.clone();
        let on = wanted.map(|(exercise, piece, library)| On {
            exercise: exercise.clone(),
            piece: piece.clone(),
            library: library.clone(),
        });
        let Some((asked, on)) = asked.zip(on) else {
            return;
        };
        let left = Left::default();
        self.left = Some(left.clone());
        cx.spawn(async move |this, cx| {
            let drawn = cx
                .background_executor()
                .spawn(async move { draw(&on, &left) })
                .await;
            this.update(cx, |this, cx| {
                if this.asked.as_ref() == Some(&asked) {
                    (this.known, this.drawn) = (true, drawn.map(Arc::new));
                    this.left = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Nothing more is engraved, for the piece being opened to be alone.
    pub fn rest(&mut self) {
        if let Some(left) = self.left.take() {
            left.leave();
            self.asked = None;
        }
    }

    /// The bars; none while they are not known, and [`Bars::is_known`] then says no.
    pub fn drawn(&self) -> Option<Arc<Excerpt>> {
        self.drawn.clone()
    }

    /// Whether they were engraved, whatever came of it: a MIDI file has none to show.
    pub fn is_known(&self) -> bool {
        self.known
    }
}

fn draw(on: &On, left: &Left) -> Option<Excerpt> {
    let (kind, score) = library::open_score(&on.library.file(&on.piece)).ok()?;
    if !kind.engraved() {
        return None;
    }
    let score = String::from_utf8(score).ok()?;
    let (first, last) = on.exercise.set_on(&on.library, &on.piece).ok()?.measures;
    let layout = Layout::Bars(first..last + 1);
    let engraved = learning::engraver().draw_as(kind, &score, layout, left);
    Excerpt::apart(&on.piece.id, engraved.ok()?.ok()?, first)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::color::{TEXT_CONTRAST, contrast};
    use gpui_design_system::theme::Shade;

    use super::{Instead, line, title};
    use crate::display::surface;
    use crate::exercises::testing::piece;
    use crate::learning::Next;
    use crate::theme::nocturne;

    #[test]
    fn they_are_counted_in_words() {
        assert_eq!(title(1), "An exercise is ready for you");
        assert_eq!(title(3), "Three exercises are ready for you");
        assert_eq!(title(12), "12 exercises are ready for you");
        assert_ne!(line(1, true), line(2, true));
        assert!(line(1, false).starts_with("Listen"));
    }

    #[test]
    fn what_comes_after_the_last_one_is_where_the_player_had_stopped() {
        let next = Next {
            hands: "the left hand",
            bars: "bars 9 to 12".to_owned(),
            from: "bar 9".to_owned(),
            how: "slowly".to_owned(),
            waits: true,
            at: 0.,
        };
        let mut instead = Instead {
            piece: piece(),
            next: Some(next),
            learnt: false,
        };
        let said = |instead: &Instead, id: &str| {
            let (title, more, button) = instead.words(id);
            format!("{title} | {more} | {button}")
        };
        let id = piece().id;
        assert_eq!(
            said(&instead, &id),
            "Next: back to where you stopped | Left hand, bars 9 to 12 | Carry on"
        );
        assert_eq!(
            said(&instead, "another"),
            "Next: back to Little Song | Left hand, bars 9 to 12 | Carry on"
        );
        (instead.next, instead.learnt) = (None, true);
        assert_eq!(
            said(&instead, &id),
            "Next: Little Song, which you know | The whole piece | Play it again"
        );
    }

    #[test]
    fn what_is_said_of_one_reads_by_day_and_at_night() {
        for shade in [Shade::Light, Shade::Dark] {
            let p = nocturne(shade);
            for (what, ink, on) in [
                ("a pill", p.text, p.card2),
                ("why, in a row", p.mute, surface(&p)),
                ("the sign of one done", p.ok, surface(&p)),
                ("the sign of a piece removed", p.wait, surface(&p)),
            ] {
                let ratio = contrast(ink, on);
                assert!(ratio >= TEXT_CONTRAST, "{shade:?}: {what} is {ratio:.2}");
            }
        }
    }
}
