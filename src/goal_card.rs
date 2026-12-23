//! The daily goal as it is seen (`daily.rs` has its rules): the home screen's card, which offers it,
//! shows today and the week, and opens in place to change it; the choice of its length, the settings'
//! too.

use gpui_design_system::{Button, Select, SelectOption, Type as _, palette, space};
use gpui_kit::*;

use crate::daily::{self, Daily, GOALS, Look, SUGGESTED};
use crate::display::{self, Display as _, surface};
use crate::ring::Ring;
use crate::week::Week;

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
    ) -> Option<AnyElement> {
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
            return Some(choice(length, off, cancel, save, cx).into_any_element());
        }
        if let Some(look) = it.look() {
            let change = Button::quiet("goal-change", "Change").on_click(act(choose));
            return Some(days(look, change, cx).into_any_element());
        }
        (piece && it.offers()).then(|| {
            let refuse = Button::quiet("goal-refuse", "No thanks").on_click(act(|_, daily, cx| {
                daily.update(cx, |daily, cx| daily.refuse(cx));
            }));
            let set = Button::secondary("goal-set", "Set a daily goal").on_click(act(choose));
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
                .into_any_element()
        })
    }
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

/// The inside of the card while a length is chosen.
fn choice(
    length: Select,
    off: Option<Button>,
    cancel: Button,
    save: Button,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    div()
        .id("goal-choice")
        .px(space::XL)
        .py(px(20.))
        .rounded(px(20.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line)
        .face(display::BODY)
        .text_color(p.text)
        .flex()
        .flex_col()
        .gap(space::MD)
        .child(
            div()
                .flex()
                .items_center()
                .gap(space::LG)
                .child(div().flex_1().semibold().child("How long each day?"))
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
