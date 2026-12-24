//! The one sentence of the play screen (design §8.1): what to do now, and the line under it. Pure: it
//! is told what the screen knows ([`Now`]), and gives the words and which of them are coloured.
//!
//! - One sentence at a time, the largest text of the screen. The game's figures are never in it.
//! - Without a piano, or while a part is heard first, nothing is asked: it says what is played, and the
//!   line under it says why nothing is counted.
//! - A wrong key is said by its name, with the one to press, and what is kept: never a zero.
//! - A measure is a bar here, a clean run a time without a mistake.

use crate::practice::Playing;
use crate::timeline::Hand;

/// How many keys are named at most: more are said lit.
const NAMED: usize = 3;

/// The colour of a piece of the sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Plain,
    Of(Hand),
    Wrong,
}

/// What is said now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub title: Vec<(String, Ink)>,
    pub line: String,
    /// Whether the way to connect a piano goes with the line.
    pub connect: bool,
}

impl Said {
    /// The sentence whole.
    pub fn sentence(&self) -> String {
        self.title.iter().map(|(words, _)| words.as_str()).collect()
    }
}

/// A key to press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub name: String,
    pub key: u8,
    pub hand: Hand,
    /// The finger written on its note, 1 to 5.
    pub finger: Option<u8>,
}

/// Where the guide is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guided {
    /// Whether the music waits for the player at this step.
    pub waits: bool,
    /// Whether the falling notes fade at this step.
    pub fades: bool,
    /// Nothing of the piece was played yet: the first key is told where it is.
    pub first: bool,
    /// The part starts again after a mistake, from this bar.
    pub again: Option<String>,
    /// The mistake just made, when the music did not wait: "A missed note in bar 3".
    pub fault: Option<String>,
    /// Every part is learnt: what play gives is the whole piece, its falling notes whole.
    pub whole: bool,
}

/// What the screen knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub piano: bool,
    /// The hands of the player's part, or the one he listens to on its own.
    pub playing: Playing,
    /// None once he chose his hands himself.
    pub guided: Option<Guided>,
    /// Whether the piece plays, or will as soon as it can.
    pub plays: bool,
    /// Whether his part is played for him though a piano is there.
    pub hearing: bool,
    /// Whether he only listens, to that hand on its own.
    pub alone: bool,
    /// The keys to press next, together, the lowest first.
    pub keys: Vec<Press>,
    /// The name of the wrong key struck last, until a right one is.
    pub wrong: Option<String>,
    /// The bars repeated: "bars 6 and 7".
    pub repeating: Option<String>,
    /// Whether those bars are an exercise he was given: where he missed the most.
    pub missed_most: bool,
    /// The last mistake in them, until a time without one: "A missed note in bar 3".
    pub fault: Option<String>,
    /// Whether the music waits for him, though he is not guided.
    pub waits: bool,
    /// Whether nothing was played yet.
    pub ready: bool,
    /// Whether the piece has notes for each hand: the computer plays the other one.
    pub two_hands: bool,
}

/// "right hand", "both hands".
fn hands(playing: Playing) -> &'static str {
    match playing {
        Playing::Right => "right hand",
        Playing::Left => "left hand",
        Playing::Both | Playing::Listen => "both hands",
    }
}

/// The hand or the hands as a sentence has them: "the right hand", "both hands".
fn the_hands(playing: Playing) -> Vec<(String, Ink)> {
    match playing {
        Playing::Right => vec![plain("the "), of(hands(playing), Hand::Right)],
        Playing::Left => vec![plain("the "), of(hands(playing), Hand::Left)],
        Playing::Both | Playing::Listen => vec![plain(hands(playing))],
    }
}

fn plain(words: impl Into<String>) -> (String, Ink) {
    (words.into(), Ink::Plain)
}

fn of(words: impl Into<String>, hand: Hand) -> (String, Ink) {
    (words.into(), Ink::Of(hand))
}

/// "right thumb".
pub fn finger(hand: Hand, finger: u8) -> Option<String> {
    let name = match finger {
        1 => "thumb",
        2 => "index finger",
        3 => "middle finger",
        4 => "ring finger",
        5 => "little finger",
        _ => return None,
    };
    let side = match hand {
        Hand::Right => "right",
        Hand::Left => "left",
    };
    Some(format!("{side} {name}"))
}

/// Where a white key is, for who does not know the keyboard: "First C right of the middle, left of two
/// black keys." A black one is found by its neighbours' names already.
pub fn whereabouts(name: &str, key: u8) -> Option<String> {
    let beside = match key % 12 {
        0 => "left of two black keys",
        2 => "between two black keys",
        4 => "right of two black keys",
        5 => "left of three black keys",
        7 | 9 => "among three black keys",
        11 => "right of three black keys",
        _ => return None,
    };
    const MIDDLE: i16 = 60;
    let away = i16::from(key) - MIDDLE;
    let place = match away {
        0 => return Some(format!("The {name} in the middle, {beside}.")),
        1.. => "right",
        _ => "left",
    };
    let nth = match (away.abs() + 11) / 12 {
        1 => "First",
        2 => "Second",
        3 => "Third",
        _ => "Fourth",
    };
    Some(format!("{nth} {name} {place} of the middle, {beside}."))
}

/// The keys to press, named when they are few: "C", "C and E", "C, E and G".
fn named(keys: &[Press]) -> Vec<(String, Ink)> {
    if keys.len() > NAMED {
        return vec![plain(format!("the {} lit keys", keys.len()))];
    }
    let mut said = Vec::new();
    for (at, key) in keys.iter().enumerate() {
        match keys.len() - at {
            _ if at == 0 => {}
            1 => said.push(plain(" and ")),
            _ => said.push(plain(", ")),
        }
        said.push(of(key.name.clone(), key.hand));
    }
    said
}

/// "Press C with your right thumb", or what goes before it.
fn press(before: &str, keys: &[Press]) -> Vec<(String, Ink)> {
    let mut said = vec![plain(before)];
    said.extend(named(keys));
    match keys {
        [key] => {
            if let Some(finger) = key.finger.and_then(|n| finger(key.hand, n)) {
                said.push(plain(format!(" with your {finger}")));
            }
        }
        _ => said.push(plain(" together")),
    }
    said
}

/// The bars repeated, and why when he did not choose them.
fn repeated(now: &Now, bars: &str) -> Vec<(String, Ink)> {
    let why = match now.missed_most {
        true => "Where you missed the most:",
        false => "Repeating",
    };
    vec![plain(format!("{why} {bars}"))]
}

/// What is said of `now`.
pub fn say(now: &Now) -> Said {
    if !now.piano {
        return without_a_piano(now);
    }
    let said = |title, line: &str| Said {
        title,
        line: line.to_owned(),
        connect: false,
    };
    if now.hearing {
        let mut title = vec![plain("Listen to ")];
        title.extend(the_hands(now.playing));
        return said(
            title,
            "This part is played for you. Nothing is counted until you play.",
        );
    }
    if now.alone {
        let title = match &now.repeating {
            Some(bars) => repeated(now, bars),
            None => {
                let mut title = vec![plain("Just listen to ")];
                title.extend(the_hands(now.playing));
                title
            }
        };
        let line = format!(
            "The computer plays the {} on its own, so nothing is counted.",
            hands(now.playing)
        );
        return said(title, &line);
    }
    if now.playing == Playing::Listen {
        return match &now.repeating {
            Some(bars) => said(
                repeated(now, bars),
                "The computer plays both hands, so nothing is counted.",
            ),
            None => said(
                vec![plain("Just listen")],
                "The computer plays both hands, so nothing is counted.",
            ),
        };
    }
    match &now.guided {
        Some(guided) => said_of_the_guide(now, guided),
        None => chosen(now),
    }
}

fn without_a_piano(now: &Now) -> Said {
    let (title, line) = match now.guided {
        Some(_) => {
            let mut title = vec![plain(match now.plays {
                true => "Watch the keys of ",
                false => "Press play, and watch the keys of ",
            })];
            title.extend(the_hands(now.playing));
            let line =
                "No piano is connected: this part is played for you, and nothing is counted.";
            (title, line)
        }
        None => {
            let title = match now.repeating.as_ref().filter(|_| now.missed_most) {
                Some(bars) => repeated(now, bars),
                None => {
                    let mut title = vec![plain("Listening to ")];
                    title.extend(the_hands(now.playing));
                    title
                }
            };
            let line = "No piano is connected, so nothing is counted. Play along on any piano.";
            (title, line)
        }
    };
    Said {
        title,
        line: line.to_owned(),
        connect: true,
    }
}

fn said_of_the_guide(now: &Now, guided: &Guided) -> Said {
    let (title, line) = if guided.whole {
        (
            vec![plain(format!(
                "Play the whole piece, {}",
                hands(now.playing)
            ))],
            match guided.fades {
                true => "You learned every part. The falling notes are shown in full.",
                false => "You learned every part.",
            }
            .to_owned(),
        )
    } else if !guided.waits || now.keys.is_empty() {
        let title = vec![plain(format!("Play along, {}", hands(now.playing)))];
        let line = match (&guided.fault, guided.fades) {
            (Some(fault), _) => format!("{fault}. Your points stay. The 3 tries start again."),
            (None, true) => "The music no longer waits. The falling notes fade.".to_owned(),
            (None, false) => "The music no longer waits.".to_owned(),
        };
        (title, line)
    } else if let Some(wrong) = &now.wrong {
        let mut title = vec![
            plain("That was "),
            (wrong.clone(), Ink::Wrong),
            plain(". Press "),
        ];
        title.extend(named(&now.keys));
        if now.keys.len() <= NAMED {
            title.push(plain(match now.keys.len() {
                1 => ", the lit key",
                _ => ", the lit keys",
            }));
        }
        (
            title,
            "Your points stay. The 3 tries start again.".to_owned(),
        )
    } else if let Some(bar) = &guided.again {
        (
            press("Once more: press ", &now.keys),
            format!("One mistake, so again from bar {bar}. Your points stay."),
        )
    } else {
        let place = match now.keys.as_slice() {
            [key] if guided.first => whereabouts(&key.name, key.key),
            _ => None,
        };
        (
            press("Press ", &now.keys),
            place.unwrap_or_else(|| "The music waits for you.".to_owned()),
        )
    };
    Said {
        title,
        line,
        connect: false,
    }
}

/// He chose his hands himself.
fn chosen(now: &Now) -> Said {
    let title = match (&now.repeating, now.playing) {
        (Some(bars), _) => repeated(now, bars),
        (None, Playing::Both | Playing::Listen) => vec![plain("You play both hands")],
        (None, playing) => {
            let mut title = vec![plain("You play ")];
            title.extend(the_hands(playing));
            title
        }
    };
    let goes_on = match now.waits {
        true => "The music waits for you.",
        false => "The music keeps going, even if you miss a note.",
    };
    let rest = match now.two_hands {
        true => "The computer plays the other hand.",
        false => goes_on,
    };
    let line = match (&now.wrong, &now.repeating, now.playing) {
        (Some(wrong), Some(_), _) => format!(
            "That was {wrong}: the lit keys are right. Your points stay. The 3 tries start again."
        ),
        (Some(wrong), ..) => {
            format!("That was {wrong}: the lit keys are right. Your points stay, a new row starts.")
        }
        (None, Some(_), playing) => match (&now.fault, playing) {
            (Some(fault), _) => format!("{fault}. Your points stay. The 3 tries start again."),
            (None, Playing::Both) => format!("You play both hands. {goes_on}"),
            (None, playing) => format!("You play the {}. {rest}", hands(playing)),
        },
        (None, None, _) if now.ready => {
            "Press Start. Each right key earns points, and more when you get several in a row."
                .to_owned()
        }
        (None, None, playing) if playing != Playing::Both && now.two_hands => {
            format!("{rest} {goes_on}")
        }
        (None, None, _) => goes_on.to_owned(),
    };
    Said {
        title,
        line,
        connect: false,
    }
}

/// What is said while the bars to repeat are being chosen.
pub fn choosing() -> Said {
    Said {
        title: vec![plain("Drag over the bars to repeat")],
        line: "In the music, from the first one to the last.".to_owned(),
        connect: false,
    }
}

/// "bars 6 and 7", "bars 1 to 4", "bar 3", as the music prints them.
pub fn bars(first: &str, last: &str, count: usize) -> String {
    match count {
        0 | 1 => format!("bar {first}"),
        2 => format!("bars {first} and {last}"),
        _ => format!("bars {first} to {last}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str, key: u8, hand: Hand, finger: Option<u8>) -> Press {
        Press {
            name: name.to_owned(),
            key,
            hand,
            finger,
        }
    }

    /// The first key of a new piece, at its first step.
    fn first() -> Now {
        Now {
            piano: true,
            playing: Playing::Right,
            guided: Some(Guided {
                waits: true,
                first: true,
                ..Guided::default()
            }),
            plays: true,
            hearing: false,
            alone: false,
            keys: vec![key("C", 72, Hand::Right, Some(1))],
            wrong: None,
            repeating: None,
            missed_most: false,
            fault: None,
            waits: true,
            ready: false,
            two_hands: true,
        }
    }

    fn free(playing: Playing) -> Now {
        Now {
            playing,
            guided: None,
            waits: false,
            ..first()
        }
    }

    #[test]
    fn a_piece_wholly_learnt_is_played_whole_with_its_notes_whole() {
        let mut now = first();
        now.playing = Playing::Both;
        now.guided = Some(Guided {
            whole: true,
            fades: true,
            ..Guided::default()
        });
        let said = say(&now);
        assert_eq!(said.sentence(), "Play the whole piece, both hands");
        assert_eq!(
            said.line,
            "You learned every part. The falling notes are shown in full."
        );
        // None was fading: a MIDI piece, or the music alone.
        now.guided.as_mut().unwrap().fades = false;
        assert_eq!(say(&now).line, "You learned every part.");
    }

    #[test]
    fn the_first_key_is_named_with_its_finger_and_told_where_it_is() {
        let said = say(&first());
        assert_eq!(said.sentence(), "Press C with your right thumb");
        assert_eq!(said.title[1], ("C".to_owned(), Ink::Of(Hand::Right)));
        assert_eq!(
            said.line,
            "First C right of the middle, left of two black keys."
        );
        assert!(!said.connect);
    }

    #[test]
    fn under_way_the_next_key_is_asked() {
        let mut now = first();
        now.keys = vec![key("F", 77, Hand::Right, Some(4))];
        now.guided.as_mut().unwrap().first = false;
        let said = say(&now);
        assert_eq!(said.sentence(), "Press F with your right ring finger");
        assert_eq!(said.line, "The music waits for you.");
        now.keys = vec![key("G", 43, Hand::Left, None)];
        assert_eq!(say(&now).sentence(), "Press G");
    }

    #[test]
    fn keys_together_are_named_when_they_are_few() {
        let mut now = first();
        let chord = [("C", 48), ("E", 52), ("G", 55), ("C", 72)];
        now.keys = chord
            .map(|(name, at)| key(name, at, Hand::Left, Some(1)))
            .to_vec();
        assert_eq!(say(&now).sentence(), "Press the 4 lit keys together");
        now.keys.truncate(3);
        assert_eq!(say(&now).sentence(), "Press C, E and G together");
        now.keys.truncate(2);
        assert_eq!(say(&now).sentence(), "Press C and E together");
        assert_eq!(say(&now).line, "The music waits for you.");
    }

    #[test]
    fn a_wrong_key_is_named_with_the_right_one_and_what_stays() {
        let mut now = first();
        now.wrong = Some("A".to_owned());
        now.keys = vec![key("F", 77, Hand::Right, Some(4))];
        let said = say(&now);
        assert_eq!(said.sentence(), "That was A. Press F, the lit key");
        assert_eq!(said.title[1], ("A".to_owned(), Ink::Wrong));
        assert_eq!(said.line, "Your points stay. The 3 tries start again.");
    }

    #[test]
    fn after_a_mistake_the_part_starts_again_from_its_first_bar() {
        let mut now = first();
        now.guided.as_mut().unwrap().again = Some("5".to_owned());
        let said = say(&now);
        assert_eq!(said.sentence(), "Once more: press C with your right thumb");
        assert_eq!(
            said.line,
            "One mistake, so again from bar 5. Your points stay."
        );
    }

    #[test]
    fn once_the_music_no_longer_waits_it_is_played_along() {
        let mut now = first();
        now.playing = Playing::Both;
        now.guided = Some(Guided {
            fades: true,
            ..Guided::default()
        });
        let said = say(&now);
        assert_eq!(said.sentence(), "Play along, both hands");
        assert_eq!(
            said.line,
            "The music no longer waits. The falling notes fade."
        );
        now.guided.as_mut().unwrap().fault = Some("A missed note in bar 3".to_owned());
        assert_eq!(
            say(&now).line,
            "A missed note in bar 3. Your points stay. The 3 tries start again."
        );
    }

    #[test]
    fn without_a_piano_it_says_what_is_played_and_why_nothing_is_counted() {
        let mut now = first();
        now.piano = false;
        now.plays = false;
        now.wrong = Some("A".to_owned());
        let said = say(&now);
        assert_eq!(
            said.sentence(),
            "Press play, and watch the keys of the right hand"
        );
        let why = "No piano is connected: this part is played for you, and nothing is counted.";
        assert_eq!(said.line, why);
        assert!(said.connect);
        now.plays = true;
        assert_eq!(say(&now).sentence(), "Watch the keys of the right hand");

        let mut now = free(Playing::Left);
        now.piano = false;
        let said = say(&now);
        assert_eq!(said.sentence(), "Listening to the left hand");
        let why = "No piano is connected, so nothing is counted. Play along on any piano.";
        assert_eq!(said.line, why);
        assert!(said.connect);
    }

    #[test]
    fn a_hand_heard_on_its_own_is_named_though_its_bars_go_round() {
        for (playing, hand) in [(Playing::Right, "right"), (Playing::Left, "left")] {
            let mut now = free(playing);
            now.alone = true;
            assert_eq!(
                say(&now).sentence(),
                format!("Just listen to the {hand} hand")
            );
            now.repeating = Some("bars 1 to 4".to_owned());
            assert_eq!(say(&now).sentence(), "Repeating bars 1 to 4");
            assert!(
                say(&now)
                    .line
                    .contains(&format!("the {hand} hand on its own"))
            );
        }
    }

    #[test]
    fn a_part_heard_first_asks_for_no_key() {
        let mut now = first();
        now.hearing = true;
        let said = say(&now);
        assert_eq!(said.sentence(), "Listen to the right hand");
        assert!(said.line.contains("Nothing is counted"));
    }

    #[test]
    fn hands_chosen_are_said_with_what_the_computer_plays() {
        let said = say(&free(Playing::Right));
        assert_eq!(said.sentence(), "You play the right hand");
        assert_eq!(
            said.line,
            "The computer plays the other hand. The music keeps going, even if you miss a note."
        );
        let both = say(&free(Playing::Both));
        assert_eq!(both.sentence(), "You play both hands");
        assert_eq!(both.line, "The music keeps going, even if you miss a note.");
        let mut ready = free(Playing::Both);
        ready.ready = true;
        assert!(say(&ready).line.starts_with("Press Start."));
        let mut wrong = free(Playing::Both);
        wrong.wrong = Some("B".to_owned());
        assert_eq!(
            say(&wrong).line,
            "That was B: the lit keys are right. Your points stay, a new row starts."
        );
        let mut waits = free(Playing::Both);
        waits.waits = true;
        assert_eq!(say(&waits).line, "The music waits for you.");
    }

    #[test]
    fn listening_says_why_nothing_is_counted() {
        let said = say(&free(Playing::Listen));
        assert_eq!(said.sentence(), "Just listen");
        assert_eq!(
            said.line,
            "The computer plays both hands, so nothing is counted."
        );
    }

    #[test]
    fn the_bars_repeated_are_named() {
        let mut now = free(Playing::Right);
        now.repeating = Some(bars("6", "7", 2));
        let said = say(&now);
        assert_eq!(said.sentence(), "Repeating bars 6 and 7");
        assert_eq!(
            said.line,
            "You play the right hand. The computer plays the other hand."
        );
        now.fault = Some("A missed note in bar 7".to_owned());
        assert_eq!(
            say(&now).line,
            "A missed note in bar 7. Your points stay. The 3 tries start again."
        );
        now.wrong = Some("B".to_owned());
        assert_eq!(
            say(&now).line,
            "That was B: the lit keys are right. Your points stay. The 3 tries start again."
        );
        assert_eq!(bars("3", "3", 1), "bar 3");
        assert_eq!(bars("1", "4", 4), "bars 1 to 4");
    }

    #[test]
    fn the_bars_of_an_exercise_say_why_they_are_there() {
        let mut now = free(Playing::Both);
        now.repeating = Some("bars 2, 6 and 13".to_owned());
        now.missed_most = true;
        let why = "Where you missed the most: bars 2, 6 and 13";
        assert_eq!(say(&now).sentence(), why);
        now.playing = Playing::Listen;
        assert_eq!(say(&now).sentence(), why);
        now.playing = Playing::Both;
        now.piano = false;
        let said = say(&now);
        assert_eq!(said.sentence(), why);
        assert!(said.connect);
    }

    #[test]
    fn a_key_is_found_from_the_middle_and_the_black_keys() {
        let at = |name, key| whereabouts(name, key).unwrap();
        assert_eq!(at("C", 60), "The C in the middle, left of two black keys.");
        assert_eq!(
            at("D", 62),
            "First D right of the middle, between two black keys."
        );
        assert_eq!(
            at("B", 59),
            "First B left of the middle, right of three black keys."
        );
        assert_eq!(
            at("C", 48),
            "First C left of the middle, left of two black keys."
        );
        assert_eq!(
            at("F", 77),
            "Second F right of the middle, left of three black keys."
        );
        assert_eq!(whereabouts("F\u{266f}", 66), None);
    }
}
