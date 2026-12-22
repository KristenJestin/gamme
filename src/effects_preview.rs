//! The hit effects (`effects.rs`) seen without a keyboard: a falling-notes canvas of its own, fed
//! with fake judgements through what a real run uses (the flashes, the keys struck), and a button
//! per kind. No clock, no judge and no sound: nothing is played, nothing is kept.
//!
//! It is on the settings page, under the effects' switch, and alone in a window with
//! `gamme effects`, which can also hold one moment of one effect still, for a capture.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_design_system::{Button, palette, space};
use gpui_kit::*;

use crate::effects::{Effect, Effects, Strength};
use crate::falling::falling;
use crate::flash::Flashes;
use crate::judge::{Grade, Judgement};
use crate::keyboard::{Keyboard, Lights};
use crate::timeline::{Hand, Note, Timeline};

/// How long a fake key is held down.
const HOLD_MS: f64 = 160.;
/// The time from one fake note of the run to the next.
const STEP_MS: f64 = 220.;
/// When the first one is due.
const FIRST_MS: f64 = 800.;
/// The keys the fake run goes round.
const SCALE: [u8; 12] = [60, 62, 64, 65, 67, 69, 71, 72, 71, 69, 65, 62];

/// What is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    Judged(Grade),
    /// Ten notes in a row: the first step of the combo.
    Combo,
    /// A key struck, and not judged.
    Key,
    /// A run of notes falling, judged as they land.
    Run,
}

impl Show {
    const ALL: [(Show, &'static str, &'static str); 8] = [
        (Show::Judged(Grade::Perfect), "perfect", "Perfect"),
        (Show::Judged(Grade::Good), "good", "Good"),
        (Show::Judged(Grade::Late), "late", "Late"),
        (Show::Judged(Grade::Missed), "missed", "Missed"),
        (Show::Judged(Grade::Wrong), "wrong", "Wrong"),
        (Show::Combo, "combo", "Combo"),
        (Show::Key, "key", "Key"),
        (Show::Run, "run", "A whole run"),
    ];
}

/// `gamme effects [--show <what>] [--strength <strength>] [--only <effect>] [--at <ms>]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asked {
    pub show: Show,
    /// None: what the settings keep.
    pub effects: Option<Effects>,
    /// The one moment held still, in ms after what is shown began (a combo: after its step).
    pub at: Option<f64>,
}

impl Asked {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut asked = Self {
            show: Show::Run,
            effects: None,
            at: None,
        };
        let mut only = None;
        while let Some(arg) = args.next() {
            let value = args.next();
            let value = value.as_deref();
            match arg.as_str() {
                "--show" => {
                    asked.show = Show::ALL
                        .into_iter()
                        .find(|(_, id, _)| Some(*id) == value)
                        .map(|(show, ..)| show)
                        .ok_or("--show is perfect, good, late, missed, wrong, combo, key or run")?;
                }
                "--strength" => {
                    let strength = value
                        .and_then(Strength::from_id)
                        .ok_or("--strength is off, light, medium or strong")?;
                    asked.effects = Some(Effects::new(strength));
                }
                "--only" => {
                    let effect = value.and_then(Effect::from_id).ok_or_else(|| {
                        let ids = Effect::ALL.map(Effect::id).join(", ");
                        format!("--only is one of {ids}")
                    })?;
                    only = Some(effect);
                }
                "--at" => {
                    let ms = value
                        .and_then(|ms| ms.parse::<f64>().ok())
                        .filter(|ms| (0. ..=60_000.).contains(ms))
                        .ok_or("--at takes a number of milliseconds")?;
                    asked.at = Some(ms);
                }
                other => return Err(format!("unknown argument {other} (see gamme --help)")),
            }
        }
        if let Some(effect) = only {
            let effects = asked.effects.ok_or("--only needs --strength")?;
            asked.effects = Some(effects.only(effect));
        }
        Ok(asked)
    }
}

/// Something that happens in what is shown, `ms` after it began: a key struck, or judged, or both.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cue {
    ms: f64,
    key: u8,
    note: Option<usize>,
    grade: Option<Grade>,
}

/// The fake piece: a melody in the right hand, a note of the left under every fourth.
fn piece() -> Timeline {
    let note = |n: usize, key, hand| {
        let on_ms = FIRST_MS + n as f64 * STEP_MS;
        Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 0.8 * STEP_MS,
            hand,
            part: 0,
            measure: 0,
            element: None,
        }
    };
    let right = (0..40).map(|n| note(n, SCALE[n % SCALE.len()], Hand::Right));
    let left = (0..10).map(|n| note(n * 4, [48, 53, 55][n % 3], Hand::Left));
    let measures = (0..11)
        .map(|m| FIRST_MS + f64::from(m) * 4. * STEP_MS)
        .collect();
    Timeline::new(right.chain(left).collect(), measures, 0.)
}

/// What happens in `show`, in order.
fn cues(show: Show, piece: &Timeline) -> Vec<Cue> {
    let cue = |ms, key, grade| Cue {
        ms,
        key,
        note: None,
        grade,
    };
    match show {
        // A black key, so that its shake is seen beside those of the white ones.
        Show::Judged(Grade::Wrong) => vec![cue(0., 66, Some(Grade::Wrong))],
        Show::Judged(grade) => vec![cue(0., 64, Some(grade))],
        Show::Key => vec![cue(0., 64, None)],
        Show::Combo => (0..10u8)
            .map(|n| {
                let key = SCALE[usize::from(n)];
                cue(f64::from(n) * 110., key, Some(Grade::Perfect))
            })
            .collect(),
        Show::Run => {
            let mut cues: Vec<Cue> = piece
                .notes()
                .iter()
                .enumerate()
                .map(|(index, note)| {
                    let grade = match index {
                        36 => Grade::Missed,
                        40 => Grade::Late,
                        _ if index % 5 == 3 => Grade::Good,
                        _ => Grade::Perfect,
                    };
                    // A miss is said late, as the judge says it.
                    let late = if grade == Grade::Missed { 350. } else { 0. };
                    Cue {
                        ms: note.on_ms + late,
                        key: note.key,
                        note: Some(index),
                        grade: Some(grade),
                    }
                })
                .collect();
            let at = FIRST_MS + 33.5 * STEP_MS;
            cues.push(cue(at, 66, Some(Grade::Wrong)));
            cues.sort_by(|a, b| a.ms.total_cmp(&b.ms));
            cues
        }
    }
}

pub struct Preview {
    piece: Arc<Timeline>,
    keyboard: Keyboard,
    lights: Lights,
    flashes: Flashes,
    /// When the preview was made: the fake judgements' moments, one after the other, are counted
    /// from it, so that a combo goes on from one button to the next.
    made: Instant,
    show: Show,
    /// When what is shown began, and what is left of it.
    began: Instant,
    left: std::vec::IntoIter<Cue>,
    /// The keys held down, and until when.
    held: Vec<(u8, Instant)>,
    /// The only moment drawn, when it is held still.
    still: Option<Instant>,
    /// Alone in its window: it fills it, and its run begins again at its end.
    alone: bool,
}

impl Preview {
    /// The one of the settings page: nothing is shown until a button is pressed.
    pub fn new() -> Self {
        let piece = Arc::new(piece());
        let now = Instant::now();
        Self {
            keyboard: Keyboard::for_timeline(&piece),
            piece,
            lights: Lights::default(),
            flashes: Flashes::default(),
            made: now,
            show: Show::Key,
            began: now,
            left: Vec::new().into_iter(),
            held: Vec::new(),
            still: None,
            alone: false,
        }
    }

    /// The one `gamme effects` opens.
    pub fn alone(asked: Asked) -> Self {
        let mut preview = Self {
            alone: true,
            ..Self::new()
        };
        preview.start(asked.show, Instant::now());
        if let Some(at) = asked.at {
            preview.hold_still(at);
        }
        preview
    }

    fn start(&mut self, show: Show, now: Instant) {
        // The step is reached whatever came before, and a run counts its own.
        if matches!(show, Show::Combo | Show::Run) {
            self.flashes = Flashes::default();
        }
        self.show = show;
        self.began = now;
        self.left = cues(show, &self.piece).into_iter();
    }

    /// Everything up to `at` ms after what is shown began (after its last note, for a combo) has
    /// happened, each at its own moment, and that moment is the one drawn.
    fn hold_still(&mut self, at: f64) {
        let from = match self.show {
            Show::Combo => self.left.as_slice().last().map_or(0., |cue| cue.ms),
            _ => 0.,
        };
        let until = from + at;
        while let Some(cue) = self.left.as_slice().first().copied() {
            if cue.ms > until {
                break;
            }
            self.left.next();
            let when = self.began + Duration::from_secs_f64(cue.ms / 1e3);
            self.let_go(when);
            self.happen(cue, when);
        }
        let still = self.began + Duration::from_secs_f64(until / 1e3);
        self.let_go(still);
        self.still = Some(still);
    }

    /// `cue` happens at `now`.
    fn happen(&mut self, cue: Cue, now: Instant) {
        if cue.grade != Some(Grade::Missed) {
            self.lights.press_at(cue.key, now);
            self.held.retain(|(key, _)| *key != cue.key);
            self.held
                .push((cue.key, now + Duration::from_secs_f64(HOLD_MS / 1e3)));
        }
        if let Some(grade) = cue.grade {
            let judgement = Judgement {
                grade,
                key: cue.key,
                note: cue.note,
                measure: 0,
                pass: 0,
                offset_ms: None,
                timed: true,
                speed: 1.,
                at_ms: now.saturating_duration_since(self.made).as_secs_f64() * 1e3,
            };
            self.flashes.add(&judgement, now);
        }
    }

    /// Lets go the keys held until `now` or before.
    fn let_go(&mut self, now: Instant) {
        let lights = &self.lights;
        self.held.retain(|(key, until)| {
            let held = *until > now;
            if !held {
                lights.release(*key);
            }
            held
        });
    }

    fn ms(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.began).as_secs_f64() * 1e3
    }

    /// Brings what is shown to `now`; whether anything moves still.
    fn advance(&mut self, now: Instant) -> bool {
        self.let_go(now);
        while let Some(cue) = self.left.as_slice().first().copied() {
            if cue.ms > self.ms(now) {
                break;
            }
            self.left.next();
            self.happen(cue, now);
        }
        let falling = self.show == Show::Run && self.ms(now) < self.piece.duration_ms() + 500.;
        if self.alone && self.show == Show::Run && !falling {
            self.start(Show::Run, now);
            return true;
        }
        falling
            || !self.left.as_slice().is_empty()
            || !self.held.is_empty()
            || self.flashes.any(now)
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = self.still.unwrap_or_else(Instant::now);
        if self.still.is_none() && self.advance(now) {
            window.request_animation_frame();
        }
        let position = match self.show {
            Show::Run => self.ms(now),
            _ => 0.,
        };
        let notes = falling(
            self.piece.clone(),
            self.keyboard,
            position,
            self.lights.clone(),
            self.flashes.clone(),
            now,
            &p,
        );
        let buttons = Show::ALL.map(|(show, id, name)| {
            Button::secondary(ElementId::Name(format!("effects-{id}").into()), name).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.still = None;
                    this.start(show, Instant::now());
                    cx.notify();
                }),
            )
        });
        let canvas = div().w_full().child(notes);
        let canvas = match self.alone {
            true => canvas.flex_1().min_h_0(),
            false => canvas.flex_none().h(px(320.)),
        };
        let column = div().flex().flex_col().gap(space::MD);
        let column = match self.alone {
            true => column.size_full().p(space::LG).bg(p.bg),
            false => column.w_full(),
        };
        column
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap(space::SM)
                    .children(buttons),
            )
            .child(canvas)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::time::{Duration, Instant};

    use super::{Asked, Preview, Show, cues, piece};
    use crate::effects::{Effect, Effects, Strength};
    use crate::judge::Grade;

    fn parse(line: &str) -> Result<Asked, String> {
        Asked::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn what_is_shown_is_asked_by_name() {
        let plain = parse("").unwrap();
        assert_eq!(
            (plain.show, plain.effects, plain.at),
            (Show::Run, None, None)
        );
        let still = parse("--show wrong --strength strong --only shake --at 60").unwrap();
        assert_eq!(still.show, Show::Judged(Grade::Wrong));
        let shake = Effects::new(Strength::Strong).only(Effect::Shake);
        assert_eq!((still.effects, still.at), (Some(shake), Some(60.)));
        for bad in [
            "--show",
            "--show all",
            "--strength huge",
            "--only shake",
            "--strength light --only confetti",
            "--at soon",
            "--at -1",
            "--loud",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_moment_held_still_has_what_happened_before_it() {
        let shown = |line: &str| Preview::alone(parse(line).unwrap());
        let perfect = shown("--show perfect --at 50");
        let now = perfect.still.unwrap();
        assert!(perfect.flashes.any(now) && perfect.lights.lit(64));
        let ms = perfect.lights.struck_ms(64, now).unwrap();
        assert!((ms - 50.).abs() < 1., "{ms}");
        // The combo's moments are its step's.
        let combo = shown("--show combo --at 100");
        let now = combo.still.unwrap();
        let step = combo.flashes.step(now).unwrap();
        assert_eq!(step.text, "combo 10");
        assert_eq!(now - step.at, Duration::from_millis(100));
        // A key judged missed was not struck.
        assert!(!shown("--show missed --at 50").lights.lit(64));
    }

    #[test]
    fn what_is_shown_comes_to_an_end() {
        let mut preview = Preview::new();
        let start = Instant::now();
        assert!(!preview.advance(start));
        for (show, ..) in Show::ALL {
            preview.start(show, start);
            assert!(preview.advance(start), "{show:?}");
            // What was left happens at once, then fades.
            preview.advance(start + Duration::from_secs(60));
            assert!(
                !preview.advance(start + Duration::from_secs(120)),
                "{show:?}"
            );
        }
    }

    #[test]
    fn the_run_shows_every_grade_and_two_steps_of_the_combo() {
        let cues = cues(Show::Run, &piece());
        for grade in [
            Grade::Perfect,
            Grade::Good,
            Grade::Late,
            Grade::Missed,
            Grade::Wrong,
        ] {
            assert!(cues.iter().any(|cue| cue.grade == Some(grade)), "{grade:?}");
        }
        let mut preview = Preview::new();
        let start = Instant::now();
        let mut steps = Vec::new();
        preview.start(Show::Run, start);
        for ms in (0..10_000).step_by(10) {
            let now = start + Duration::from_millis(ms);
            preview.advance(now);
            if let Some(step) = preview.flashes.step(now)
                && steps.last() != Some(&step.text)
            {
                steps.push(step.text);
            }
        }
        assert_eq!(steps, ["combo 10", "combo 25"]);
    }
}
