//! A ring that fills, with what it counts in its middle, or a tick once it is full: today's part of
//! the daily goal. It waits to be in the kit, as `progress_bar.rs` does.

use std::f32::consts::TAU;

use gpui_design_system::{Icon, Type as _, icon, palette};
use gpui_kit::*;

/// From edge to edge, and the width of its line.
const SIZE: f32 = 58.;
const LINE: f32 = 6.;

#[derive(IntoElement)]
pub struct Ring {
    share: f32,
    count: SharedString,
    unit: SharedString,
}

impl Ring {
    /// Filled from 0 to 1; `count` and its `unit` in the middle until it is full.
    pub fn new(share: f32, count: impl Into<SharedString>, unit: impl Into<SharedString>) -> Self {
        Self {
            share: share.clamp(0., 1.),
            count: count.into(),
            unit: unit.into(),
        }
    }
}

/// Where a ring filled up to `share`, from its top and clockwise, ends: from its middle, in radii.
fn end(share: f32) -> (f32, f32) {
    let (sin, cos) = (share * TAU).sin_cos();
    (sin, -cos)
}

impl RenderOnce for Ring {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let (share, full) = (self.share, self.share >= 1.);
        let track = if full { p.ok } else { p.line2 };
        let ring = div()
            .relative()
            .flex_none()
            .size(px(SIZE))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .border(px(LINE))
                    .border_color(track),
            );
        if full {
            return ring.child(icon(Icon::Check).size(px(18.)).text_color(p.ok));
        }
        let ink = p.acc;
        let arc = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                if share <= 0. {
                    return;
                }
                let radius = px((SIZE - LINE) / 2.);
                let middle = bounds.center();
                let at = |share: f32| {
                    let (x, y) = end(share);
                    point(middle.x + radius * x, middle.y + radius * y)
                };
                let mut path = PathBuilder::stroke(px(LINE));
                path.move_to(at(0.));
                path.arc_to(point(radius, radius), px(0.), share > 0.5, true, at(share));
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
                // Its two ends are round.
                for tip in [at(0.), at(share)] {
                    let half = px(LINE / 2.);
                    let corner = point(tip.x - half, tip.y - half);
                    let dot = Bounds::new(corner, size(px(LINE), px(LINE)));
                    window.paint_quad(fill(dot, ink).corner_radii(half));
                }
            },
        )
        .absolute()
        .size_full();
        ring.child(arc).child(
            div()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .ui_text()
                .child(
                    div()
                        .text_size(px(17.))
                        .line_height(px(16.))
                        .semibold()
                        .text_color(p.text)
                        .child(self.count),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(11.))
                        .medium()
                        .text_color(p.mute)
                        .child(self.unit),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::end;

    #[test]
    fn a_ring_fills_from_its_top_clockwise() {
        for (share, at) in [
            (0., (0., -1.)),
            (0.25, (1., 0.)),
            (0.5, (0., 1.)),
            (0.75, (-1., 0.)),
        ] {
            let (x, y) = end(share);
            assert!(
                (x - at.0).abs() < 1e-5 && (y - at.1).abs() < 1e-5,
                "{share}"
            );
        }
    }
}
