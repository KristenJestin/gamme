//! Scores whose numbers lead out of what Verovio counts with them: read safely, whatever checked them
//! before. Each is drawn in a process of its own, whose end is a failure here and not the end of the
//! tests. An address sanitizer sees more of them than a plain run, where reading past a table may go
//! unnoticed.

use std::path::{Path, PathBuf};
use std::process::Command;

use verovio_sys::ffi;

/// The score [`drawn`] gives the process it starts.
const SCORE: &str = "VEROVIO_TEST_SCORE";

/// Draws a score in a process of its own.
fn drawn(name: &str, score: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("numbers-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("score.musicxml");
    std::fs::write(&file, score).unwrap();
    let ended = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_score_drawn_apart", "--nocapture"])
        .env(SCORE, &file)
        .status()
        .unwrap();
    assert!(ended.success(), "{name}: {ended}");
}

/// Not a test: the process [`drawn`] starts.
#[test]
fn the_score_drawn_apart() {
    let Some(file) = std::env::var_os(SCORE).map(PathBuf::from) else {
        return;
    };
    let resources = file.with_file_name("data");
    std::fs::create_dir(&resources).unwrap();
    verovio_sys::DATA.extract(&resources).unwrap();
    let score = std::fs::read_to_string(&file).unwrap();

    let mut toolkit = ffi::new_toolkit(false);
    let mut toolkit = toolkit.pin_mut();
    assert!(ffi::set_resource_path(
        toolkit.as_mut(),
        resources.to_str().unwrap()
    ));
    assert!(ffi::set_input_from(toolkit.as_mut(), "musicxml"));
    assert!(ffi::load_data(toolkit.as_mut(), &score).unwrap());
    let pages = ffi::page_count(toolkit.as_mut()).unwrap();
    assert!(pages > 0);
    for page in 1..=pages {
        ffi::render_to_svg(toolkit.as_mut(), page, false).unwrap();
    }
    ffi::render_to_timemap(toolkit.as_mut(), "{}").unwrap();
    ffi::render_to_midi(toolkit.as_mut()).unwrap();
    ffi::get_mei(toolkit.as_mut(), "{}").unwrap();
}

const NOTE: &str = "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>";

/// A score of one part and one measure: its first `<attributes>`, then `rest`.
fn score(attributes: &str, rest: &str) -> String {
    format!(
        r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>1</divisions>{attributes}</attributes>{rest}</measure></part></score-partwise>"#
    )
}

fn octave_line(staff: u8) -> String {
    ["down", "stop"]
        .map(|kind| {
            format!(
                r#"<direction><direction-type><octave-shift type="{kind}" size="8"/></direction-type><staff>{staff}</staff></direction>{NOTE}"#
            )
        })
        .concat()
}

#[test]
fn an_octave_line_of_no_staff() {
    drawn("octave-line", &score("", &octave_line(9)));
}

/// What a part says first of its staves is not what is read the second time.
#[test]
fn a_part_listed_twice() {
    let rest = format!("{NOTE}<attributes/>{}", octave_line(2));
    let part = r#"<score-part id="P1"><part-name>Piano</part-name></score-part>"#;
    let twice = score("<staves>2</staves>", &rest).replace(part, &part.repeat(2));
    drawn("part-twice", &twice);
}

#[test]
fn a_part_of_no_staff() {
    drawn("no-staff", &score("<staves>0</staves>", NOTE));
}

#[test]
fn a_clef_before_the_start_of_the_measure() {
    let rest = format!(
        "<backup><duration>4</duration></backup>{NOTE}<forward><duration>3</duration></forward><attributes><clef><sign>F</sign><line>4</line></clef></attributes>"
    );
    drawn("backup", &score("", &rest));
}

/// The time of the rests of a chord is not counted: enough of it was a time before the measure.
#[test]
fn a_clef_after_rests_that_never_end() {
    let rest = r#"<note print-object="no"><chord/><rest/><duration>1000000000</duration></note>"#
        .repeat(4);
    let rest = format!(
        "<attributes><divisions>1000000</divisions></attributes>{rest}{NOTE}<forward><duration>294967295</duration></forward><attributes><clef><sign>F</sign><line>4</line></clef></attributes>"
    );
    drawn("rests", &score("", &rest));
}

/// A note of a tablature.
fn plucked(pitch: &str, string: u8, fret: u8) -> String {
    let note = format!(
        "<note>{pitch}<duration>4</duration><type>whole</type><notations><technical><string>{string}</string><fret>{fret}</fret></technical></notations></note>"
    );
    score("<clef><sign>TAB</sign><line>5</line></clef>", &note)
}

#[test]
fn a_fret_past_the_lowest_note() {
    let pitch = "<pitch><step>E</step><octave>2</octave></pitch>";
    drawn("fret", &plucked(pitch, 6, 50));
}

#[test]
fn a_string_the_instrument_does_not_have() {
    drawn("string", &plucked("<unpitched/>", 7, 0));
}

/// A word placed this far from where it is written.
fn placed(offset: i32) -> String {
    format!(
        "<direction><direction-type><words>slow</words></direction-type><offset>{offset}</offset><sound tempo=\"60\"/></direction>"
    )
}

#[test]
fn a_word_far_ahead() {
    drawn("ahead", &score("", &format!("{NOTE}{}", placed(i32::MAX))));
}

#[test]
fn a_word_far_behind() {
    drawn("behind", &score("", &format!("{NOTE}{}", placed(i32::MIN))));
}

/// Verovio counts by the first note then, which may be too short for it.
#[test]
fn a_score_that_does_not_say_how_it_counts() {
    let rest = format!("<forward><duration>9000</duration></forward>{}{NOTE}", placed(3));
    for (name, kind) in [("no-divisions", "quarter"), ("divisions-of-none", "breve")] {
        let score = score("", &rest)
            .replace("<divisions>1</divisions>", "")
            .replace("quarter", kind);
        drawn(name, &score);
    }
}

#[test]
fn a_rest_of_no_measure() {
    let none = "<measure-style><multiple-rest>0</multiple-rest></measure-style>";
    let rest = "<note><rest/><duration>1</duration></note></measure><measure number=\"2\">";
    drawn("multiple-rest", &score(none, &format!("{rest}{NOTE}")));
}

#[test]
fn a_clef_far_away() {
    for line in [-32_000, 32_000] {
        let clef = format!("<clef><sign>G</sign><line>{line}</line></clef>");
        drawn("clef-line", &score(&clef, NOTE));
    }
}

#[test]
fn a_note_of_too_many_dots() {
    let dots = format!("</type>{}", "<dot/>".repeat(40));
    drawn("dots", &score("", &NOTE.replace("</type>", &dots)));
}

/// Two parts whose measures have other numbers: the second one's were put in the wrong ones, or in
/// none.
#[test]
fn parts_that_number_their_measures_apart() {
    let first = score("", &format!("{NOTE}</measure><measure number=\"2\">{NOTE}"));
    let part = first.find("<part id").unwrap()..first.find("</score-partwise>").unwrap();
    for (name, numbers) in [("numbers-swapped", ["2", "1"]), ("numbers-other", ["5", "6"])] {
        let clef = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes></measure>";
        let second = first[part.clone()]
            .replace("P1", "P2")
            .replace("</measure>", clef)
            .replace("number=\"1\"", "number=\"first\"")
            .replace("number=\"2\"", &format!("number=\"{}\"", numbers[1]))
            .replace("number=\"first\"", &format!("number=\"{}\"", numbers[0]));
        let two = format!("{}{second}</score-partwise>", &first[..part.end]).replace(
            "</part-list>",
            "<score-part id=\"P2\"><part-name>Flute</part-name></score-part></part-list>",
        );
        drawn(name, &two);
    }
}

/// Its notes are named as Verovio names the copies of what is played again, two of them alike: the list
/// of their copies grows, and moves, while it is read.
#[test]
fn notes_named_as_their_copies() {
    let notes: String = ["a", "a-rend2", "a-rend2"]
        .map(|id| NOTE.replace("<note>", &format!("<note id=\"{id}\">")))
        .concat();
    let again = "<barline location=\"right\"><repeat direction=\"backward\" times=\"6\"/></barline>";
    drawn("copies", &score("", &format!("{notes}{again}")));
}

#[test]
fn a_key_of_no_step() {
    let key = "<key><key-step>H</key-step><key-alter>-1</key-alter></key><clef><sign>G</sign><line>1</line></clef>";
    drawn("key-step", &score(key, NOTE));
}
