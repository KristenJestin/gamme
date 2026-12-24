//! How a written note is said, pure: its name ("F♯", or "fa♯"), its place on the staff ("on the top
//! line"), and how far the key struck for it was from its own. For the warm-up (`warm_up.rs`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::keyboard::is_black;

/// The keys of the letters C to B above their C.
const KEYS: [i16; 7] = [0, 2, 4, 5, 7, 9, 11];

/// How the notes are named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteNames {
    /// C D E.
    #[default]
    Letters,
    /// do ré mi.
    Syllables,
}

impl NoteNames {
    /// In the order the settings page lists them.
    pub const ALL: [NoteNames; 2] = [NoteNames::Letters, NoteNames::Syllables];

    /// What is kept in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            NoteNames::Letters => "letters",
            NoteNames::Syllables => "syllables",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            NoteNames::Letters => "C D E",
            NoteNames::Syllables => "do ré mi",
        }
    }

    fn of(self, letter: u8) -> &'static str {
        let names = match self {
            NoteNames::Letters => ["C", "D", "E", "F", "G", "A", "B"],
            NoteNames::Syllables => ["do", "ré", "mi", "fa", "sol", "la", "si"],
        };
        names[usize::from(letter) % 7]
    }
}

impl Serialize for NoteNames {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for NoteNames {
    /// Names this version does not know are the default: the file is still read.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let kept = serde_json::Value::deserialize(deserializer)?;
        let known = |names: &NoteNames| kept.as_str() == Some(names.id());
        Ok(Self::ALL.into_iter().find(known).unwrap_or_default())
    }
}

/// A note by its letter and its accidental.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pitch {
    /// 0 (C) to 6 (B).
    pub letter: u8,
    /// How many keys its accidental moves it: -2 (a double flat) to 2.
    pub alter: i8,
    /// The octave it sounds in; 4 starts at the middle C.
    pub octave: i16,
}

impl Pitch {
    /// The note of `letter` and `alter` that `key` plays; none when it plays no such note.
    pub fn of(letter: u8, alter: i8, key: u8) -> Option<Self> {
        let natural = i16::from(key) - i16::from(alter);
        let above = KEYS.get(usize::from(letter))?;
        (natural.rem_euclid(12) == *above).then_some(Self {
            letter,
            alter,
            octave: natural.div_euclid(12) - 1,
        })
    }

    /// The note a key is named by alone; a black one by its flat when `flats`, else its sharp.
    fn of_key(key: u8, flats: bool) -> Self {
        let alter = match (is_black(key), flats) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => -1,
        };
        let natural = i16::from(key) - i16::from(alter);
        let letter = KEYS
            .iter()
            .position(|&above| above == natural.rem_euclid(12));
        Self {
            letter: letter.unwrap_or(0) as u8,
            alter,
            octave: natural.div_euclid(12) - 1,
        }
    }

    /// Its place among the white keys.
    fn step(self) -> i16 {
        self.octave * 7 + i16::from(self.letter)
    }

    pub fn name(self, names: NoteNames) -> String {
        let accidental = match self.alter {
            2 => "\u{266f}\u{266f}",
            1 => "\u{266f}",
            -1 => "\u{266d}",
            -2 => "\u{266d}\u{266d}",
            _ => "",
        };
        format!("{}{accidental}", names.of(self.letter))
    }
}

/// The name of a key alone, a black one by its sharp.
pub fn key_name(key: u8, names: NoteNames) -> String {
    Pitch::of_key(key, false).name(names)
}

/// Where the accidental of a note comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accidental {
    /// Written before the note.
    Written,
    /// The key signature's.
    Signature,
    /// An earlier note's of its measure.
    Carried,
}

/// Where a note is on a staff of five lines, `steps` above its bottom line: 0 on it, 1 in the space
/// over it.
pub fn place(steps: i16) -> String {
    const NTH: [&str; 5] = ["bottom", "2nd", "middle", "4th", "top"];
    const SPACES: [&str; 4] = ["bottom", "2nd", "3rd", "top"];
    match steps {
        0..=8 if steps % 2 == 0 => format!("on the {} line", NTH[steps as usize / 2]),
        0..=8 => format!("in the {} space", SPACES[steps as usize / 2]),
        -1 => "just under the staff".to_owned(),
        9 => "just above the staff".to_owned(),
        _ => {
            let (away, side, beside) = match steps < 0 {
                true => (-steps, "below", "under"),
                false => (steps - 8, "above", "over"),
            };
            let line = match away / 2 {
                1 => "1st".to_owned(),
                2 => "2nd".to_owned(),
                3 => "3rd".to_owned(),
                n => format!("{n}th"),
            };
            match away % 2 {
                0 => format!("on the {line} ledger line {side}"),
                _ => format!("just {beside} the {line} ledger line {side}"),
            }
        }
    }
}

/// How many steps `struck` is above `asked` (below when negative), and its name: where the staff
/// shows it.
pub fn struck_above(asked: Pitch, struck: u8) -> i16 {
    Pitch::of_key(struck, asked.alter < 0).step() - asked.step()
}

/// What is said of `struck`, struck where `asked` (played by `key`) was to be: "That was F" and how
/// far it was. `accidental` is where that of `asked` comes from.
pub fn fault(
    asked: Pitch,
    key: u8,
    accidental: Accidental,
    struck: u8,
    names: NoteNames,
) -> String {
    let was = Pitch::of_key(struck, asked.alter < 0);
    let said = format!("That was {}", was.name(names));
    let steps = was.step() - asked.step();
    if steps == 0 {
        let sign = match asked.alter {
            2 => "double sharp",
            1 => "sharp",
            -1 => "flat",
            -2 => "double flat",
            _ => return format!("{said}, the black key beside it."),
        };
        return match accidental {
            Accidental::Written => format!("{said}. There is a {sign} before the note."),
            Accidental::Signature => {
                format!("{said}. The key signature has {}.", asked.name(names))
            }
            Accidental::Carried => {
                format!("{said}. The {sign} earlier in the measure still counts.")
            }
        };
    }
    let way = if struck < key { "low" } else { "high" };
    let apart = i16::from(struck.abs_diff(key));
    if apart % 12 == 0 {
        let how = if apart == 12 { "an octave" } else { "octaves" };
        return format!("{said}, {how} too {way}.");
    }
    let far = match steps.unsigned_abs() {
        1 => "one step",
        2 => "two steps",
        3 => "three steps",
        4 => "four steps",
        5 => "five steps",
        6 => "six steps",
        7 => "about an octave",
        _ => "more than an octave",
    };
    format!("{said}, {far} too {way}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LETTERS: NoteNames = NoteNames::Letters;

    fn said(letter: u8, alter: i8, key: u8, accidental: Accidental, struck: u8) -> String {
        let asked = Pitch::of(letter, alter, key).unwrap();
        fault(asked, key, accidental, struck, LETTERS)
    }

    #[test]
    fn a_note_is_named_in_letters_or_in_syllables() {
        let sharp = Pitch::of(3, 1, 78).unwrap();
        assert_eq!(sharp.name(LETTERS), "F\u{266f}");
        assert_eq!(sharp.name(NoteNames::Syllables), "fa\u{266f}");
        let flat = Pitch::of(6, -1, 70).unwrap();
        assert_eq!(flat.name(LETTERS), "B\u{266d}");
        assert_eq!(flat.name(NoteNames::Syllables), "si\u{266d}");
        assert_eq!(NoteNames::default(), LETTERS);
    }

    #[test]
    fn a_note_is_the_key_it_is_written_for_or_none() {
        // B sharp sounds as the C above it, in the octave of its B.
        assert_eq!(Pitch::of(6, 1, 72).unwrap().octave, 4);
        assert_eq!(Pitch::of(0, -1, 71).unwrap().octave, 5);
        // An instrument that sounds elsewhere than it is written.
        assert_eq!(Pitch::of(0, 0, 70), None);
        assert_eq!(Pitch::of(9, 0, 70), None);
    }

    #[test]
    fn a_place_is_said_on_the_staff_and_off_it() {
        for (steps, said) in [
            (0, "on the bottom line"),
            (1, "in the bottom space"),
            (4, "on the middle line"),
            (7, "in the top space"),
            (8, "on the top line"),
            (9, "just above the staff"),
            (-1, "just under the staff"),
            (-2, "on the 1st ledger line below"),
            (-3, "just under the 1st ledger line below"),
            (10, "on the 1st ledger line above"),
            (13, "just over the 2nd ledger line above"),
            (16, "on the 4th ledger line above"),
        ] {
            assert_eq!(place(steps), said, "{steps}");
        }
    }

    #[test]
    fn a_wrong_key_says_how_far_it_was() {
        use Accidental::{Carried, Signature, Written};
        for (letter, alter, key, accidental, struck, wanted) in [
            (1, 0, 74, Written, 72, "That was C, one step too low."),
            (1, 0, 74, Written, 79, "That was G, three steps too high."),
            (1, 0, 74, Written, 62, "That was D, an octave too low."),
            (1, 0, 74, Written, 98, "That was D, octaves too high."),
            (
                1,
                0,
                74,
                Written,
                52,
                "That was E, more than an octave too low.",
            ),
            (
                3,
                0,
                77,
                Written,
                78,
                "That was F\u{266f}, the black key beside it.",
            ),
            (
                3,
                1,
                78,
                Signature,
                77,
                "That was F. The key signature has F\u{266f}.",
            ),
            (
                3,
                1,
                78,
                Written,
                77,
                "That was F. There is a sharp before the note.",
            ),
            (
                6,
                -1,
                70,
                Carried,
                71,
                "That was B. The flat earlier in the measure still counts.",
            ),
            // A black key takes the name the note's own accidental calls for.
            (
                6,
                -1,
                70,
                Signature,
                68,
                "That was A\u{266d}, one step too low.",
            ),
            (
                3,
                1,
                78,
                Signature,
                80,
                "That was G\u{266f}, one step too high.",
            ),
        ] {
            assert_eq!(said(letter, alter, key, accidental, struck), wanted);
        }
    }

    #[test]
    fn the_names_are_kept_by_their_id_and_unknown_ones_are_letters() {
        for names in NoteNames::ALL {
            let json = serde_json::to_string(&names).unwrap();
            assert_eq!(serde_json::from_str::<NoteNames>(&json).unwrap(), names);
        }
        for text in ["\"numbers\"", "3", "null", "[1]", "{\"a\":1}"] {
            let read = serde_json::from_str::<NoteNames>(text).unwrap();
            assert_eq!(read, LETTERS, "{text}");
        }
    }
}
