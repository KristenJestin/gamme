//! A piece cut into passages (design §4.1), the unit of practice, then joined two by two up to the
//! whole piece.

use std::ops::Range;

use crate::engraver::Engraved;
use crate::timeline::Timeline;

/// A few measures practised together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// Its measures in the order of play, as [`Timeline`] counts them.
    pub measures: Range<usize>,
    /// The written measures it plays, from 1, as runs: first and last.
    written: Vec<(usize, usize)>,
}

impl Passage {
    fn of(measures: Range<usize>, written: &[usize]) -> Self {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for &measure in &written[measures.clone()] {
            match runs.last_mut() {
                Some((_, last)) if *last == measure => *last += 1,
                _ => runs.push((measure + 1, measure + 1)),
            }
        }
        Self {
            measures,
            written: runs,
        }
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the practice ladder keeps its progress by it (#22)"
        )
    )]
    pub fn id(&self) -> String {
        let runs: Vec<String> = self
            .written
            .iter()
            .map(|&(first, last)| match first == last {
                true => first.to_string(),
                false => format!("{first}-{last}"),
            })
            .collect();
        runs.join(",")
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the practice ladder climbs them (#22)")
)]
pub fn of_engraved(engraved: &Engraved) -> Vec<Vec<Passage>> {
    let _ = &engraved.slurs;
    let count = engraved
        .events
        .iter()
        .filter(|event| event.qstamp >= 0. && event.measure_on.is_some())
        .count();
    whole(count)
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the practice ladder climbs them (#22)")
)]
pub fn of_midi(timeline: &Timeline) -> Vec<Vec<Passage>> {
    whole(timeline.measure_count())
}

/// Not cut yet: the whole piece.
fn whole(count: usize) -> Vec<Vec<Passage>> {
    let written: Vec<usize> = (0..count).collect();
    let whole = Passage::of(0..count, &written);
    vec![vec![Passage::of(whole.measures, &written)]]
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use super::*;
    use crate::engraver::{Engraver, Event};
    use crate::timeline::{Hand, Note, Written};

    /// A score of two staves with a quarter note on each beat of each: `r3.1` is the right hand's
    /// in measure 3, on its first beat.
    struct Piece {
        /// The beats of each written measure.
        beats: Vec<usize>,
        /// The written measures, from 1, in the order of play.
        play: Vec<usize>,
        slurs: Vec<(String, String)>,
    }

    /// `measures` measures of 4/4, played once, with no phrase mark.
    fn piece(measures: usize) -> Piece {
        Piece {
            beats: vec![4; measures],
            play: (1..=measures).collect(),
            slurs: Vec::new(),
        }
    }

    impl Piece {
        fn slur(mut self, from: &str, to: &str) -> Self {
            self.slurs.push((from.to_owned(), to.to_owned()));
            self
        }

        fn beats(mut self, measure: usize, beats: usize) -> Self {
            self.beats[measure - 1] = beats;
            self
        }

        fn play(mut self, parts: &[(usize, usize)]) -> Self {
            self.play = parts.iter().flat_map(|&(a, b)| a..=b).collect();
            self
        }

        fn levels(&self) -> Vec<Vec<Passage>> {
            let mut events = Vec::new();
            let mut written = HashMap::new();
            let mut at = 0;
            let mut event = |at: usize, on: Vec<String>, measure_on| {
                events.push(Event {
                    tstamp: at as f64 * 500.,
                    qstamp: at as f64,
                    on,
                    off: Vec::new(),
                    measure_on,
                });
            };
            for &measure in &self.play {
                for beat in 1..=self.beats[measure - 1] {
                    let on = [("r", 1), ("l", 2)].map(|(hand, staff)| {
                        let id = format!("{hand}{measure}.{beat}");
                        written.insert(id.clone(), Written { staff, key: None });
                        id
                    });
                    let starts = (beat == 1).then(|| format!("m{measure}"));
                    event(at, on.to_vec(), starts);
                    at += 1;
                }
            }
            event(at, Vec::new(), None);
            of_engraved(&Engraved {
                pages: Vec::new(),
                events,
                numbers: HashMap::new(),
                midi: Vec::new(),
                written,
                slurs: self.slurs.clone(),
            })
        }

        /// The ids of the passages, before any is joined.
        fn passages(&self) -> Vec<String> {
            ids(&self.levels()[0])
        }
    }

    fn ids(passages: &[Passage]) -> Vec<String> {
        passages.iter().map(Passage::id).collect()
    }

    #[test]
    fn a_piece_without_phrase_marks_is_cut_every_four_measures() {
        assert_eq!(piece(8).passages(), ["1-4", "5-8"]);
    }

    #[test]
    fn a_piece_whose_length_is_not_a_multiple_of_four_ends_with_a_shorter_passage() {
        assert_eq!(piece(10).passages(), ["1-4", "5-8", "9-10"]);
        assert_eq!(piece(11).passages(), ["1-4", "5-8", "9-11"]);
        // Never one measure alone.
        assert_eq!(piece(9).passages(), ["1-4", "5-9"]);
    }

    #[test]
    fn a_piece_shorter_than_four_measures_is_one_passage() {
        assert_eq!(piece(3).passages(), ["1-3"]);
        assert_eq!(piece(3).levels().len(), 1, "nothing to join");
        assert_eq!(piece(1).passages(), ["1"]);
    }

    #[test]
    fn a_pickup_measure_goes_with_the_four_measures_after_it() {
        assert_eq!(piece(9).beats(1, 1).passages(), ["1-5", "6-9"]);
        // Its phrase starts in it, or after it.
        let phrased = |from| {
            let piece = piece(8).beats(1, 1).beats(8, 3);
            piece.slur(from, "r4.3").slur("r4.4", "r8.3").passages()
        };
        assert_eq!(phrased("r1.1"), ["1-4", "5-8"]);
        assert_eq!(phrased("r2.1"), ["1-4", "5-8"]);
    }

    #[test]
    fn repeats_are_cut_the_same_each_time_and_never_across() {
        // Six measures repeated, then four.
        let piece = piece(12);
        let once = piece.play(&[(1, 6), (1, 6), (7, 10)]);
        assert_eq!(once.passages(), ["1-4", "5-6", "1-4", "5-6", "7-10"]);
        let measures: Vec<_> = once.levels()[0]
            .iter()
            .map(|passage| (passage.measures.start, passage.measures.end))
            .collect();
        assert_eq!(
            measures,
            [(0, 4), (4, 6), (6, 10), (10, 12), (12, 16)],
            "in the order of play"
        );
        // A second ending: measure 8 the first time, 9 the second.
        let endings = once.play(&[(1, 8), (1, 7), (9, 12)]);
        assert_eq!(endings.passages(), ["1-4", "5-8", "1-4", "5-7,9", "10-12"]);
    }

    #[test]
    fn a_repeat_from_inside_a_measure_starts_with_a_pickup_too() {
        // Measure 5 is the last beat of a bar, before the second part: both parts repeated.
        let piece = piece(9).beats(4, 3).beats(5, 1).beats(9, 3);
        let piece = piece.play(&[(1, 4), (1, 4), (5, 9), (5, 9)]);
        assert_eq!(piece.passages(), ["1-4", "1-4", "5-9", "5-9"]);
    }

    #[test]
    fn phrases_much_shorter_than_four_measures_are_put_together() {
        let twos = piece(8)
            .slur("r1.1", "r2.4")
            .slur("r3.1", "r4.4")
            .slur("r5.1", "r6.4")
            .slur("r7.1", "r8.4");
        assert_eq!(twos.passages(), ["1-4", "5-8"]);
        let threes = piece(8)
            .slur("r1.1", "r3.4")
            .slur("r4.1", "r6.4")
            .slur("r7.1", "r8.4");
        assert_eq!(threes.passages(), ["1-3", "4-8"]);
    }

    #[test]
    fn phrases_much_longer_than_four_measures_are_cut() {
        let long = piece(14).slur("r1.1", "r10.4").slur("r11.1", "r14.4");
        assert_eq!(long.passages(), ["1-4", "5-8", "9-10", "11-14"]);
        // One of five stays whole.
        let five = piece(9).slur("r1.1", "r5.4").slur("r6.1", "r9.4");
        assert_eq!(five.passages(), ["1-5", "6-9"]);
    }

    #[test]
    fn a_phrase_that_starts_or_ends_inside_a_measure_is_cut_at_the_nearest_barline() {
        // On the last beat of measure 3: the upbeat of measure 4.
        let upbeat = piece(8).slur("r1.1", "r3.3").slur("r3.4", "r8.4");
        assert_eq!(upbeat.passages(), ["1-3", "4-8"]);
        // On the second beat of measure 4, the last note of the phrase before on its first.
        let late = piece(8).slur("r1.1", "r4.1").slur("r4.2", "r8.4");
        assert_eq!(late.passages(), ["1-3", "4-8"]);
        // Nothing marked after it: the measure it ends in is its own.
        let ended = piece(7).slur("r1.1", "r3.2");
        assert_eq!(ended.passages(), ["1-3", "4-7"]);
    }

    #[test]
    fn a_slur_shorter_than_a_measure_is_no_phrase() {
        let piece = piece(8).slur("r3.1", "r3.4").slur("r6.4", "r7.1");
        assert_eq!(piece.passages(), ["1-4", "5-8"]);
    }

    #[test]
    fn a_slur_inside_a_phrase_starts_nothing() {
        let piece = piece(8)
            .slur("r2.1", "r3.1")
            .slur("r1.1", "r3.4")
            .slur("r4.1", "r8.4");
        assert_eq!(piece.passages(), ["1-3", "4-8"]);
    }

    #[test]
    fn the_phrases_are_the_upper_staffs_or_the_lowers_when_it_marks_none() {
        let left = piece(8).slur("l1.1", "l3.4").slur("l4.1", "l8.4");
        assert_eq!(left.passages(), ["1-3", "4-8"]);
        let both = left.slur("r1.1", "r5.4").slur("r6.1", "r8.4");
        assert_eq!(both.passages(), ["1-5", "6-8"]);
    }

    #[test]
    fn an_odd_number_of_passages_leaves_the_last_to_the_next_level() {
        let levels = |measures| -> Vec<Vec<String>> {
            piece(measures).levels().iter().map(|l| ids(l)).collect()
        };
        assert_eq!(
            levels(12),
            [
                vec!["1-4", "5-8", "9-12"],
                vec!["1-8", "9-12"],
                vec!["1-12"]
            ]
        );
        assert_eq!(
            levels(20)[1..],
            [
                vec!["1-8", "9-16", "17-20"],
                vec!["1-16", "17-20"],
                vec!["1-20"]
            ]
        );
    }

    #[test]
    fn joined_passages_go_up_to_the_whole_piece_as_it_is_played() {
        let levels = piece(8).play(&[(1, 4), (1, 8)]).levels();
        let last = levels.last().unwrap();
        assert_eq!(ids(last), ["1-4,1-8"]);
        assert_eq!(last[0].measures, 0..12);
    }

    #[test]
    fn a_midi_piece_is_cut_every_four_measures() {
        let note = Note {
            key: 60,
            velocity: 80,
            on_ms: 0.,
            off_ms: 500.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        let starts = (0..10).map(|measure| f64::from(measure) * 2000.).collect();
        let levels = of_midi(&Timeline::new(vec![note], starts, 20_000.));
        assert_eq!(ids(&levels[0]), ["1-4", "5-8", "9-10"]);
        assert_eq!(ids(levels.last().unwrap()), ["1-10"]);
    }

    #[test]
    fn an_empty_piece_has_no_passage() {
        assert!(piece(0).levels().is_empty());
        assert!(of_midi(&Timeline::new(Vec::new(), Vec::new(), 0.)).is_empty());
    }

    /// A MusicXML score of a pickup, seven measures of 4/4 and one of three beats, all repeated;
    /// `slurred` in two phrases, the second from the last beat of measure 3, on a chord.
    fn musicxml(slurred: bool) -> String {
        let mut measures = String::new();
        for measure in 0..=8 {
            let beats = match measure {
                0 => 1,
                8 => 3,
                _ => 4,
            };
            let implicit = if measure == 0 {
                r#" implicit="yes""#
            } else {
                ""
            };
            measures += &format!(r#"<measure number="{measure}"{implicit}>"#);
            if measure == 0 {
                measures += "<attributes><divisions>1</divisions><key><fifths>0</fifths></key>\
                    <time><beats>4</beats><beat-type>4</beat-type></time>\
                    <clef><sign>G</sign><line>2</line></clef></attributes>";
            }
            for beat in 1..=beats {
                let slur = match (measure, beat) {
                    (0, 1) | (3, 4) if slurred => "start",
                    (3, 3) | (8, 3) if slurred => "stop",
                    _ => "",
                };
                let slur = match slur {
                    "" => String::new(),
                    kind => format!(r#"<notations><slur number="1" type="{kind}"/></notations>"#),
                };
                let note = |chord, step, slur| {
                    format!(
                        "<note>{chord}<pitch><step>{step}</step><octave>5</octave></pitch>\
                         <duration>1</duration><voice>1</voice><type>quarter</type>{slur}</note>"
                    )
                };
                measures += &note("", "C", slur.as_str());
                if (measure, beat) == (3, 4) {
                    measures += &note("<chord/>", "E", "");
                }
            }
            if measure == 8 {
                measures += r#"<barline location="right"><bar-style>light-heavy</bar-style><repeat direction="backward"/></barline>"#;
            }
            measures += "</measure>";
        }
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list><part id="P1">{measures}</part></score-partwise>"#
        )
    }

    /// Verovio itself. It names the notes anew each time it reads a file: the passages are the
    /// same.
    #[test]
    fn the_same_file_gives_the_same_passages_with_and_without_phrase_marks() {
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        let levels = |file: &Path| of_engraved(&engraver.engrave(file).unwrap());
        for (slurred, wanted) in [
            (true, ["1-4", "5-9", "1-4", "5-9"]),
            (false, ["1-5", "6-9", "1-5", "6-9"]),
        ] {
            let file = folder.path().join("piece.musicxml");
            std::fs::write(&file, musicxml(slurred)).unwrap();
            let first = levels(&file);
            assert_eq!(ids(&first[0]), wanted, "slurred: {slurred}");
            assert_eq!(levels(&file), first, "slurred: {slurred}");
        }
    }
}
