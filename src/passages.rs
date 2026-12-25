//! A piece cut into passages (design §4.1), the unit of practice, then joined two by two up to the
//! whole piece.
//!
//! - **The order of play**: passages are cut as the piece is played, so that each is one span of
//!   the clock's loop. Where the music jumps back (a repeat, a da capo), the measures on both
//!   sides of the jump are never in one passage, whichever time they are played, nor those on
//!   both sides of the end (a Fine): a repeated part is cut the same each time, up to where it
//!   goes on elsewhere (another ending, a coda).
//! - **Phrases**: a slur (MusicXML has no other mark) or an MEI phrase marks one when its first and
//!   last notes start a full measure apart or more, as they are played; a shorter one is a way to
//!   play the notes. Those of the uppermost staff that has any count, the melody's as a rule; one
//!   that starts inside another starts nothing. A mark on no note of the score, or placed by
//!   beats, is not read.
//! - **Barlines**: a passage is whole measures. A phrase starts at the barline nearest to its first
//!   note (from the middle of a measure on, the next one: an upbeat), and ends where the next one
//!   starts, or with the measure of its last note. What no phrase covers is a stretch of its own.
//! - **Lengths**: a stretch or a phrase shorter than [`USUAL`] measures is put with what follows,
//!   within [`LONGEST`]; one longer than [`LONGEST`] is cut every [`USUAL`] measures, the last
//!   passage taking what is left. One measure still alone goes with the passage before it, within
//!   [`LONGEST`] too: it stays alone after a phrase of five.
//! - **Pickup**: a first measure shorter than the second, in the piece or after a jump, goes with
//!   the passage after it and is not counted, even when a repeat comes back right after it. A
//!   MIDI file has neither pickup nor phrase.
//! - **Joined**: each level joins the passages of the one below two by two, in the order of play;
//!   an odd last one goes up as it is.
//!
//! A passage is known by the written measures it plays ([`Passage::id`]), counted in the order they
//! are first played: nothing else of the file, nor Verovio's ids (new at each reading), is in it. The
//! same file gives the same passages, and a repeated passage is the same one each time.

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use crate::engraver::Engraved;
use crate::timeline::Timeline;

/// The measures of a passage, unless phrases say otherwise.
const USUAL: usize = 4;

/// The most measures of a passage, its pickup left out: one more than usual, so that a phrase of
/// five stays whole and a last measure is not alone.
const LONGEST: usize = USUAL + 1;

/// Quarter notes nearer than this are the same moment: they are sums of fractions.
const SAME_MOMENT: f64 = 0.01;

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

    /// What the passage is known by in its piece: the written measures it plays, from 1, not the
    /// numbers the score prints: "5-8", or "5-7,9" with a second ending.
    pub fn id(&self) -> String {
        let runs: Vec<String> = self
            .written
            .iter()
            .map(|&(first, last)| match first == last {
                true => first.to_string(),
                // Broken on purpose: another name than the one kept.
                false => format!("{first}~{last}"),
            })
            .collect();
        runs.join(",")
    }
}

/// The passages of an engraved piece, then each level that joins them, up to the whole piece; no
/// level for a piece without a note.
pub fn of_engraved(engraved: &Engraved) -> Vec<Vec<Passage>> {
    let played = Played::of(engraved);
    if played.notes.is_empty() {
        return Vec::new();
    }
    let starts = phrase_starts(&phrases(engraved, &played));
    let cuts = sections(&played)
        .into_iter()
        .flat_map(|section| cut(section, &played, &starts))
        .collect();
    levels(cuts, &played.written)
}

/// The written measure each measure is, in the order of play, from 0: the same one each time it is
/// repeated.
pub fn written(engraved: &Engraved) -> Vec<u32> {
    let written = Played::of(engraved).written.into_iter();
    written.map(|measure| measure as u32).collect()
}

/// [`of_engraved`], for a MIDI piece: its measures are counted, nothing marks them.
pub fn of_midi(timeline: &Timeline) -> Vec<Vec<Passage>> {
    if timeline.notes().is_empty() {
        return Vec::new();
    }
    let written: Vec<usize> = (0..timeline.measure_count()).collect();
    levels(every_usual(0..written.len()), &written)
}

/// The measures of an engraved piece in the order of play.
struct Played<'a> {
    /// The written measure each is, from 0, in the order they are first played.
    written: Vec<usize>,
    /// When each starts and how long it is, in quarter notes.
    starts: Vec<f64>,
    quarters: Vec<f64>,
    /// Each time a note is played, in order: in which of these measures, and when.
    notes: HashMap<&'a str, Vec<(usize, f64)>>,
}

impl<'a> Played<'a> {
    fn of(engraved: &'a Engraved) -> Self {
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut written = Vec::new();
        let mut starts = Vec::new();
        let mut notes: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
        for event in &engraved.events {
            if let Some(measure) = &event.measure_on {
                let next = places.len();
                written.push(*places.entry(measure).or_insert(next));
                starts.push(event.qstamp);
            }
            if let Some(measure) = written.len().checked_sub(1) {
                for id in &event.on {
                    notes.entry(id).or_default().push((measure, event.qstamp));
                }
            }
        }
        let end = engraved.events.last().map_or(0., |event| event.qstamp);
        let quarters: Vec<f64> = starts
            .iter()
            .zip(starts.iter().skip(1).chain([&end]))
            .map(|(start, end)| end - start)
            .collect();
        Self {
            written,
            starts,
            quarters,
            notes,
        }
    }

    /// A moment in the written score: its measure, and how far into it (2.5 is the middle of the
    /// third).
    fn place(&self, (measure, at): (usize, f64)) -> f64 {
        let into = (at - self.starts[measure]) / self.quarters[measure].max(SAME_MOMENT);
        self.written[measure] as f64 + into
    }

    /// Where the phrase a slur marks starts and ends, if it marks one. The two notes are taken
    /// where they are played nearest to each other: a slur into a second ending is not as long as
    /// the first ending between them.
    fn phrase(&self, from: &str, to: &str) -> Option<(f64, f64)> {
        let ends = self.notes.get(to)?;
        let (from, to) = self
            .notes
            .get(from)?
            .iter()
            .filter_map(|&from| Some((from, *ends.iter().find(|to| to.1 > from.1)?)))
            .min_by(|a, b| (a.1.1 - a.0.1).total_cmp(&(b.1.1 - b.0.1)))?;
        let full = self.quarters[from.0..=to.0]
            .iter()
            .copied()
            .fold(0., f64::max);
        let long = to.1 - from.1 >= full - SAME_MOMENT;
        let (start, end) = (self.place(from), self.place(to));
        (long && start < end).then_some((start, end))
    }

    /// Whether measure `index` is a pickup to the next one.
    fn pickup(&self, index: usize) -> bool {
        self.quarters
            .get(index + 1)
            .is_some_and(|next| self.quarters[index] < next - SAME_MOMENT)
    }
}

/// Where the phrases start and end in the written score ([`Played::place`]), in order, none
/// starting inside another.
fn phrases(engraved: &Engraved, played: &Played) -> Vec<(f64, f64)> {
    let marks: Vec<(u16, f64, f64)> = engraved
        .slurs
        .iter()
        .filter_map(|(from, to)| {
            let staff = engraved.written.get(from)?.staff;
            let (from, to) = played.phrase(from, to)?;
            Some((staff, from, to))
        })
        .collect();
    let upper = marks.iter().map(|&(staff, ..)| staff).min();
    let mut marks: Vec<(f64, f64)> = marks
        .into_iter()
        .filter(|&(staff, ..)| Some(staff) == upper)
        .map(|(_, from, to)| (from, to))
        .collect();
    // The longest first of those that start together.
    marks.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)));
    let mut phrases: Vec<(f64, f64)> = Vec::new();
    for mark in marks {
        if phrases.last().is_none_or(|last| mark.0 >= last.1) {
            phrases.push(mark);
        }
    }
    phrases
}

/// The written measures a phrase starts at, or what follows one.
fn phrase_starts(phrases: &[(f64, f64)]) -> BTreeSet<usize> {
    let mut starts = BTreeSet::new();
    for (index, &(from, to)) in phrases.iter().enumerate() {
        starts.insert(from.round() as usize);
        let after = to.floor() as usize + 1;
        // The next phrase may start in the measure this one ends in: it is cut there.
        if phrases
            .get(index + 1)
            .is_none_or(|next| next.0.round() as usize > after)
        {
            starts.insert(after);
        }
    }
    starts
}

/// The spans of the order of play no passage goes across: cut at each jump back, and wherever the
/// measures on either side of one, or of the end, are played again.
fn sections(played: &Played) -> Vec<Range<usize>> {
    let written = &played.written;
    let jumps = || written.windows(2).filter(|pair| pair[1] <= pair[0]);
    let from: BTreeSet<usize> = jumps()
        .map(|pair| pair[0])
        .chain(written.last().copied())
        .collect();
    let to: BTreeSet<usize> = jumps().map(|pair| pair[1]).collect();
    let mut sections: Vec<Range<usize>> = Vec::new();
    for (index, &measure) in written.iter().enumerate() {
        let before = index.checked_sub(1).map(|before| written[before]);
        let goes_on = before.is_some_and(|before| {
            // A second ending comes after a measure left out: it goes on.
            let after_a_jump = from.contains(&before) && measure == before + 1;
            measure > before && !to.contains(&measure) && !after_a_jump
        });
        match sections.last_mut() {
            Some(section) if goes_on => section.end = index + 1,
            // A pickup the repeat leaves out.
            Some(section)
                if section.len() == 1
                    && played.pickup(section.start)
                    && measure == written[section.start] + 1 =>
            {
                section.end = index + 1;
            }
            _ => sections.push(index..index + 1),
        }
    }
    sections
}

/// The passages of one of the [`sections`].
fn cut(section: Range<usize>, played: &Played, starts: &BTreeSet<usize>) -> Vec<Range<usize>> {
    let pickup = section.len() > 1 && played.pickup(section.start);
    let first = section.start + usize::from(pickup);
    let mut stretches: Vec<Range<usize>> = Vec::new();
    for index in first..section.end {
        match stretches.last_mut() {
            Some(stretch) if !starts.contains(&played.written[index]) => stretch.end = index + 1,
            _ => stretches.push(index..index + 1),
        }
    }
    let mut together: Vec<Range<usize>> = Vec::new();
    for stretch in stretches {
        match together.last_mut() {
            Some(before) if before.len() < USUAL && before.len() + stretch.len() <= LONGEST => {
                before.end = stretch.end;
            }
            _ => together.push(stretch),
        }
    }
    let mut cuts: Vec<Range<usize>> = Vec::new();
    for cut in together.into_iter().flat_map(every_usual) {
        match cuts.last_mut() {
            Some(before) if cut.len() == 1 && before.len() < LONGEST => before.end = cut.end,
            _ => cuts.push(cut),
        }
    }
    if let Some(cut) = cuts.first_mut() {
        cut.start = section.start;
    }
    cuts
}

/// `measures` cut every [`USUAL`] ones, the last cut up to [`LONGEST`].
fn every_usual(mut measures: Range<usize>) -> Vec<Range<usize>> {
    let mut cuts = Vec::new();
    while measures.len() > LONGEST {
        cuts.push(measures.start..measures.start + USUAL);
        measures.start += USUAL;
    }
    cuts.push(measures);
    cuts
}

/// The passages `cuts` make, then each level that joins the one before two by two, up to one.
fn levels(cuts: Vec<Range<usize>>, written: &[usize]) -> Vec<Vec<Passage>> {
    let mut level: Vec<Passage> = cuts
        .into_iter()
        .map(|cut| Passage::of(cut, written))
        .collect();
    let mut levels = Vec::new();
    while level.len() > 1 {
        let joined = level
            .chunks(2)
            .map(|pair| {
                let end = pair[pair.len() - 1].measures.end;
                Passage::of(pair[0].measures.start..end, written)
            })
            .collect();
        levels.push(std::mem::replace(&mut level, joined));
    }
    levels.push(level);
    levels
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::path::Path;

    use super::*;
    use crate::engraver::{Engraver, Event};
    use crate::ladder::Ladder;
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
                        let (key, octave) = (None, 0);
                        written.insert(id.clone(), Written { staff, key, octave });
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
                fingers: HashMap::new(),
                spelled: HashMap::new(),
                slurs: self.slurs.clone(),
                source: None,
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
        // The last measure is not left alone.
        assert_eq!(piece(9).passages(), ["1-4", "5-9"]);
    }

    #[test]
    fn one_measure_beside_the_phrases_goes_with_the_passage_before_it() {
        let last = piece(9).slur("r1.1", "r8.4");
        assert_eq!(last.passages(), ["1-4", "5-9"]);
        let between = piece(17).slur("r1.1", "r8.4").slur("r10.1", "r17.4");
        assert_eq!(between.passages(), ["1-4", "5-9", "10-13", "14-17"]);
        // Six would be too many.
        let after_five = piece(6).slur("r1.1", "r5.4");
        assert_eq!(after_five.passages(), ["1-5", "6"]);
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
            let piece = piece(10).beats(1, 1).beats(10, 3);
            piece.slur(from, "r6.3").slur("r6.4", "r10.3").passages()
        };
        assert_eq!(phrased("r1.1"), ["1-6", "7-10"]);
        assert_eq!(phrased("r2.1"), ["1-6", "7-10"]);
        // The repeat comes back after it.
        let left_out = piece(9).beats(1, 1).play(&[(1, 9), (2, 9)]);
        assert_eq!(left_out.passages(), ["1-5", "6-9", "2-5", "6-9"]);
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
    fn passages_share_an_id_only_when_they_play_the_same_measures() {
        let parts: [&[(usize, usize)]; 5] = [
            &[(1, 6), (1, 6), (7, 10)],
            &[(1, 8), (1, 7), (9, 12)],
            &[(1, 8), (1, 5)],
            &[(1, 4), (1, 8)],
            &[(1, 4), (1, 4), (1, 4), (5, 12), (5, 12)],
        ];
        for parts in parts {
            let piece = piece(12).play(parts);
            let passages: Vec<Passage> = piece.levels().into_iter().flatten().collect();
            for a in &passages {
                for b in &passages {
                    let same = piece.play[a.measures.clone()] == piece.play[b.measures.clone()];
                    assert_eq!(a.id() == b.id(), same, "{parts:?}: {} {}", a.id(), b.id());
                }
            }
        }
    }

    #[test]
    fn a_part_played_twice_is_climbed_once_at_each_level() {
        let levels = piece(8).play(&[(1, 8), (1, 8)]).levels();
        let note = |measure: u32| Note {
            key: 60,
            velocity: 80,
            on_ms: f64::from(measure) * 2000.,
            off_ms: f64::from(measure) * 2000. + 500.,
            hand: Hand::Right,
            part: 0,
            measure,
            element: None,
        };
        let starts = (0..16).map(|measure| f64::from(measure) * 2000.).collect();
        let timeline = Timeline::new((0..16).map(note).collect(), starts, 32_000.);
        let ladder = Ladder::new(&levels, &timeline, &BTreeMap::new()).unwrap();
        let climbed: Vec<&str> = ladder.climbs().iter().map(|c| c.id.as_str()).collect();
        assert_eq!(climbed, ["1-4", "5-8", "1-8", "1-8,1-8"]);
        assert_eq!(
            ladder.levels(),
            [vec![0, 1, 0, 1], vec![2, 2], vec![3]],
            "shown each time"
        );
    }

    #[test]
    fn a_da_capo_is_cut_at_its_fine_both_times() {
        let piece = piece(8).play(&[(1, 8), (1, 5)]);
        assert_eq!(piece.passages(), ["1-5", "6-8", "1-5"]);
    }

    #[test]
    fn a_repeat_from_inside_a_measure_starts_with_a_pickup_too() {
        // Measure 5 is the last beat of a bar, before the second part: both parts repeated.
        let piece = piece(13).beats(4, 3).beats(5, 1).beats(13, 3);
        let piece = piece.play(&[(1, 4), (1, 4), (5, 13), (5, 13)]);
        assert_eq!(
            piece.passages(),
            ["1-4", "1-4", "5-9", "10-13", "5-9", "10-13"]
        );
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
        // From the very middle of measure 3 too.
        let middle = piece(8).slur("r1.1", "r3.2").slur("r3.3", "r8.4");
        assert_eq!(middle.passages(), ["1-3", "4-8"]);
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
    fn a_slur_is_measured_as_it_is_played() {
        // One beat, from a pickup to the first full measure.
        let pickup = piece(9).beats(1, 1).slur("r1.1", "r2.1");
        assert_eq!(pickup.passages(), ["1-5", "6-9"]);
        // One beat, from measure 7 to the second ending, the first one written between them.
        let ending = piece(12).play(&[(1, 8), (1, 7), (9, 12)]);
        assert_eq!(
            ending.slur("r7.4", "r9.1").passages(),
            ["1-4", "5-8", "1-4", "5-7,9", "10-12"]
        );
    }

    #[test]
    fn a_slur_inside_a_phrase_starts_nothing() {
        let piece = piece(8)
            .slur("r6.1", "r7.4")
            .slur("r1.1", "r2.4")
            .slur("r1.1", "r8.4");
        assert_eq!(piece.passages(), ["1-4", "5-8"]);
    }

    #[test]
    fn the_phrases_are_the_upper_staffs_or_the_lowers_when_it_marks_none() {
        let left = piece(12)
            .slur("l1.1", "l3.4")
            .slur("l4.1", "l8.4")
            .slur("l9.1", "l11.4");
        assert_eq!(left.passages(), ["1-3", "4-8", "9-12"]);
        let both = left.slur("r1.1", "r5.4");
        assert_eq!(both.passages(), ["1-5", "6-9", "10-12"]);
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
