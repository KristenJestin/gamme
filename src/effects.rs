//! Hit effects for the judgements (#48), "Light and sparks" on screen, one switch, on until the player
//! turns it off: what each effect is, how strong it is, and how it is drawn over the falling notes and the keyboard
//! (`falling.rs`), in light and round sparks of Nocturne's colours, from the edge of the keys.
//!
//! - **Perfect**: the key whitens under a column of light, sparks burst from it (fewer for good
//!   and late, in their colour), its word pops up and falls back.
//! - **Held** (`hold.rs`): while a right key is held and earns its bonus, the column of light stays over it,
//!   fainter, in the colour of its note held. Still, it asks for no frame of its own.
//! - **Keys in a row**: at each step (10, 25, 50...) a wave runs along the keys from their middle; the
//!   count is beside the sentence (`play_view.rs`), never over the notes. From the third on, each lights the edge of the keys, more as the row grows.
//! - **Wrong and missed**: nothing. The key's colour and its word say it (`falling.rs`), and the row's
//!   light goes: a row that ends is no punishment.
//! - **Keys**: a key the player strikes springs back once before it settles, and puffs.
//!
//! Every effect is a pure function of what is on screen already and of its age: the flashes
//! (`flash.rs`), the keys struck (`keyboard.rs`) and the frame's instant. Nothing is simulated,
//! kept or allocated from one frame to the next, and nothing here reaches the clock, the judge or
//! the audio. The quads of a frame are at most [`MOST`], the newest judgements served first. Each
//! effect plays once, within the life of its flash ([`crate::flash::FLASH`]) or of its row ([`ROW`]), which already have
//! the play screen draw every frame; a key struck asks for its own frames ([`moving`]).

use std::time::Instant;

use gpui_design_system::color::hex;
use gpui_kit::{App, Global, Hsla, linear_color_stop, linear_gradient};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::config;
use crate::falling::{LIP, Layout, Rect, Shape, held_color};
use crate::flash::{Flash, Flashes, Inks, ROW};
use crate::judge::Grade;
use crate::keyboard::{Keyboard, Lights};
use crate::theme;

/// The most quads the effects add to a frame, but for the keys' own.
pub const MOST: usize = 400;

/// How fast what is thrown up falls back, in pixels per second, per second.
const GRAVITY: f32 = 440.;

/// How strong the effects are; off, nothing of them is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strength {
    #[default]
    Off,
    Light,
    Medium,
    Strong,
}

impl Strength {
    pub const ALL: [Strength; 4] = [
        Strength::Off,
        Strength::Light,
        Strength::Medium,
        Strength::Strong,
    ];

    /// What is kept in the settings file, and what `gamme effects --strength` takes.
    pub fn id(self) -> &'static str {
        match self {
            Strength::Off => "off",
            Strength::Light => "light",
            Strength::Medium => "medium",
            Strength::Strong => "strong",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|strength| strength.id() == id)
    }
}

/// One effect. The settings page once left each out on its own: what was chosen there still holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Perfect, and any right key held: light on the key.
    Glow,
    /// Perfect, good, late: sparks.
    Burst,
    /// Perfect: the word pops.
    Pop,
    /// In a row: a wave on the keys.
    Wave,
    /// In a row: the edge of the keys lights up.
    Edge,
    /// Keys: a small bounce.
    Bounce,
    /// Keys: a puff.
    Puff,
}

/// Those there are no more, which a kept choice may leave out: it is written back with them. Their bits
/// follow those of [`Effect::ALL`].
const GONE: [&str; 4] = ["counter", "shake", "mist", "dust"];

impl Effect {
    /// By kind: perfect, keys in a row, keys.
    pub const ALL: [Effect; 7] = [
        Effect::Glow,
        Effect::Burst,
        Effect::Pop,
        Effect::Wave,
        Effect::Edge,
        Effect::Bounce,
        Effect::Puff,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Effect::Glow => "glow",
            Effect::Burst => "burst",
            Effect::Pop => "pop",
            Effect::Wave => "wave",
            Effect::Edge => "edge",
            Effect::Bounce => "bounce",
            Effect::Puff => "puff",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.id() == id)
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// The bits of every effect there is.
const EVERY: u16 = (1 << Effect::ALL.len()) - 1;

/// The effects chosen: how strong, and which are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effects {
    pub strength: Strength,
    /// How strong they are once turned on again.
    back: Strength,
    without: u16,
}

impl Default for Effects {
    /// Those of a player who never chose.
    fn default() -> Self {
        Self::new(Strength::Medium)
    }
}

impl Global for Effects {}

impl Effects {
    pub fn new(strength: Strength) -> Self {
        Self {
            strength,
            back: match strength {
                Strength::Off => Strength::Medium,
                strength => strength,
            },
            without: 0,
        }
    }

    /// Whether any is drawn: what the switch shows.
    pub fn on(self) -> bool {
        self.strength != Strength::Off && self.without & EVERY != EVERY
    }

    /// The switch turned on or off. Turned on, they are as strong as they were, without those left
    /// out; when all were, with every one: a switch that is on shows something.
    pub fn switched(self, on: bool) -> Self {
        match on {
            true => Self {
                strength: self.back,
                without: match self.without & EVERY {
                    EVERY => self.without & !EVERY,
                    _ => self.without,
                },
                ..self
            },
            false => Self {
                strength: Strength::Off,
                ..self
            },
        }
    }

    /// `effect` alone.
    pub fn only(self, effect: Effect) -> Self {
        Self {
            without: EVERY & !effect.bit(),
            ..self
        }
    }

    /// `effect` left out, or taken back.
    #[cfg(test)]
    pub fn toggled(self, effect: Effect) -> Self {
        Self {
            without: self.without ^ effect.bit(),
            ..self
        }
    }

    /// Whether `effect` is among those chosen, whatever the strength.
    pub fn chosen(self, effect: Effect) -> bool {
        self.without & effect.bit() == 0
    }

    fn draws(self, effect: Effect) -> bool {
        self.strength != Strength::Off && self.chosen(effect)
    }

    /// The value of the strength chosen, from those of light, medium and strong.
    fn level<T>(self, [light, medium, strong]: [T; 3]) -> T {
        match self.strength {
            Strength::Off | Strength::Light => light,
            Strength::Medium => medium,
            Strength::Strong => strong,
        }
    }

    /// How much of white the key of `flash` takes over its colour at `now`: a perfect's first
    /// moment, unless the key lit up just before.
    pub fn heat(self, flash: &Flash, now: Instant) -> f32 {
        let ms = flash.ms(now);
        if !flash.light || ms >= 90. || !self.draws(Effect::Glow) {
            return 0.;
        }
        self.level([0.25, 0.45, 0.65]) * (1. - ms / 90.)
    }

    /// Whether a note glows while its key is held.
    pub fn glows(self) -> bool {
        self.draws(Effect::Glow)
    }

    /// How many pixels a key held down stands above its lowest, `ms` after it was struck: it goes
    /// down at once, springs back, and settles.
    pub fn bounce(self, ms: Option<f32>) -> f32 {
        let Some(ms) = ms.filter(|_| self.draws(Effect::Bounce)) else {
            return 0.;
        };
        let (from, to, lift) = self.level([(40., 80., 2.), (40., 110., 2.), (35., 110., LIP)]);
        if (from..to).contains(&ms) { lift } else { 0. }
    }

    /// How far the word of `flash` has risen at `now`, in [`crate::flash::RISE`]s: a perfect's
    /// pops up and falls back, the others rise as they fade.
    pub fn rise(self, flash: &Flash, now: Instant) -> f32 {
        if flash.grade != Grade::Perfect || !self.draws(Effect::Pop) {
            return flash.rise(now);
        }
        self.level([0.75, 1.25, 2.]) * pop(flash.ms(now))
    }
}

/// The settings' `effects`: `{"strength": "medium", "without": ["wave"]}`, and turned off,
/// `{"strength": "off", "without": ["wave"], "back": "strong"}`, `back` left out when it is medium.
#[derive(Serialize)]
struct Kept {
    strength: &'static str,
    without: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    back: Option<&'static str>,
}

impl Serialize for Effects {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let ids = Effect::ALL.map(Effect::id);
        let left_out = |(at, _): &(usize, &'static str)| self.without & (1 << at) != 0;
        let off = self.strength == Strength::Off && self.back != Strength::Medium;
        Kept {
            strength: self.strength.id(),
            without: ids
                .into_iter()
                .chain(GONE)
                .enumerate()
                .filter(left_out)
                .map(|(_, id)| id)
                .collect(),
            back: off.then(|| self.back.id()),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Effects {
    /// What this version does not know (a strength, an effect, another type) is left aside: the
    /// default, and nothing left out. The rest of the settings is read all the same.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let kept = Value::deserialize(deserializer)?;
        let strength = |key: &str| Strength::from_id(kept.get(key)?.as_str()?);
        let chosen = strength("strength").map_or_else(Self::default, Self::new);
        let back = strength("back")
            .filter(|&back| chosen.strength == Strength::Off && back != Strength::Off);
        let ids = Effect::ALL.map(Effect::id);
        let bit = |id: &Value| {
            let mut known = ids.into_iter().chain(GONE);
            let id = id.as_str()?;
            Some(1 << known.position(|known| known == id)?)
        };
        let without = kept
            .get("without")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(bit)
            .fold(0, |without: u16, bit: u16| without | bit);
        // Every one of the version that had no light at the edge, which it could not leave out.
        let edge = Effect::Edge.bit();
        let without = match (without | edge) & EVERY {
            EVERY => without | edge,
            _ => without,
        };
        Ok(Self {
            back: back.unwrap_or(chosen.back),
            without,
            ..chosen
        })
    }
}

/// The effects the falling notes are drawn with: those chosen, but none where motion is reduced. The
/// words and the points stay, and the choice too.
pub fn shown(cx: &App) -> Effects {
    match cx.reduce_motion() {
        true => Effects::new(Strength::Off),
        false => current(cx),
    }
}

/// The effects chosen: none until the settings are read.
pub fn current(cx: &App) -> Effects {
    known(cx).unwrap_or(Effects::new(Strength::Off))
}

/// The effects chosen, once the settings are read, or changed since on the play screen.
pub fn known(cx: &App) -> Option<Effects> {
    cx.try_global::<Effects>().copied()
}

/// Uses `effects` from now on, unless they are used already.
pub fn take(effects: Effects, cx: &mut App) {
    if known(cx) != Some(effects) {
        cx.set_global(effects);
        // Nothing looks at the global but the next paint, which may be long to come.
        cx.refresh_windows();
    }
}

/// Uses the effects the settings keep, read off the main thread; but not over a choice made meanwhile.
pub fn restore(cx: &mut App) {
    cx.spawn(async move |cx| {
        let kept = cx
            .background_executor()
            .spawn(async { config::load().0.effects })
            .await;
        cx.update(|cx| {
            if known(cx).is_none() {
                take(kept, cx);
            }
        });
    })
    .detach();
}

/// How high something popped is `ms` after it popped, 1 at its highest: up fast, then falling.
fn pop(ms: f32) -> f32 {
    const UP: f32 = 90.;
    const DOWN: f32 = 170.;
    if ms < UP {
        let left = 1. - ms / UP;
        1. - left * left
    } else if ms < UP + DOWN {
        let fallen = (ms - UP) / DOWN;
        1. - fallen * fallen
    } else {
        0.
    }
}

/// How opaque something is at `age`, 0 to 1 of its life: it fades faster toward its end.
fn fade(age: f32) -> f32 {
    1. - age * age
}

/// A number from 0 to 1, always the same for the same `seed` and `n`: what a particle is thrown
/// with, so that it needs no memory of its own.
fn roll(seed: u32, n: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B1) ^ n.wrapping_mul(0x85EB_CA77);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x >> 8) as f32 / (1 << 24) as f32
}

/// [`ROW`] in ms.
const ROW_MS: f32 = ROW.as_millis() as f32;

/// How bright the light over a key held is, beside that of a perfect's first moment.
const HELD: f32 = 0.6;

/// How long a key struck moves and puffs, in ms.
const STRUCK_MS: f32 = 220.;

/// Whether a key of `keyboard` struck lately still moves at `now`: frames are wanted until none
/// does. The judgements' effects end with their flashes, which ask for theirs.
pub fn moving(effects: Effects, keyboard: Keyboard, lights: &Lights, now: Instant) -> bool {
    (effects.draws(Effect::Bounce) || effects.draws(Effect::Puff))
        && keyboard
            .keys()
            .any(|key| lights.struck_ms(key, now).is_some_and(|ms| ms < STRUCK_MS))
}

/// What puts the effects' shapes on the canvas: in the falling area only, at most [`MOST`].
struct Brush<'a, Q> {
    layout: &'a Layout,
    left: usize,
    quad: Q,
}

impl<Q: FnMut(Shape)> Brush<'_, Q> {
    fn put(&mut self, shape: Shape) {
        let rect = shape.rect;
        let inside = rect.x >= 0.
            && rect.y >= 0.
            && rect.x + rect.w <= self.layout.wide
            && rect.y + rect.h <= self.layout.area;
        if inside && self.left > 0 {
            self.left -= 1;
            (self.quad)(shape);
        }
    }

    /// A spark `side` pixels wide, its middle at `x` and its foot `up` over the keys.
    fn spark(&mut self, x: f32, up: f32, side: f32, color: Hsla) {
        let (x, y) = (x - side / 2., self.layout.area - side - up);
        let rect = Rect::new(x.round(), y.round(), side, side);
        self.put(Shape::round(rect, side / 2., color));
    }

    /// A column of light `high` over `key`, fainter toward its top, gone after `life` ms.
    fn column(&mut self, key: u8, ms: f32, (high, peak, life): (f32, f32, f32), color: Hsla) {
        if ms >= life {
            return;
        }
        let (x, w) = self.layout.key(key);
        let high = high.min(self.layout.area);
        let light = linear_gradient(
            180.,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color.opacity(peak * (1. - ms / life)), 1.),
        );
        let rect = Rect::new(x + 1., self.layout.area - high, (w - 1.).max(1.), high);
        self.put(Shape::plain(rect, light));
    }

    /// Sparks thrown up from the key of `flash`.
    fn burst(&mut self, effects: Effects, flash: &Flash, ms: f32, inks: &Inks) {
        let most: u32 = effects.level([6, 10, 16]);
        let count = match flash.grade {
            Grade::Perfect => most,
            Grade::Good => most / 2,
            Grade::Late => most / 4,
            Grade::Missed | Grade::Wrong => 0,
        };
        let life = effects.level([320., 420., 520.]);
        if ms >= life {
            return;
        }
        let (across, up) = effects.level([(40., 112.), (56., 144.), (80., 184.)]);
        let (x, w) = self.layout.key(flash.key);
        let t = ms / 1e3;
        let own = inks.get(flash.grade);
        for n in 0..count {
            let dice = [0, 1, 2].map(|of| roll(flash.seed, n * 3 + of));
            let from = x + w * (0.2 + 0.6 * dice[0]);
            let aside = (dice[1] - 0.5) * 2. * across;
            let speed = up * (0.6 + 0.4 * dice[2]);
            let color = match (flash.grade, n % 3) {
                (Grade::Perfect, 1) => hex(theme::ACCENT),
                (Grade::Perfect, 2) => hex(theme::SECOND),
                _ => own,
            };
            let side = match n % 4 {
                0 if effects.strength == Strength::Strong => 7.,
                3 => 3.,
                _ => 5.,
            };
            self.spark(
                from + aside * t,
                speed * t - GRAVITY / 2. * t * t,
                side,
                color.opacity(fade(ms / life)),
            );
        }
    }

    /// The edge of the keys, lit by `count` keys in a row, `ms` after the last of them.
    fn edge(&mut self, effects: Effects, count: u32, ms: f32) {
        let high = effects.level([2., 3., 4.]);
        let bright = 0.75 * count.min(10) as f32 / 10. * fade((ms / ROW_MS).min(1.));
        let left = self.layout.left.round().max(0.);
        let wide = self.layout.across().floor().min(self.layout.wide - left);
        let rect = Rect::new(left, self.layout.area - high, wide.floor(), high);
        self.put(Shape::plain(rect, hex(theme::ACCENT).opacity(bright)));
    }

    /// Sparks aside from a key just struck.
    fn puff(&mut self, effects: Effects, key: u8, ms: f32) {
        let count: u32 = effects.level([2, 4, 6]);
        let life = effects.level([140., 180., STRUCK_MS]);
        if ms >= life {
            return;
        }
        let (x, w) = self.layout.key(key);
        let t = ms / 1e3;
        for n in 0..count {
            let dice = [0, 1].map(|of| roll(u32::from(key), n * 2 + of));
            let (from, way) = if n % 2 == 0 {
                (x + 2., -1.)
            } else {
                (x + w - 2., 1.)
            };
            self.spark(
                from + way * (40. + 56. * dice[0]) * t,
                (32. + 32. * dice[1]) * t - GRAVITY / 2. * t * t,
                3.,
                hex(theme::HIT).opacity(0.8 * fade(ms / life)),
            );
        }
    }

    /// A wave of light along the keys, from their middle to both ends, once.
    fn wave(&mut self, effects: Effects, ms: f32) {
        let life = ROW_MS;
        if ms >= life {
            return;
        }
        let (tail, high) = effects.level([(48., 3.), (80., 5.), (120., 8.)]);
        let half = (self.layout.across() / 2.).floor();
        let middle = self.layout.left + half;
        let front = ms / life * (half + tail);
        let (from, to) = ((front - tail).max(0.).round(), front.min(half).round());
        if to <= from {
            return;
        }
        let y = self.layout.area - high;
        let color = hex(theme::ACCENT);
        let (faint, bright) = (color.opacity(0.), color.opacity(0.9));
        for (x, [left, right]) in [
            (middle + from, [faint, bright]),
            (middle - to, [bright, faint]),
        ] {
            let light = linear_gradient(
                90.,
                linear_color_stop(left, 0.),
                linear_color_stop(right, 1.),
            );
            let rect = Rect::new(x, y, to - from, high);
            self.put(Shape::round(rect, high / 2., light));
        }
    }
}

/// Draws the effects of `flashes` and of the keys struck at `now` over the falling notes, through
/// `quad`, and says how many quads it took. What moves the keys and the words is asked of
/// [`Effects`] by who draws them.
pub fn draw(
    effects: Effects,
    flashes: &Flashes,
    lights: &Lights,
    now: Instant,
    layout: &Layout,
    inks: &Inks,
    quad: impl FnMut(Shape),
) -> usize {
    if effects.strength == Strength::Off {
        return 0;
    }
    let mut brush = Brush {
        layout,
        left: MOST,
        quad,
    };
    if let Some((count, at)) = flashes.row(now).filter(|_| effects.draws(Effect::Edge)) {
        let ms = now.saturating_duration_since(at).as_secs_f32() * 1e3;
        brush.edge(effects, count, ms);
    }
    if let Some(at) = flashes.step(now).filter(|_| effects.draws(Effect::Wave)) {
        let ms = now.saturating_duration_since(at).as_secs_f32() * 1e3;
        brush.wave(effects, ms);
    }
    // How high the light over a key is, how bright, and how long it lasts.
    let light = effects.level([(24., 0.35, 160.), (40., 0.5, 220.), (64., 0.65, 280.)]);
    if effects.glows() {
        let (high, peak, life) = light;
        for (n, held) in flashes.held().iter().enumerate() {
            // One press may hold two notes, a unison: its key has one light.
            let lit = flashes.held()[..n].iter().any(|it| it.key == held.key);
            if lit || !layout.keyboard.shows(held.key) {
                continue;
            }
            brush.column(
                held.key,
                0.,
                (high, peak * HELD, life),
                held_color(held.hand, false, inks.ground),
            );
        }
    }
    for flash in flashes.newest(now) {
        if !layout.keyboard.shows(flash.key) {
            continue;
        }
        let ms = flash.ms(now);
        match flash.grade {
            Grade::Perfect | Grade::Good | Grade::Late => {
                if flash.light && effects.draws(Effect::Glow) {
                    brush.column(flash.key, ms, light, inks.get(flash.grade));
                }
                if effects.draws(Effect::Burst) {
                    brush.burst(effects, flash, ms, inks);
                }
            }
            Grade::Wrong | Grade::Missed => {}
        }
    }
    if effects.draws(Effect::Puff) {
        for key in layout.keyboard.keys() {
            if let Some(ms) = lights.struck_ms(key, now) {
                brush.puff(effects, key, ms);
            }
        }
    }
    MOST - brush.left
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::Duration;

    use gpui_design_system::theme::Shade;
    use gpui_kit::TestAppContext;

    use crate::flash::FLASH;
    use crate::hold::Held;
    use crate::judge::{Expected, Judge, Judgement, Moment, Windows};
    use crate::tally::Tally;
    use crate::timeline::Hand;

    const MS: Duration = Duration::from_millis(1);
    const ON: [Strength; 3] = [Strength::Light, Strength::Medium, Strength::Strong];
    const GRADES: [Grade; 5] = [
        Grade::Perfect,
        Grade::Good,
        Grade::Late,
        Grade::Missed,
        Grade::Wrong,
    ];

    /// Those of a right key.
    const RIGHT: [Grade; 3] = [Grade::Perfect, Grade::Good, Grade::Late];

    #[gpui_kit::test]
    fn none_is_shown_where_motion_is_reduced_and_the_choice_stays(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Effects::default());
            assert!(shown(cx).on());
            cx.set_reduce_motion(true);
            assert!(!shown(cx).on() && current(cx).on());
        });
    }

    fn judged(grade: Grade, key: u8, at_ms: f64) -> Judgement {
        Judgement {
            grade,
            key,
            note: None,
            measure: 0,
            pass: 0,
            offset_ms: None,
            timed: true,
            speed: 1.,
            at_ms,
        }
    }

    fn layout() -> Layout {
        Layout::new(Keyboard::fit(48, 71), 290., 500.)
    }

    /// What is drawn at `now`, and that it is what `draw` counted.
    fn drawn(effects: Effects, flashes: &Flashes, lights: &Lights, now: Instant) -> Vec<Shape> {
        let inks = Inks::of(&theme::nocturne(Shade::Dark));
        let mut shapes = Vec::new();
        let count = draw(effects, flashes, lights, now, &layout(), &inks, |shape| {
            shapes.push(shape);
        });
        assert_eq!(count, shapes.len());
        shapes
    }

    #[test]
    fn nothing_is_drawn_once_they_are_off() {
        let off = Effects::default().switched(false);
        assert!(!off.on());
        let start = Instant::now();
        let lights = Lights::default();
        lights.press_at(60, start);
        let mut flashes = Flashes::default();
        flashes.add(&judged(Grade::Wrong, 66, -10.), start);
        for n in 0..10u8 {
            flashes.add(
                &judged(Grade::Perfect, 60 + n % 5, f64::from(n) * 10.),
                start,
            );
        }
        assert!(flashes.step(start).is_some());
        for ms in (0..900).step_by(10) {
            let now = start + ms * MS;
            assert!(drawn(off, &flashes, &lights, now).is_empty());
            assert_eq!(off.bounce(lights.struck_ms(60, now)), 0.);
            assert!(!moving(off, layout().keyboard, &lights, now));
            for flash in flashes.newest(now) {
                assert_eq!(off.heat(flash, now), 0.);
                assert_eq!(off.rise(flash, now), flash.rise(now));
            }
        }
    }

    #[test]
    fn a_key_held_keeps_its_light_until_it_is_let_go_and_none_with_the_effects_off() {
        let now = Instant::now();
        let (off, lights) = (Effects::default().switched(false), Lights::default());
        for strength in ON {
            let mut flashes = Flashes::default();
            for (hand, key) in [(Hand::Right, 60), (Hand::Left, 62), (Hand::Right, 200)] {
                let mut held = flashes.held().to_vec();
                held.push(Held { note: 0, key, hand });
                assert!(flashes.hold(held));
            }
            // Long after any flash, one for each key there is on the keyboard.
            let shapes = drawn(Effects::new(strength), &flashes, &lights, now);
            assert_eq!(shapes.len(), 2, "{strength:?}");
            assert!(drawn(off, &flashes, &lights, now).is_empty());
            let without = Effects::new(strength).toggled(Effect::Glow);
            assert!(drawn(without, &flashes, &lights, now).is_empty());
            flashes.hold(Vec::new());
            assert!(drawn(Effects::new(strength), &flashes, &lights, now).is_empty());
        }
    }

    #[test]
    fn a_key_held_for_two_notes_has_one_light() {
        let mut flashes = Flashes::default();
        flashes.hold(Vec::from([0, 1].map(|note| Held {
            note,
            key: 60,
            hand: Hand::Right,
        })));
        let (now, lights) = (Instant::now(), Lights::default());
        for strength in ON {
            let shapes = drawn(Effects::new(strength), &flashes, &lights, now);
            assert_eq!(shapes.len(), 1, "{strength:?}");
        }
    }

    #[test]
    fn a_wrong_key_and_a_missed_note_throw_nothing() {
        let start = Instant::now();
        for strength in ON {
            for grade in [Grade::Wrong, Grade::Missed] {
                let mut flashes = Flashes::default();
                // A long row, which it breaks.
                for n in 0..12u8 {
                    flashes.add(&judged(Grade::Good, 62, f64::from(n)), start);
                }
                let broken = start + 1_000 * MS;
                flashes.add(&judged(grade, 60, 20.), broken);
                for ms in (0..900).step_by(20) {
                    let now = broken + ms * MS;
                    let shapes = drawn(Effects::new(strength), &flashes, &Lights::default(), now);
                    assert_eq!(shapes.len(), 0, "{strength:?} {grade:?} at {ms}");
                }
            }
        }
    }

    #[test]
    fn a_row_reached_runs_along_the_keys_for_0_9_s_and_no_longer() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        for n in 0..10u8 {
            flashes.add(&judged(Grade::Perfect, 60, f64::from(n)), start);
        }
        for strength in ON {
            let wave = Effects::new(strength).only(Effect::Wave);
            let at = |ms: u32| drawn(wave, &flashes, &Lights::default(), start + ms * MS).len();
            assert!(at(50) > 0 && at(850) > 0, "{strength:?}");
            assert_eq!(at(900), 0, "{strength:?}");
        }
    }

    #[test]
    fn the_edge_of_the_keys_is_lit_more_as_the_row_grows() {
        let start = Instant::now();
        let edge = Effects::new(Strength::Medium).only(Effect::Edge);
        let mut flashes = Flashes::default();
        let mut before = 0.;
        for n in 1..=12u8 {
            flashes.add(&judged(Grade::Good, 60, f64::from(n)), start);
            let shapes = drawn(edge, &flashes, &Lights::default(), start);
            let lit = shapes.first().and_then(|shape| shape.fill.as_solid());
            let lit = lit.map_or(0., |ink| ink.a);
            match n {
                0..3 => assert!(shapes.is_empty(), "{n} in a row"),
                3..=10 => assert!(lit > before, "{n} in a row"),
                _ => assert_eq!(lit, before, "no more than at ten"),
            }
            before = lit;
        }
    }

    #[test]
    fn each_judgement_starts_its_effect_which_ends() {
        let start = Instant::now();
        for strength in ON {
            let effects = Effects::new(strength);
            for grade in RIGHT {
                let mut flashes = Flashes::default();
                flashes.add(&judged(grade, 60, 0.), start);
                let at = |ms: u32| drawn(effects, &flashes, &Lights::default(), start + ms * MS);
                assert!(!at(30).is_empty(), "{strength:?} {grade:?} starts");
                assert!(at(600).is_empty(), "{strength:?} {grade:?} ends");
            }
        }
    }

    #[test]
    fn each_effect_alone_does_something_and_is_over_with_its_flash() {
        let start = Instant::now();
        let lights = Lights::default();
        lights.press_at(60, start);
        let mut flashes = Flashes::default();
        flashes.add(&judged(Grade::Missed, 62, -2.), start);
        flashes.add(&judged(Grade::Wrong, 64, -1.), start);
        for n in 0..10u8 {
            flashes.add(&judged(Grade::Perfect, 60, f64::from(n)), start);
        }
        let does = |effects: Effects, now: Instant| {
            !drawn(effects, &flashes, &lights, now).is_empty()
                || effects.bounce(lights.struck_ms(60, now)) > 0.
                || flashes.newest(now).any(|flash| {
                    effects.heat(flash, now) > 0. || effects.rise(flash, now) != flash.rise(now)
                })
        };
        for strength in ON {
            for effect in Effect::ALL {
                let effects = Effects::new(strength).only(effect);
                assert!(does(effects, start + 50 * MS), "{strength:?} {effect:?}");
                let over = match effect {
                    Effect::Wave | Effect::Edge => ROW,
                    _ => FLASH,
                };
                assert!(!does(effects, start + over), "{strength:?} {effect:?}");
                // Left out, it is the one that is.
                let without = Effects::new(strength).toggled(effect);
                assert!(!without.draws(effect));
                assert_eq!(without.toggled(effect), Effects::new(strength));
            }
        }
    }

    #[test]
    fn the_sparks_are_bounded_and_on_whole_pixels_inside_the_falling_area() {
        let start = Instant::now();
        let layout = layout();
        let lights = Lights::default();
        let mut flashes = Flashes::default();
        // More than any hands could: every key at once, again and again.
        for n in 0..300u32 {
            let key = 48 + (n % 24) as u8;
            let grade = GRADES[n as usize % 5];
            lights.press_at(key, start);
            flashes.add(&judged(grade, key, f64::from(n)), start);
        }
        for strength in ON {
            for ms in 0..900 {
                let shapes = drawn(Effects::new(strength), &flashes, &lights, start + ms * MS);
                assert!(shapes.len() <= MOST, "{} at {ms}", shapes.len());
                for Shape { rect, .. } in shapes {
                    for value in [rect.x, rect.y, rect.w, rect.h] {
                        assert_eq!(value.fract(), 0., "{rect:?} at {ms}");
                    }
                    assert!(rect.x >= 0. && rect.x + rect.w <= layout.wide, "{rect:?}");
                    assert!(rect.y >= 0. && rect.y + rect.h <= layout.area, "{rect:?}");
                }
            }
        }
        let first = drawn(Effects::new(Strength::Strong), &flashes, &lights, start);
        assert_eq!(first.len(), MOST, "the bound was reached");
    }

    #[test]
    fn the_effects_start_at_the_edge_of_the_keys() {
        let start = Instant::now();
        let layout = layout();
        for grade in RIGHT {
            let mut flashes = Flashes::default();
            flashes.add(&judged(grade, 60, 0.), start);
            for strength in ON {
                let effects = Effects::new(strength);
                let shapes = drawn(effects, &flashes, &Lights::default(), start);
                assert!(!shapes.is_empty());
                for Shape { rect, .. } in shapes {
                    let foot = rect.y + rect.h;
                    assert_eq!(foot, layout.area, "{strength:?} {grade:?}: {rect:?}");
                }
            }
        }
    }

    #[test]
    fn a_stronger_effect_covers_more() {
        let start = Instant::now();
        for grade in RIGHT {
            let mut flashes = Flashes::default();
            flashes.add(&judged(grade, 60, 0.), start);
            let covered = |strength| {
                let now = start + 20 * MS;
                let shapes = drawn(Effects::new(strength), &flashes, &Lights::default(), now);
                shapes.iter().map(|s| s.rect.w * s.rect.h).sum::<f32>()
            };
            let [light, medium, strong] = ON.map(covered);
            assert!(light < medium && medium < strong, "{grade:?}");
        }
    }

    #[test]
    fn a_word_pops_up_and_falls_back() {
        assert_eq!((pop(0.), pop(90.), pop(260.), pop(700.)), (0., 1., 0., 0.));
        assert!(pop(45.) > 0.5 && pop(200.) < 1. && pop(200.) > 0.);
    }

    #[test]
    fn a_key_bounces_by_whole_pixels_then_is_still() {
        for strength in ON {
            let effects = Effects::new(strength);
            for ms in 0..700u16 {
                let bounce = effects.bounce(Some(f32::from(ms)));
                assert_eq!(bounce.fract(), 0.);
                assert!((0. ..=LIP).contains(&bounce));
                if ms >= 200 {
                    assert_eq!(bounce, 0., "{strength:?} at {ms}");
                }
            }
            assert_eq!(effects.bounce(None), 0., "a key never struck");
        }
    }

    #[test]
    fn a_key_struck_wants_frames_until_it_is_still() {
        let lights = Lights::default();
        let start = Instant::now();
        let keyboard = layout().keyboard;
        let on = Effects::new(Strength::Medium);
        assert!(!moving(on, keyboard, &lights, start));
        lights.press_at(60, start);
        assert!(moving(on, keyboard, &lights, start + 100 * MS));
        assert!(!moving(on, keyboard, &lights, start + 220 * MS));
        assert!(!moving(
            on.only(Effect::Burst),
            keyboard,
            &lights,
            start + 100 * MS
        ));
    }

    /// Ten notes played with a miss, a wrong key and a late one among them, each frame drawn
    /// with `effects`: what the judge said, and where the tally stands.
    fn played(effects: Effects) -> (Vec<Judgement>, crate::tally::Standing, usize) {
        let expected = (0..10u8)
            .map(|n| Expected {
                note: usize::from(n),
                key: 60 + n,
                on_ms: 500. * f64::from(n + 1),
                measure: 0,
            })
            .collect();
        let mut judge = Judge::new(expected, vec![0.], 8_000., Windows::DEFAULT, 0.);
        let struck = [
            (490, 60),
            (1_010, 61),
            (1_600, 62),
            (1_700, 80),
            (2_500, 64),
            (3_200, 65),
            (3_500, 66),
            (4_000, 67),
            (4_500, 68),
            (5_000, 69),
        ];
        let start = Instant::now();
        let (lights, mut flashes) = (Lights::default(), Flashes::default());
        let (mut told, mut quads) = (0, 0);
        for ms in (0..6_000).step_by(10) {
            let now = start + ms * MS;
            let moment = Moment {
                seeks: 0,
                ms: f64::from(ms),
                published_ms: f64::from(ms),
                speed: 1.,
                wait: false,
                playing: true,
            };
            judge.at(moment);
            for (_, key) in struck.iter().filter(|(at, _)| *at == ms) {
                lights.press_at(*key, now);
                judge.strike(*key, moment);
            }
            for judgement in &judge.run().judgements()[told..] {
                flashes.add(judgement, now);
            }
            told = judge.run().judgements().len();
            quads += drawn(effects, &flashes, &lights, now).len();
        }
        let judgements = judge.run().judgements().to_vec();
        let standing = Tally::of(&judgements).standing();
        (judgements, standing, quads)
    }

    #[test]
    fn the_judge_says_the_same_with_the_effects_on_and_off() {
        let (judgements, standing, quads) = played(Effects::new(Strength::Off));
        assert_eq!(quads, 0);
        for grade in GRADES {
            assert!(judgements.iter().any(|j| j.grade == grade), "{grade:?}");
        }
        for strength in ON {
            let (same, stands, quads) = played(Effects::new(strength));
            assert!(quads > 0);
            assert_eq!((same, stands), (judgements.clone(), standing));
        }
    }

    fn read(text: &str) -> Effects {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn who_never_chose_has_them_medium_and_who_turned_them_off_has_none() {
        assert!(Effects::default().on());
        assert_eq!(Effects::default().strength, Strength::Medium);
        let off = read(r#"{"strength":"off","without":[]}"#);
        assert!(!off.on());
        assert_eq!(off.switched(true), Effects::default());
    }

    #[test]
    fn turned_off_and_on_they_are_as_they_were_kept() {
        let kept = read(r#"{"strength":"strong","without":["wave","shake"]}"#);
        assert!(kept.on() && !kept.chosen(Effect::Wave));
        // Through the file, as from one start to the next.
        let off = read(&serde_json::to_string(&kept.switched(false)).unwrap());
        assert!(!off.on());
        assert_eq!(off.switched(true), kept);
        let json = serde_json::to_string(&off.switched(true)).unwrap();
        assert_eq!(json, r#"{"strength":"strong","without":["wave","shake"]}"#);
    }

    #[test]
    fn turned_on_when_all_were_left_out_they_are_all_there() {
        for strength in ["off", "light"] {
            let ids = serde_json::to_string(&Effect::ALL.map(Effect::id)).unwrap();
            let none = read(&format!(r#"{{"strength":"{strength}","without":{ids}}}"#));
            assert!(!none.on(), "the switch says what is seen");
            let on = none.switched(true);
            assert!(on.on() && Effect::ALL.into_iter().all(|effect| on.draws(effect)));
        }
        // As the version that let each be left out kept it: it had none at the edge of the keys.
        let before = r#"{"strength":"medium","without":["glow","burst","pop","counter","wave",
            "shake","mist","dust","bounce","puff"]}"#;
        let none = read(before);
        assert!(!none.on() && !none.draws(Effect::Edge));
        assert!(none.switched(true).draws(Effect::Glow));
    }

    #[test]
    fn the_effects_are_kept_by_their_names_and_what_is_unknown_is_the_default() {
        let chosen = Effects::new(Strength::Medium)
            .toggled(Effect::Wave)
            .toggled(Effect::Puff);
        let json = serde_json::to_string(&chosen).unwrap();
        assert_eq!(json, r#"{"strength":"medium","without":["wave","puff"]}"#);
        assert_eq!(serde_json::from_str::<Effects>(&json).unwrap(), chosen);
        for text in [
            "3",
            "null",
            "\"strong\"",
            "[]",
            "{}",
            r#"{"strength":"huge"}"#,
        ] {
            let read = serde_json::from_str::<Effects>(text).unwrap();
            assert_eq!(read, Effects::default(), "{text}");
        }
        // A later version's.
        let later = r#"{"strength":"light","without":["confetti",4,"puff"]}"#;
        assert_eq!(
            serde_json::from_str::<Effects>(later).unwrap(),
            Effects::new(Strength::Light).toggled(Effect::Puff)
        );
    }
}
