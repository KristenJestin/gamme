//! `ProgressBar`: how far something is, as a thin bar that fills. It is waiting to be in the kit:
//! it is drawn with the kit's colours and knows nothing of what it measures.

use gpui_design_system::palette;
use gpui_kit::*;

#[derive(IntoElement)]
pub struct ProgressBar {
    id: ElementId,
    label: SharedString,
    share: f32,
}

impl ProgressBar {
    /// `label` says what is measured (its accessible name); `share` is how much is done, from 0
    /// to 1.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, share: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            share: share.clamp(0., 1.),
        }
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id(self.id)
            .aria_label(self.label)
            .w_full()
            .h(px(4.))
            .rounded(px(2.))
            .overflow_hidden()
            .bg(p.line2)
            .child(
                div()
                    .h_full()
                    .w(relative(self.share))
                    .rounded(px(2.))
                    .bg(p.acc),
            )
    }
}
