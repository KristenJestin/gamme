//! The page of the daily goal: how long each day. It is over the home screen, whose card opens it
//! (`goal_card.rs`) and keeps the days; what counts and what is kept are `daily.rs`'s.

use gpui_design_system::color::mix;
use gpui_design_system::{Button, Modal, Type as _, hoverable, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::daily::{self, GOALS, SUGGESTED, plural};
use crate::display::{Display as _, Face};

/// The page, open or not.
pub struct GoalPage {
    open: bool,
    /// The length chosen, in minutes; kept as the page fades out.
    minutes: u32,
}

impl Default for GoalPage {
    fn default() -> Self {
        Self {
            open: false,
            minutes: SUGGESTED,
        }
    }
}

/// The lengths offered. A goal that is none of them (a file written by hand) is one too.
fn lengths(goal: u32) -> Vec<u32> {
    let mut lengths = GOALS.to_vec();
    if goal > 0 && !lengths.contains(&goal) {
        lengths.push(goal);
        lengths.sort_unstable();
    }
    lengths
}

impl GoalPage {
    /// Opens it on the goal there is, or on the one suggested.
    pub fn open(&mut self, cx: &App) {
        let goal = daily::current(cx).map_or(0, |daily| daily.read(cx).goal());
        self.minutes = if goal > 0 { goal } else { SUGGESTED };
        self.open = true;
    }

    /// The page, drawn whether it is open or not; none while there are no days. `reach` finds it again
    /// in its screen.
    pub fn draw<V: 'static>(
        &self,
        reach: fn(&mut V) -> &mut GoalPage,
        cx: &Context<V>,
    ) -> Option<Modal> {
        let p = palette(cx);
        let daily = daily::current(cx)?;
        let goal = daily.read(cx).goal();
        let view = cx.entity().downgrade();
        let change = move |what: fn(&mut GoalPage, u32), minutes: u32, cx: &mut App| {
            view.update(cx, |view, cx| {
                what(reach(view), minutes);
                cx.notify();
            })
            .ok();
        };
        let close = |page: &mut GoalPage, _: u32| page.open = false;

        let tile = |minutes: u32| {
            let on = minutes == self.minutes;
            let change = change.clone();
            let tile = div()
                .id(SharedString::from(format!("goal-page-{minutes}")))
                .aria_label(plural(minutes as usize, "minute"))
                .aria_selected(on)
                .flex_1()
                .min_w_0()
                .h(px(82.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .rounded(px(14.))
                .map(|tile| match on {
                    true => tile.border_2().border_color(p.acc),
                    false => tile.border_1().border_color(p.line2),
                })
                .cursor_pointer()
                .child(
                    div()
                        .face(Face(25., 32.))
                        .semibold()
                        .text_color(p.text)
                        .child(minutes.to_string()),
                )
                .child(
                    div()
                        .face(Face(13.5, 20.))
                        .text_color(if on { p.text } else { p.mute })
                        .child("min"),
                )
                .on_click(move |_, _, cx| {
                    change(|page, minutes| page.minutes = minutes, minutes, cx);
                });
            hoverable(tile, move |tile, hover| {
                tile.bg(match on {
                    true => mix(p.card, p.acc, 0.22),
                    false => p.hover.opacity(hover),
                })
            })
        };
        let tiles = div()
            .flex()
            .gap(px(10.))
            .children(lengths(goal).into_iter().map(tile));
        let rules = "The clock runs while you press keys, and stops when you do. Missing one day is \
                     fine: your days in a row are kept.";
        let rules = div()
            .id("goal-page-rules")
            .aria_label(rules)
            .face(Face(14., 21.))
            .text_color(p.mute)
            .child(rules)
            .test_support();

        let none = Button::quiet("goal-page-none", "No goal").on_click({
            let (daily, change) = (daily.clone(), change.clone());
            move |_, _, cx| {
                // With none set, the offer is what is refused.
                daily.update(cx, |daily, cx| match daily.goal() {
                    0 => daily.refuse(cx),
                    _ => daily.set_goal(0, cx),
                });
                change(close, 0, cx);
            }
        });
        let minutes = self.minutes;
        let set = Button::primary(
            "goal-page-set",
            format!("Set {}", plural(minutes as usize, "minute")),
        )
        .on_click({
            let change = change.clone();
            move |_, _, cx| {
                daily.update(cx, |daily, cx| daily.set_goal(minutes, cx));
                change(close, 0, cx);
            }
        });
        Some(
            Modal::new("goal-page", "How long each day?")
                .sentence("Pick what fits your day. You can change it whenever you like.")
                .takes_focus()
                .open(self.open)
                .on_close(move |_, cx| change(close, 0, cx))
                .child(tiles)
                .child(rules)
                // On the other side of the buttons, whose place is the dialog's.
                .action(div().absolute().left(px(12.)).bottom(px(20.)).child(none))
                .action(set),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::lengths;

    #[test]
    fn a_goal_that_is_not_offered_is_one_of_the_lengths_too() {
        assert_eq!(lengths(0), [5, 10, 15, 20, 30]);
        assert_eq!(lengths(20), [5, 10, 15, 20, 30]);
        assert_eq!(lengths(12), [5, 10, 12, 15, 20, 30]);
    }
}
