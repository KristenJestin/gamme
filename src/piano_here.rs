//! Whether a piano is connected, one answer for the window, and how it is said: the chip at the top of
//! a page, and the notice that says what can be done without one (design §8.1). The notice waits to be
//! in the kit.
//!
//! MIDI in says it when it is asked, never by itself (`midi_in.rs`): it is asked every [`EVERY`]. As the
//! window opens it has not looked at the ports yet, and none is not said before [`KNOWN`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use gpui_design_system::{Button, Type as _, hoverable, icon, palette};
use gpui_kit::*;

use crate::display::{self, Display as _, surface};
use crate::icons;
use crate::midi_in::{Attached, Keys, MidiIn, Pedal, Played};
use crate::midi_out::PortInfo;

/// How often MIDI in is asked.
const EVERY: Duration = Duration::from_millis(250);

/// How long it has to find a first piano.
const KNOWN: Duration = Duration::from_millis(750);

pub struct PianoHere {
    /// None until it is known.
    here: Option<bool>,
    _look: Task<()>,
}

struct Shared(Entity<PianoHere>);

impl Global for Shared {}

/// The window's; none in a test that has none.
pub fn current(cx: &App) -> Option<Entity<PianoHere>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// `here` is the window's from now on.
pub fn share(here: Entity<PianoHere>, cx: &mut App) {
    cx.set_global(Shared(here));
}

/// Whether a piano is connected; none while it is not known.
pub fn is_here(cx: &App) -> Option<bool> {
    current(cx).and_then(|here| here.read(cx).here)
}

impl PianoHere {
    /// `listening` says whether one is listened to now.
    pub fn new(listening: impl Fn() -> bool + 'static, cx: &mut Context<Self>) -> Self {
        let look = cx.spawn(async move |this, cx| {
            let mut waited = Duration::ZERO;
            loop {
                let here = listening();
                let known = here || waited >= KNOWN;
                let said = this.update(cx, |this, cx| {
                    if known && this.here != Some(here) {
                        this.here = Some(here);
                        cx.notify();
                    }
                });
                if said.is_err() {
                    break;
                }
                cx.background_executor().timer(EVERY).await;
                waited = (waited + EVERY).min(KNOWN);
            }
        });
        Self {
            here: None,
            _look: look,
        }
    }
}

/// Whether a key was struck since it was last asked: written on MIDI's threads, read on the window's.
#[derive(Default)]
struct Struck(AtomicBool);

impl Keys for Struck {
    fn played(&self, played: Played, _: &PortInfo) {
        if played.velocity > 0 {
            self.0.store(true, Relaxed);
        }
    }

    fn pedal(&self, _: Pedal, _: &PortInfo) {}
}

/// Hears the piano's keys for a page that only says so, for as long as it is kept, and until another
/// takes them (`MidiIn::attach`).
pub struct Ear {
    struck: Arc<Struck>,
    _attached: Attached,
}

impl Ear {
    pub fn new(midi_in: &MidiIn) -> Self {
        let struck = Arc::new(Struck::default());
        Self {
            _attached: midi_in.attach(struck.clone()),
            struck,
        }
    }

    /// Whether a key was struck since this was last asked.
    pub fn heard(&self) -> bool {
        self.struck.0.swap(false, Relaxed)
    }
}

type OnClick = Box<dyn Fn(&mut Window, &mut App)>;

/// Whether a piano is connected, at the top of a page: a dot and its words, or the dot alone where
/// there is no room (`narrow`). None while it is not known.
pub fn chip(
    narrow: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let p = palette(cx);
    let here = is_here(cx)?;
    let (words, ink) = match here {
        true => ("Piano connected", p.mute),
        false => ("No piano connected", p.wait),
    };
    let dot = div().flex_none().size(px(8.)).rounded_full();
    let dot = match here {
        true => dot.bg(p.ok),
        false => dot.border_2().border_color(p.wait),
    };
    let chip = div()
        .id("piano-chip")
        .aria_label(words)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(12.))
        .rounded_full()
        .face(display::SMALL)
        .medium()
        .whitespace_nowrap()
        .text_color(ink)
        .cursor_pointer()
        .child(dot)
        .children((!narrow).then_some(words))
        .on_click(move |_, window, cx| on_click(window, cx));
    let chip = hoverable(chip, move |chip, hover| chip.bg(p.hover.opacity(hover)));
    Some(chip.into_any_element())
}

/// Says that no piano is connected and what can be done now, with one button at most.
#[derive(IntoElement)]
pub struct NoPiano {
    words: SharedString,
    on_connect: Option<OnClick>,
}

impl NoPiano {
    /// The notice is `no-piano`, its words `no-piano-words`, its button `no-piano-connect`.
    pub fn new(
        words: impl Into<SharedString>,
        on_connect: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            words: words.into(),
            on_connect: Some(Box::new(on_connect)),
        }
    }

    /// The same without its button, on a page that leads to connecting a piano elsewhere.
    pub fn told(words: impl Into<SharedString>) -> Self {
        Self {
            words: words.into(),
            on_connect: None,
        }
    }
}

impl RenderOnce for NoPiano {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let connect = self.on_connect.map(|on_connect| {
            Button::secondary("no-piano-connect", "How to connect")
                .on_click(move |_, window, cx| on_connect(window, cx))
        });
        let words = div()
            .id("no-piano-words")
            .aria_label(self.words.clone())
            .text_color(p.mute)
            .child(self.words)
            .test_support();
        div()
            .id("no-piano")
            .aria_label("No piano connected")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(18.))
            .px(px(22.))
            .py(px(18.))
            .rounded(px(16.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .child(icon(icons::PLUG).size(px(28.)).text_color(p.wait))
            .child(
                div()
                    .flex_1()
                    .min_w(px(240.))
                    .flex()
                    .flex_col()
                    .child(div().semibold().child("No piano connected"))
                    .child(words),
            )
            .children(connect)
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{AppContext as _, TestAppContext};

    use super::{EVERY, KNOWN, PianoHere};

    #[gpui_kit::test]
    fn none_is_said_once_the_ports_were_looked_at_and_a_piano_at_once(cx: &mut TestAppContext) {
        let there = Rc::new(Cell::new(false));
        let heard = there.clone();
        let piano = cx.new(|cx| PianoHere::new(move || heard.get(), cx));
        cx.run_until_parked();
        let here = |cx: &mut TestAppContext| piano.read_with(cx, |piano, _| piano.here);
        assert_eq!(here(cx), None, "not known yet");
        for _ in 0..KNOWN.as_millis() / EVERY.as_millis() {
            cx.executor().advance_clock(EVERY);
            cx.run_until_parked();
        }
        assert_eq!(here(cx), Some(false));
        for plugged in [true, false] {
            there.set(plugged);
            cx.executor().advance_clock(EVERY);
            cx.run_until_parked();
            assert_eq!(here(cx), Some(plugged));
        }
    }
}
