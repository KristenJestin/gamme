//! The daily goal as it is seen (`daily.rs` has its rules): the home screen's card, which offers it,
//! shows the last seven days and the streak, and opens in place to change it; the choice of its
//! length, the settings' too.

use gpui_design_system::theme::radius;
use gpui_design_system::{
    Button, Card, Icon, Select, SelectOption, Type as _, icon, palette, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::daily::{self, Cell, Daily, GOALS, Look, SUGGESTED};
use crate::progress_bar::ProgressBar;
use crate::shelf_view::notice;

/// The side of a day's square.
const SQUARE: Pixels = px(26.);

/// The width of a day, its name under its square.
const DAY: Pixels = px(34.);

/// What the goal is, in two sentences.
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

/// The card, on the home screen.
#[derive(Default)]
pub struct GoalCard {
    /// The length being chosen, in minutes; none while nothing is.
    choosing: Option<u32>,
}

/// What a button of the card does.
type Act = fn(&mut GoalCard, &Entity<Daily>, &mut App);

impl GoalCard {
    /// The card, or none: there is no goal, and no `piece` was played yet or the offer was refused.
    /// `reach` finds the card again in its screen, to change it.
    pub fn draw<V: 'static>(
        &self,
        piece: bool,
        reach: fn(&mut V) -> &mut GoalCard,
        cx: &Context<V>,
    ) -> Option<Card> {
        let daily = daily::current(cx)?;
        let act = |act: Act| {
            let (daily, view) = (daily.clone(), cx.entity().downgrade());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                view.update(cx, |view, cx| {
                    act(reach(view), &daily, cx);
                    cx.notify();
                })
                .ok();
            }
        };
        let choose = |card: &mut GoalCard, daily: &Entity<Daily>, cx: &mut App| {
            let goal = daily.read(cx).goal();
            card.choosing = Some(if goal > 0 { goal } else { SUGGESTED });
        };
        let it = daily.read(cx);
        if let Some(chosen) = self.choosing {
            let view = cx.entity().downgrade();
            let length = lengths("goal-length", chosen, false, move |minutes, _, cx| {
                view.update(cx, |view, cx| {
                    reach(view).choosing = Some(minutes);
                    cx.notify();
                })
                .ok();
            });
            let set = it.goal() > 0;
            let off = set.then(|| {
                Button::quiet("goal-off", "Turn off").on_click(act(|card, daily, cx| {
                    card.choosing = None;
                    daily.update(cx, |daily, cx| daily.set_goal(0, cx));
                }))
            });
            let cancel = Button::secondary("goal-cancel", "Cancel")
                .on_click(act(|card, _, _| card.choosing = None));
            let save = Button::primary("goal-save", if set { "Save" } else { "Set the goal" })
                .on_click(act(|card, daily, cx| {
                    if let Some(minutes) = card.choosing.take() {
                        daily.update(cx, |daily, cx| daily.set_goal(minutes, cx));
                    }
                }));
            return Some(Card::new().child(choice(length, off, cancel, save, cx)));
        }
        if let Some(look) = it.look() {
            let change = Button::quiet("goal-change", "Change").on_click(act(choose));
            return Some(Card::new().child(days(&look, change, cx)));
        }
        (piece && it.offers()).then(|| {
            let refuse = Button::quiet("goal-refuse", "No thanks").on_click(act(|_, daily, cx| {
                daily.update(cx, |daily, cx| daily.refuse(cx));
            }));
            let set = Button::secondary("goal-set", "Set a goal").on_click(act(choose));
            let words = "A few minutes a day, and the days you played. Off until you set it.";
            Card::new().child(notice(
                "goal-offer",
                None,
                "A daily goal",
                words.to_owned(),
                vec![refuse, set],
                cx,
            ))
        })
    }
}

/// The inside of the card while a length is chosen.
fn choice(
    length: Select,
    off: Option<Button>,
    cancel: Button,
    save: Button,
    cx: &App,
) -> impl IntoElement {
    div()
        .id("goal-choice")
        .p(space::LG)
        .flex()
        .flex_col()
        .gap(space::MD)
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::LG)
                .child(div().flex_1().medium().child("How long each day?"))
                .child(length),
        )
        .child(rules(cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .children(off)
                .child(div().flex_1())
                .child(cancel)
                .child(save),
        )
        .test_support()
}

/// The inside of the card once there is a goal: today, the week, the streak.
fn days(look: &Look, change: Button, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let today = div()
        .flex_1()
        .min_w(px(220.))
        .flex()
        .flex_col()
        .gap(space::XS)
        .child(
            div()
                .id("goal-today")
                .aria_label(look.today.clone())
                .flex()
                .items_center()
                .gap(space::SM)
                .medium()
                .when(look.reached, |row| {
                    row.child(icon(Icon::Check).text_color(p.ok))
                })
                .child(look.today.clone())
                .test_support(),
        )
        .child(
            div()
                .id("goal-words")
                .aria_label(look.words.clone())
                .text_size(px(13.))
                .text_color(p.mute)
                .child(look.words.clone())
                .test_support(),
        )
        .child(
            div()
                .w(px(220.))
                .max_w_full()
                .mt(space::XS)
                .child(ProgressBar::new("goal-bar", look.today.clone(), look.share)),
        );
    let week = div()
        .id("goal-week")
        .flex_none()
        .flex()
        .gap(px(6.))
        .children(look.week.iter().enumerate().map(|(at, cell)| {
            let now = at + 1 == look.week.len();
            div()
                .w(DAY)
                .flex()
                .flex_col()
                .items_center()
                .gap(space::XS)
                .child(square(cell, now, cx))
                .child(
                    div()
                        .mono(11.)
                        .text_color(if now { p.text } else { p.faint })
                        .child(if now { "Today" } else { cell.day.name() }),
                )
        }))
        .test_support();
    // The best streak takes the place of the one that is over.
    let (count, what) = match look.streak {
        0 => (look.best, "best streak"),
        streak => (streak, "streak"),
    };
    let streak = (count > 0).then(|| {
        let days = daily::plural(count, "day");
        div()
            .id("goal-streak")
            .aria_label(format!("{days}, {what}"))
            .flex_none()
            .w(px(76.))
            .flex()
            .flex_col()
            .items_center()
            .child(div().text_size(px(15.)).semibold().child(days))
            .child(div().text_size(px(13.)).text_color(p.mute).child(what))
            .test_support()
    });
    div()
        .id("goal-card")
        .p(space::LG)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space::LG)
        .child(today)
        .child(week)
        .children(streak)
        .child(change)
        .test_support()
}

/// A day: a tick once its goal is reached, filled as far as it went, a dot before the first of all.
fn square(cell: &Cell, today: bool, cx: &App) -> Div {
    let p = palette(cx);
    let square = div()
        .size(SQUARE)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::ROW)
        .border_1();
    let Some(share) = cell.share else {
        return square
            .border_color(transparent_black())
            .child(div().size(px(4.)).rounded(px(2.)).bg(p.line2));
    };
    let edge = match (today, cell.reached) {
        (true, _) => p.text,
        (false, true) => p.ok,
        (false, false) => p.line2,
    };
    let square = square.border_color(edge).overflow_hidden();
    match cell.reached {
        true => square.bg(p.ok).child(icon(Icon::Check).text_color(p.bg)),
        false => square.bg(p.field).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(relative(share))
                .bg(p.acc),
        ),
    }
}
