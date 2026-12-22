//! The aid that fades (design §4.2), pure: how strong the falling notes are, from the ladder's step
//! being played, and what a strength does to a note.
//!
//! - **The steps with the wait** have the notes whole: they are where the keys are learnt. Each
//!   step after them is weaker, and the last has none: the score alone is played.
//! - **Weaker** is fainter and later: a note takes less of its colour, and shows when it is nearer
//!   the keys. Its length never changes, as it says how long the key is held. As it comes in it is
//!   seen through, so that it takes nothing away from what is behind it before it is there.
//! - **Out of the ladder**, or with no score on screen to read instead, the notes are whole.

/// The notes as they are without a ladder.
pub const FULL: f32 = 1.;

/// The switch that has the notes whole on a step that fades them, as the play screen shows it and
/// the help names it.
pub const BRING_BACK: &str = "Bring the notes back (n)";

/// The strength of each step of the ladder (`ladder.rs`), the first one first.
const STRENGTHS: [f32; crate::ladder::STEPS.len()] = [FULL, FULL, FULL, 0.8, 0.6, 0.45, 0.3, 0.];

/// How much of the time a note is shown it takes to come in, once the notes are weaker: it would
/// jump into the middle of the area otherwise.
const COMING: f64 = 0.15;

/// The strength of the falling notes at `step`, by its place in the ladder's steps.
pub fn of_step(step: usize) -> f32 {
    STRENGTHS.get(step).copied().unwrap_or(FULL)
}

/// The strength of the falling notes, `score` whether one is on screen with them; `step` the
/// ladder's being played, none out of it; `back` whether the player brought the notes back.
pub fn strength(score: bool, step: Option<usize>, back: bool) -> f32 {
    match step {
        Some(step) if score && !back => of_step(step),
        _ => FULL,
    }
}

/// How a note is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    /// How much of its colours it has, over the ground's.
    pub color: f32,
    /// How much it covers what is behind it: 0 before it comes, 1 once it is there.
    pub cover: f32,
}

/// How a note due in `due_ms` shows at `strength`, where whole notes are seen `ahead_ms` before
/// they are due.
pub fn shows(strength: f32, due_ms: f64, ahead_ms: f64) -> Shows {
    let ahead_ms = ahead_ms * f64::from(strength);
    let coming = (ahead_ms - due_ms) / (ahead_ms * COMING).max(1.);
    let cover = match () {
        () if strength >= FULL => 1.,
        () if strength <= 0. => 0.,
        () => coming.clamp(0., 1.) as f32,
    };
    Shows {
        color: strength,
        cover,
    }
}

#[cfg(test)]
mod tests {
    use super::{FULL, Shows, of_step, shows, strength};
    use crate::ladder::STEPS;

    #[test]
    fn each_of_the_eight_steps_has_its_strength() {
        let steps: Vec<f32> = (0..STEPS.len()).map(of_step).collect();
        assert_eq!(steps, [1., 1., 1., 0.8, 0.6, 0.45, 0.3, 0.]);
        // Whole while the piece waits, then less at each step.
        for (step, pair) in steps.windows(2).enumerate() {
            match STEPS[step + 1].wait {
                true => assert_eq!(pair, [FULL, FULL]),
                false => assert!(pair[0] - pair[1] >= 0.14, "{pair:?}"),
            }
        }
    }

    #[test]
    fn a_piece_without_a_score_or_out_of_the_ladder_never_fades() {
        for step in 0..STEPS.len() {
            assert_eq!(strength(true, Some(step), false), of_step(step));
            assert_eq!(strength(false, Some(step), false), FULL, "no score");
            assert_eq!(strength(true, Some(step), true), FULL, "brought back");
        }
        assert_eq!(strength(true, None, false), FULL);
        assert_eq!(strength(false, None, false), FULL);
    }

    #[test]
    fn a_weaker_note_comes_later_and_fainter() {
        // Whole: as soon as it is in the area, and at once.
        let whole = Shows {
            color: FULL,
            cover: 1.,
        };
        assert_eq!(shows(FULL, 3_000., 3_000.), whole);
        // At 0.5: not before half the time, then more and more, in half its colour.
        assert_eq!(shows(0.5, 1_501., 3_000.).cover, 0.);
        let coming = shows(0.5, 1_400., 3_000.);
        assert!(coming.cover > 0. && coming.cover < 1., "{coming:?}");
        assert_eq!(coming.color, 0.5);
        for due in [1_200., 0., -800.] {
            assert_eq!(shows(0.5, due, 3_000.).cover, 1., "{due}");
        }
        for due in [3_000., 1., 0., -500.] {
            assert_eq!(shows(0., due, 3_000.).cover, 0., "{due}");
        }
    }
}
