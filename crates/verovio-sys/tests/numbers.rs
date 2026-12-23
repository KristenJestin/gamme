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
        "{NOTE}<attributes><divisions>1000000</divisions></attributes>{rest}{NOTE}<forward><duration>294967294</duration></forward><attributes><clef><sign>F</sign><line>4</line></clef></attributes>"
    );
    // The first note is another voice's.
    let rest = rest.replacen("</duration>", "</duration><voice>2</voice>", 1);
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

fn key(steps: &str) -> String {
    let steps: String = steps
        .chars()
        .map(|step| format!("<key-step>{step}</key-step><key-alter>-1</key-alter>"))
        .collect();
    let attributes = format!("<key>{steps}</key><clef><sign>G</sign><line>1</line></clef>");
    score(&attributes, NOTE)
}

#[test]
fn a_key_of_no_step() {
    drawn("key-step", &key("H"));
}

#[test]
fn a_key_of_more_than_seven_flats() {
    drawn("key-flats", &key("BEADGCFB"));
}
