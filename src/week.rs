//! The week as it is seen: seven days, each with its name and a tick once it was played. A day
//! without one is open, whether it is to come or was not played: it is never a miss. It waits to be in
//! the kit.

use gpui_design_system::{Icon, Type as _, icon, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::surface;

/// What is said of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayMark {
    Played,
    /// The day it is, not done yet.
    Today,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeekDay {
    /// "Mon".
    pub name: &'static str,
    pub mark: DayMark,
}

#[derive(IntoElement)]
pub struct Week {
    id: SharedString,
    days: [WeekDay; 7],
}

impl Week {
    /// The week `id`, each day `<id>-<name>`.
    pub fn new(id: impl Into<SharedString>, days: [WeekDay; 7]) -> Self {
        Self {
            id: id.into(),
            days,
        }
    }
}

impl RenderOnce for Week {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let day = |WeekDay { name, mark }: WeekDay| {
            let (edge, said) = match mark {
                DayMark::Played => (p.ok, "played"),
                DayMark::Today => (p.acc, "today"),
                DayMark::Open => (p.line2, "open"),
            };
            div()
                .id(SharedString::from(format!("{}-{name}", self.id)))
                .aria_label(format!("{name}, {said}"))
                .w(px(34.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .border_2()
                        .border_color(edge)
                        .when(mark == DayMark::Played, |circle| {
                            circle
                                .bg(p.ok)
                                .child(icon(Icon::Check).text_color(surface(&p)))
                        }),
                )
                .child(
                    div()
                        .ui_text()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(match mark {
                            DayMark::Today => p.text,
                            _ => p.mute,
                        })
                        .child(name),
                )
                .test_support()
        };
        div()
            .id(self.id.clone())
            .flex_none()
            .flex()
            .gap(px(8.))
            .children(self.days.map(day))
            .test_support()
    }
}
