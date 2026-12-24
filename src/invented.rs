//! Invented results, for the captures of what only shows with a piano. Never merged.
//!
//! `GAMME_INVENTED=best` ends a piece that was listened to on a new best score, any other value on
//! one that beats nothing.

use crate::end_page::Played;
use crate::progress::Outcome;
use crate::run_end::{Faults, Summary, rework};
use crate::stars::Feat;
use crate::tally::Standing;

/// The bars said the hardest, in the order of play.
pub const HARDEST: [usize; 2] = [5, 6];

pub fn on() -> bool {
    std::env::var_os("GAMME_INVENTED").is_some()
}

pub fn played(names: &[impl AsRef<str>]) -> Option<Played> {
    let best = std::env::var("GAMME_INVENTED").ok()? == "best";
    let missed = |measure, missed| Faults {
        measure,
        missed,
        ..Faults::default()
    };
    let hardest = vec![missed(HARDEST[0], 4), missed(HARDEST[1], 2)];
    let mut faults = hardest.clone();
    if !best {
        faults.extend([missed(10, 2), missed(14, 2)]);
    }
    let (score, before) = match best {
        true => (100_460, 80_540),
        false => (80_540, 100_460),
    };
    let summary = Summary {
        standing: Standing {
            score,
            best_combo: if best { 91 } else { 24 },
            ..Standing::default()
        },
        feat: Feat {
            speed: 50,
            accuracy: Some(if best { 93 } else { 86 }),
            waited: false,
            whole: true,
            aided: true,
            engraved: true,
        },
        both: true,
        stars: u8::from(best),
        rework: rework(&hardest, 50, &[25, 50, 75, 100]),
        missed: hardest,
        faults,
        struck: (if best { 126 } else { 122 }, 132),
    };
    let kept = Outcome {
        new_stars: false,
        new_best: best,
        counted: true,
        before: Some(before),
        stars: 1,
    };
    Some(Played::of(&summary, names, Some(&kept), 1, None))
}
