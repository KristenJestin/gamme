//! The daily goal as it is seen (`daily.rs` has its rules): the home screen's card, which offers it or
//! shows today and the week, and opens the goal's page (`goal_page.rs`); the settings' choice of its
//! length.

use gpui_design_system::{Button, Select, SelectOption, Type as _, palette, space};
use gpui_kit::*;

use crate::daily::{self, GOALS, Look};
use crate::display::{self, Display as _, surface};
use crate::ring::Ring;
use crate::week::Week;

/// What the goal is, in two sentences.
#[allow(
    dead_code,
    reason = "the settings' new page says it in its own words: to remove with the old one"
)]
pub fn rules(cx: &App) -> Div {
    let p = palette(cx);
    div()
        .ui_text()
        .text_color(p.mute)
        .flex()
        .flex_col()
        .child(
            "Time counts while you play your keyboard, and stops 30 seconds after your last key.",
        )
        .child("One day off does not end a streak. Two in a row start a new one.")
}

/// A choice of the goal, `chosen` now, in minutes; `off` when "Off" (0) is one of them. The kit's
/// `Segmented` takes three at most: a select. A goal that is none of those offered (a file written
/// by hand) is one too.
pub fn lengths(
    id: &'static str,
    chosen: u32,
    off: bool,
    on_choose: impl Fn(u32, &mut Window, &mut App) + 'static,
) -> Select {
    let mut minutes: Vec<u32> = off.then_some(0).into_iter().chain(GOALS).collect();
    if !minutes.contains(&chosen) {
        minutes.push(chosen);
        minutes.sort_unstable();
    }
    let at = minutes.iter().position(|it| *it == chosen).unwrap_or(0);
    let options: Vec<_> = minutes
        .iter()
        .map(|minutes| {
            let title = match minutes {
                0 => "Off".to_owned(),
                _ => format!("{minutes} min"),
            };
            SelectOption::new(minutes.to_string(), title)
        })
        .collect();
    Select::new(id, options, at)
        .width(px(120.))
        .on_choose(move |index, window, cx| on_choose(minutes[index], window, cx))
}

/// The card, on the home screen, or none: there is no goal, and no `piece` was played yet or the offer
/// was refused. `open` opens the goal's page.
pub fn goal_card(
    piece: bool,
    open: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let daily = daily::current(cx)?;
    let it = daily.read(cx);
    if let Some(look) = it.look() {
        let change = Button::quiet("goal-change", "Change").on_click(open);
        return Some(days(look, change, cx).into_any_element());
    }
    if !piece || !it.offers() {
        return None;
    }
    let set = Button::secondary("goal-set", "Set a daily goal").on_click(open);
    let refuse = Button::quiet("goal-refuse", "No thanks").on_click(move |_, _, cx| {
        daily.update(cx, |daily, cx| daily.refuse(cx));
    });
    Some(
        card("goal-offer", cx)
            .child(said(
                div().child("A few minutes a day?"),
                div().child(
                    "Pick a length you can keep. Gamme counts only the time you really play.",
                ),
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(space::SM)
                    .child(set)
                    .child(refuse),
            )
            .test_support()
            .into_any_element(),
    )
}

/// The card: what it holds is side by side, and goes to a line of its own when there is no room.
fn card(id: &'static str, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    div()
        .id(id)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space::XL)
        .px(space::XL)
        .py(px(20.))
        .rounded(px(20.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line)
        .face(display::BODY)
        .text_color(p.text)
}

/// What the card says, and the words under it.
fn said(title: impl IntoElement, words: impl IntoElement, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w(px(220.))
        .flex()
        .flex_col()
        .child(div().semibold().child(title))
        .child(div().text_color(palette(cx).mute).child(words))
}

/// The card once there is a goal: today, then the week.
fn days(look: Look, change: Button, cx: &App) -> impl IntoElement {
    let today = div()
        .id("goal-today")
        .aria_label(look.today.clone())
        .child(look.today)
        .test_support();
    let words = div()
        .id("goal-words")
        .aria_label(look.words.clone())
        .child(look.words)
        .test_support();
    card("goal-card", cx)
        .child(Ring::new(look.share, look.minutes.to_string(), "min"))
        .child(said(today, words, cx))
        .child(Week::new("goal-week", look.week))
        .child(change)
        .test_support()
}
