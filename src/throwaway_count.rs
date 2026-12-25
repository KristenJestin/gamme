//! Temporary (#140), never merged: the timelines before the fix (`timeline_before.rs`, the file of
//! `dev`) and after it, on the published pieces and on random scores.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use crate::engraver::{Engraved, Engraver};
use crate::{timeline, timeline_before};

fn both(engraved: &Engraved) -> (timeline_before::Timeline, timeline::Timeline) {
    let written: HashMap<String, timeline_before::Written> = engraved
        .written
        .iter()
        .map(|(id, it)| {
            let it = timeline_before::Written {
                staff: it.staff,
                key: it.key,
                octave: it.octave,
            };
            (id.clone(), it)
        })
        .collect();
    let before =
        timeline_before::Timeline::from_engraved(&engraved.midi, &engraved.events, &written);
    let after =
        timeline::Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written);
    (before.unwrap(), after.unwrap())
}

/// Past the test harness, which keeps what a passing test prints.
fn say(said: &str) {
    use std::io::Write as _;
    std::io::stderr().write_all(said.as_bytes()).unwrap();
}

#[test]
fn throwaway_published_pieces() {
    let folder = tempfile::tempdir().unwrap();
    let engraver = Engraver::start(Some(folder.path().join("gamme")));
    let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
    let mut pieces: Vec<_> = std::fs::read_dir(scores)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    pieces.sort();
    let (mut same, mut notes, mut measures) = (0, 0, 0);
    let mut said = String::from("\n");
    let count = pieces.len();
    for piece in pieces {
        let name = piece.file_name().unwrap().to_str().unwrap();
        let bytes = std::fs::read(&piece).unwrap();
        let (read, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
        let score = String::from_utf8(score).unwrap();
        let engraved = engraver.engrave_score(read.kind, score).unwrap();
        let (before, after) = both(&engraved);
        notes += after.notes().len();
        measures += after.measure_count();
        // Every note, time, measure, part and engraved note: a time is written whole.
        if format!("{before:?}") == format!("{after:?}") {
            same += 1;
            continue;
        }
        let moved = before.notes().iter().zip(after.notes());
        let apart = moved
            .clone()
            .map(|(a, b)| (a.on_ms - b.on_ms).abs())
            .fold(0., f64::max);
        let changed = moved
            .clone()
            .filter(|(a, b)| (a.on_ms - b.on_ms).abs() > 1e-6)
            .count();
        let elsewhere = moved.filter(|(a, b)| a.measure != b.measure).count();
        writeln!(
            said,
            "COUNT differs: {name}: {} and {} notes, {changed} moved, {apart:.3} ms at most, \
             {elsewhere} in another measure",
            before.notes().len(),
            after.notes().len(),
        )
        .unwrap();
    }
    writeln!(
        said,
        "COUNT published: {same} of {count} pieces the same, {notes} notes, {measures} measures"
    )
    .unwrap();
    say(&said);
}

/// How far each note of the Liszt starts from its engraved note in the timemap, before and after; then
/// its passages, with the notes of each hand in them before the fix.
#[test]
fn throwaway_liszt() {
    let folder = tempfile::tempdir().unwrap();
    let engraver = Engraver::start(Some(folder.path().join("gamme")));
    let name = "liszt-liebestraum-3.mxl";
    let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
    let bytes = std::fs::read(scores.join(name)).unwrap();
    let (read, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
    let score = String::from_utf8(score).unwrap();
    let engraved = engraver.engrave_score(read.kind, score).unwrap();
    let (before, after) = both(&engraved);
    let mut starts: HashMap<&str, Vec<f64>> = HashMap::new();
    for event in &engraved.events {
        for id in &event.on {
            starts.entry(id).or_default().push(event.tstamp);
        }
    }
    let gap = |element: Option<&str>, on: f64| {
        let starts = starts.get(element?)?.iter();
        Some(starts.map(|at| (at - on).abs()).fold(f64::MAX, f64::min))
    };
    let gaps_before = before.notes().iter();
    let gaps_before: Vec<_> = gaps_before
        .map(|note| gap(before.element(note), note.on_ms))
        .collect();
    let gaps_after = after.notes().iter();
    let gaps_after: Vec<_> = gaps_after
        .map(|note| gap(after.element(note), note.on_ms))
        .collect();
    let mut said = String::from("\n");
    for (when, gaps) in [("before", &gaps_before), ("after", &gaps_after)] {
        let known: Vec<f64> = gaps.iter().copied().flatten().collect();
        let most = known.iter().copied().fold(0., f64::max);
        let mean = known.iter().sum::<f64>() / known.len() as f64;
        writeln!(
            said,
            "LISZT {when}: {} notes, {} with their engraved note, {most:.4} ms from the timemap at \
             most, {mean:.4} on average",
            gaps.len(),
            known.len(),
        )
        .unwrap();
    }
    let pairs = gaps_before.iter().zip(&gaps_after);
    let pairs: Vec<(f64, f64)> = pairs.filter_map(|(a, b)| Some(((*a)?, (*b)?))).collect();
    let nearer = pairs.iter().filter(|(a, b)| b + 1e-6 < *a).count();
    let further: Vec<f64> = pairs.iter().map(|(a, b)| b - a).collect();
    let further: Vec<f64> = further.into_iter().filter(|by| *by > 1e-6).collect();
    let most = further.iter().copied().fold(0., f64::max);
    writeln!(
        said,
        "LISZT {nearer} notes nearer, {} further, by {most:.4} ms at most",
        further.len()
    )
    .unwrap();
    let same = before.notes().iter().zip(after.notes()).all(|(a, b)| {
        (a.key, a.measure, before.element(a)) == (b.key, b.measure, after.element(b))
    });
    writeln!(said, "LISZT same keys, measures and engraved notes: {same}").unwrap();
    for (level, passages) in crate::passages::of_engraved(&engraved).iter().enumerate() {
        for passage in passages {
            let of = |hand| {
                let notes = before.notes().iter().filter(|note| {
                    note.hand == hand && passage.measures.contains(&(note.measure as usize))
                });
                notes.count()
            };
            let (right, left) = (
                of(timeline_before::Hand::Right),
                of(timeline_before::Hand::Left),
            );
            writeln!(
                said,
                "LISZT passage {level} {} {right} {left}",
                passage.id()
            )
            .unwrap();
        }
    }
    say(&said);
}

struct Random(u64);

impl Random {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % most
    }
}

const STEPS: [(&str, u8); 12] = [
    ("C", 0),
    ("C", 1),
    ("D", 0),
    ("D", 1),
    ("E", 0),
    ("F", 0),
    ("F", 1),
    ("G", 0),
    ("G", 1),
    ("A", 0),
    ("A", 1),
    ("B", 0),
];

fn tempo(random: &mut Random) -> String {
    let bpm = 15 + random.below(186);
    format!(
        r#"<direction><direction-type><words>x</words></direction-type><sound tempo="{bpm}"/></direction>"#
    )
}

/// One voice, every note of measure `n` on the key 60 + n, measures of any length in 64th notes.
/// `kind`: 0 one tempo, 1 tempi on barlines, 2 some inside a measure too.
fn score(random: &mut Random, kind: u64) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0"?><score-partwise version="4.0"><part-list><score-part id="P1"><part-name>x</part-name></score-part></part-list><part id="P1">"#,
    );
    for measure in 0..6 + random.below(7) as usize {
        write!(xml, r#"<measure number="{}">"#, measure + 1).unwrap();
        if measure == 0 {
            xml += "<attributes><divisions>16</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>";
        }
        if measure == 0 || (kind > 0 && random.below(3) > 0) {
            xml += &tempo(random);
        }
        let (step, alter) = STEPS[measure % 12];
        for index in 0..1 + random.below(6) {
            if kind == 2 && index > 0 && random.below(4) == 0 {
                xml += &tempo(random);
            }
            let (length, name) = [
                (1, "64th"),
                (2, "32nd"),
                (4, "16th"),
                (8, "eighth"),
                (16, "quarter"),
                (32, "half"),
            ][random.below(6) as usize];
            write!(
                xml,
                "<note><pitch><step>{step}</step><alter>{alter}</alter><octave>{}</octave></pitch>\
                 <duration>{length}</duration><voice>1</voice><type>{name}</type></note>",
                4 + measure / 12
            )
            .unwrap();
        }
        xml += "</measure>";
    }
    xml + "</part></score-partwise>"
}

#[test]
fn throwaway_random_scores() {
    let folder = tempfile::tempdir().unwrap();
    let engraver = Engraver::start(Some(folder.path().join("gamme")));
    let mut random = Random(0x0140_2026_1225_0001);
    let mut said = String::from("\n");
    for (kind, name) in ["one tempo", "tempi on barlines", "tempi inside measures"]
        .into_iter()
        .enumerate()
    {
        let scores = [100, 400, 100][kind];
        let (mut notes, mut differ, mut backwards, mut unnamed) = (0, 0, 0, 0);
        let (mut wrong_before, mut wrong_after) = (0, 0);
        let (mut far_before, mut far_after) = (0f64, 0f64);
        for index in 0..scores {
            let score = score(&mut random, kind as u64);
            let engraved = engraver
                .engrave_score(crate::piece_file::Kind::MusicXml, score)
                .unwrap();
            let (before, after) = both(&engraved);
            differ += usize::from(format!("{before:?}") != format!("{after:?}"));
            notes += after.notes().len();
            // How far from the moment the timemap starts a note.
            let far = |on: f64| {
                let starts = engraved.events.iter().filter(|event| !event.on.is_empty());
                starts
                    .map(|event| (event.tstamp - on).abs())
                    .fold(f64::MAX, f64::min)
            };
            for note in before.notes() {
                wrong_before += usize::from(u32::from(note.key) != 60 + note.measure);
                far_before = far_before.max(far(note.on_ms));
            }
            for note in after.notes() {
                far_after = far_after.max(far(note.on_ms));
                backwards += usize::from(note.off_ms <= note.on_ms);
                unnamed += usize::from(note.element.is_none());
                if u32::from(note.key) != 60 + note.measure {
                    wrong_after += 1;
                    if wrong_after <= 8 {
                        let bar = after.measure_start_ms(usize::from(note.key) - 60);
                        writeln!(
                            said,
                            "COUNT left, {name}, {index}: {note:?}, barline {bar:?}"
                        )
                        .unwrap();
                    }
                }
            }
        }
        writeln!(
            said,
            "COUNT random, {name}: {scores} scores, {notes} notes, misplaced {wrong_before} before \
             and {wrong_after} after, {differ} scores differ, furthest from the timemap \
             {far_before:.1} ms before and {far_after:.1} after, {backwards} end before they start, \
             {unnamed} without their engraved note"
        )
        .unwrap();
    }
    say(&said);
}
