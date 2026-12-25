//! What is said beside the key to press while the music waits (design §8.1): the key and its finger, a wrong
//! key by its name, where to put the hands before anything is played, and a hand that moves. Pure: it is told
//! what the play screen knows ([`Now`]), and gives the words ([`say`]); `falling.rs` finds them a place where
//! they hide neither that key nor the next note.
//!
//! - One thing at a time, short: a title, and a line under it when there is more to say.
//! - Nothing is said where the music does not wait: there is no time to read.
//! - A move is said about three beats ahead and as it is made, and so is a thumb that passes under
//!   (`hand_view.rs`), while the hands are shown on the keys.
//! - What is played, the round and the count are the strip's (`strip.rs`).

use crate::hand_view::{Move, Pass};
use crate::timeline::Hand;

/// How many keys are named at most: more are said lit.
const NAMED: usize = 3;

/// A key to press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub name: String,
    pub key: u8,
    pub hand: Hand,
    /// The finger written on its note, 1 to 5.
    pub finger: Option<u8>,
}

/// Where a hand is to be put before it plays: its lowest key with its finger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    pub hand: Hand,
    /// The finger, the key's name and the key.
    pub low: (u8, String, u8),
    /// Whether each finger has the white key next to the last one's.
    pub neighbours: bool,
}

/// A hand that goes to other keys, and the names of the first it plays there and of the last before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Going {
    pub by: Move,
    pub key: String,
    pub after: String,
}

/// What the screen knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// The keys the music waits for, together, the lowest first; none where it does not wait.
    pub keys: Vec<Press>,
    /// Whether he plays both hands: a finger is then said with its own.
    pub both: bool,
    /// Whether the piece plays.
    pub plays: bool,
    /// Whether nothing of the piece was ever played: its first key is told where it is.
    pub first: bool,
    /// The name of the wrong key struck last, until a right one is.
    pub wrong: Option<String>,
    /// Where to put his hands, while nothing is played and they are shown.
    pub put: Vec<Put>,
    /// How a hand came to the keys asked, when it had to move for them, and where one goes next.
    pub came: Option<Move>,
    pub going: Option<Going>,
    /// A key away from the hand that plays it, and which way: "Right hand, lower".
    pub strayed: Option<&'static str>,
}

/// What is said beside the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beside {
    pub title: String,
    pub line: Option<String>,
}

/// "middle finger", without its hand.
fn finger_alone(number: u8) -> &'static str {
    match number {
        1 => "thumb",
        2 => "index finger",
        3 => "middle finger",
        4 => "ring finger",
        _ => "little finger",
    }
}

fn hand_name(hand: Hand) -> &'static str {
    match hand {
        Hand::Right => "right",
        Hand::Left => "left",
    }
}

/// Where to put his hands; none when it is not known.
fn put(now: &Now) -> Option<Beside> {
    match now.put.as_slice() {
        [] => None,
        [one] => {
            let title = format!(
                "Put your {} {} on {}",
                hand_name(one.hand),
                finger_alone(one.low.0),
                one.low.1
            );
            let place = whereabouts(&one.low.1, one.low.2).filter(|_| now.first);
            // Up to which key is on the hand's own numbers.
            let rest = match one.neighbours {
                true => "Then a finger per white key.",
                false => "Then the others as the hand shows.",
            };
            // The key that starts it, when another finger has it.
            let start = match now.keys.as_slice() {
                [key] if place.is_none() && key.key != one.low.2 => key.finger.map(|n| {
                    let finger = finger_alone(n);
                    format!("The first note is {}, with your {finger}.", key.name)
                }),
                _ => None,
            };
            let line = [place, Some(rest.to_owned()), start];
            let line: Vec<String> = line.into_iter().flatten().collect();
            Some(Beside {
                title,
                line: Some(line.join(" ")),
            })
        }
        both => {
            let each = both.iter().map(|put| {
                let hand = run_on(hand_name(put.hand));
                format!("{hand} {} on {}.", finger_alone(put.low.0), put.low.1)
            });
            let each: Vec<String> = each.collect();
            Some(Beside {
                title: "Put both hands on their keys".to_owned(),
                line: Some(each.join(" ")),
            })
        }
    }
}

/// `word` as a sentence starts with it.
fn run_on(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// What is said of a hand that moves: for the keys asked, else for those that come.
fn moves(now: &Now) -> Option<String> {
    if let Some(by) = &now.came {
        return Some(match by.pass {
            Some(Pass::Under(over)) => {
                format!("Pass your thumb under your {}.", finger_alone(over))
            }
            Some(Pass::Over(over)) => format!("Pass your {} over your thumb.", finger_alone(over)),
            None => format!(
                "Your whole {} hand moves to the {}.",
                hand_name(by.hand),
                way(by)
            ),
        });
    }
    let Going { by, key, after } = now.going.as_ref()?;
    let first = finger_alone(by.finger);
    Some(match by.pass {
        Some(Pass::Under(_)) => format!("After {after}, pass your thumb under: thumb on {key}."),
        Some(Pass::Over(_)) => format!("After {after}, pass over your thumb: {first} on {key}."),
        None => {
            let hand = hand_name(by.hand);
            let way = way(by);
            format!("After {after}, your {hand} hand slides {way}: {first} on {key}.")
        }
    })
}

fn way(by: &Move) -> &'static str {
    match by.higher {
        true => "right",
        false => "left",
    }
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
fn named(keys: &[Press]) -> String {
    let names: Vec<&str> = keys.iter().map(|key| key.name.as_str()).collect();
    match names.as_slice() {
        many if many.len() > NAMED => format!("the {} lit keys", many.len()),
        [before @ .., last] if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        names => names.concat(),
    }
}

/// "Press F with your ring finger", "Press C and E together".
fn press(now: &Now) -> String {
    let keys = named(&now.keys);
    match now.keys.as_slice() {
        [key] => match key.finger.map(finger_alone) {
            Some(finger) if now.both => {
                format!("Press {keys} with your {} {finger}", hand_name(key.hand))
            }
            Some(finger) => format!("Press {keys} with your {finger}"),
            None => format!("Press {keys}"),
        },
        _ => format!("Press {keys} together"),
    }
}

/// What is said beside the key to press; nothing where the music waits for none.
pub fn say(now: &Now) -> Option<Beside> {
    if now.keys.is_empty() {
        return None;
    }
    if let Some(wrong) = &now.wrong {
        return Some(Beside {
            title: format!("That was {wrong}. {}", press(now)),
            line: now.strayed.map(str::to_owned),
        });
    }
    if !now.plays
        && let Some(put) = put(now)
    {
        return Some(put);
    }
    let place = match now.keys.as_slice() {
        [key] if now.first => whereabouts(&key.name, key.key),
        _ => None,
    };
    let strayed = now.strayed.map(str::to_owned);
    Some(Beside {
        title: press(now),
        line: moves(now).or(strayed).or(place),
    })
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

    /// The first key of a new piece, the music waiting for it.
    fn first() -> Now {
        Now {
            keys: vec![key("C", 72, Hand::Right, Some(1))],
            plays: true,
            first: true,
            ..Now::default()
        }
    }

    fn said(now: &Now) -> (String, String) {
        let said = say(now).expect("a key is asked");
        (said.title, said.line.unwrap_or_default())
    }

    /// A hand on C to G, or on others.
    fn put_on(hand: Hand, low: (u8, &str, u8), neighbours: bool) -> Put {
        Put {
            hand,
            low: (low.0, low.1.to_owned(), low.2),
            neighbours,
        }
    }

    #[test]
    fn nothing_is_said_where_the_music_waits_for_no_key() {
        let mut now = first();
        now.keys.clear();
        now.wrong = Some("A".to_owned());
        now.put = vec![put_on(Hand::Right, (1, "C", 72), true)];
        assert_eq!(say(&now), None);
    }

    #[test]
    fn before_playing_it_says_where_each_hand_goes() {
        let mut now = first();
        now.plays = false;
        now.put = vec![put_on(Hand::Right, (1, "C", 72), true)];
        let (title, line) = said(&now);
        assert_eq!(title, "Put your right thumb on C");
        assert_eq!(
            line,
            "First C right of the middle, left of two black keys. \
             Then a finger per white key."
        );
        // Another start, another finger, farther keys: the key that starts it is said.
        now.first = false;
        now.keys = vec![key("E", 76, Hand::Right, Some(3))];
        now.put[0].neighbours = false;
        assert_eq!(
            said(&now).1,
            "Then the others as the hand shows. \
             The first note is E, with your middle finger."
        );
        now.put.insert(0, put_on(Hand::Left, (5, "C", 48), true));
        let (title, line) = said(&now);
        assert_eq!(title, "Put both hands on their keys");
        assert_eq!(line, "Left little finger on C. Right thumb on C.");
        // Once it plays, the key is asked.
        now.plays = true;
        assert_eq!(said(&now).0, "Press E with your middle finger");
    }

    #[test]
    fn a_move_is_said_ahead_then_as_it_is_made() {
        let by = |pass| Move {
            hand: Hand::Right,
            higher: true,
            pass,
            finger: 1,
            key: 77,
        };
        let going = |pass| {
            Some(Going {
                by: by(pass),
                key: "F".to_owned(),
                after: "E".to_owned(),
            })
        };
        let mut now = first();
        now.strayed = Some("Right hand, higher");
        assert_eq!(said(&now).1, "Right hand, higher");
        now.going = going(None);
        let line = "After E, your right hand slides right: thumb on F.";
        assert_eq!(said(&now).1, line);
        now.going = going(Some(Pass::Under(3)));
        assert_eq!(said(&now).1, "After E, pass your thumb under: thumb on F.");
        now.came = Some(by(Some(Pass::Under(3))));
        assert_eq!(said(&now).1, "Pass your thumb under your middle finger.");
        now.came = Some(by(Some(Pass::Over(3))));
        assert_eq!(said(&now).1, "Pass your middle finger over your thumb.");
        now.came = Some(by(None));
        assert_eq!(said(&now).1, "Your whole right hand moves to the right.");
    }

    #[test]
    fn a_key_is_named_with_its_finger_and_the_first_told_where_it_is() {
        let (title, line) = said(&first());
        assert_eq!(title, "Press C with your thumb");
        assert_eq!(line, "First C right of the middle, left of two black keys.");
        let mut now = first();
        now.first = false;
        now.keys = vec![key("F", 77, Hand::Right, Some(4))];
        assert_eq!(say(&now).unwrap().line, None);
        assert_eq!(said(&now).0, "Press F with your ring finger");
        // With two hands, whose finger it is.
        now.both = true;
        assert_eq!(said(&now).0, "Press F with your right ring finger");
        now.keys = vec![key("G", 43, Hand::Left, None)];
        assert_eq!(said(&now).0, "Press G");
    }

    #[test]
    fn keys_together_are_named_when_they_are_few() {
        let mut now = first();
        let chord = [("C", 48), ("E", 52), ("G", 55), ("C", 72)];
        now.keys = chord
            .map(|(name, at)| key(name, at, Hand::Left, Some(1)))
            .to_vec();
        assert_eq!(said(&now).0, "Press the 4 lit keys together");
        now.keys.truncate(3);
        assert_eq!(said(&now).0, "Press C, E and G together");
        now.keys.truncate(2);
        assert_eq!(said(&now), ("Press C and E together".into(), String::new()));
    }

    #[test]
    fn a_wrong_key_is_named_with_the_right_one() {
        let mut now = first();
        now.first = false;
        now.wrong = Some("D".to_owned());
        now.keys = vec![key("F", 77, Hand::Right, Some(4))];
        let title = "That was D. Press F with your ring finger";
        assert_eq!(said(&now), (title.to_owned(), String::new()));
        now.strayed = Some("Right hand, lower");
        assert_eq!(said(&now).1, "Right hand, lower");
    }

    #[test]
    fn bars_are_named_as_the_music_prints_them() {
        assert_eq!(bars("6", "7", 2), "bars 6 and 7");
        assert_eq!(bars("3", "3", 1), "bar 3");
        assert_eq!(bars("1", "4", 4), "bars 1 to 4");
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
