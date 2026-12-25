//! Scores whose numbers lead out of what Verovio counts with them: read safely, whatever checked them
//! before. Each is drawn in a process of its own, whose end is a failure here and not the end of the
//! tests. An address sanitizer sees more of them than a plain run, where reading past a table may go
//! unnoticed. The last ones count the work that some scores ask for, which grew faster than they do.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use verovio_sys::ffi;

/// The score [`drawn`] gives the process it starts.
const SCORE: &str = "VEROVIO_TEST_SCORE";

/// Draws a score in a process of its own.
fn drawn(name: &str, score: &str) {
    if let Err(how) = drawn_apart(name, score) {
        panic!("{name}: {how}");
    }
}

/// Draws, or refuses, each of these scores: what ends or never ends is told all together.
fn all_drawn(scores: &[(&str, String)]) {
    let ended: Vec<_> = scores
        .iter()
        .filter_map(|(name, score)| {
            let how = drawn_apart(name, score).err()?;
            Some(format!("{name}: {how}"))
        })
        .collect();
    assert!(ended.is_empty(), "{ended:#?}");
}

fn drawn_apart(name: &str, score: &str) -> Result<(), String> {
    let kind = match score.starts_with("<mei") {
        true => "mei",
        false => "musicxml",
    };
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("numbers-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("score").with_extension(kind);
    std::fs::write(&file, score).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_score_drawn_apart", "--nocapture"])
        .env(SCORE, &file)
        .spawn()
        .unwrap();
    let started = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(ended) if ended.success() => return Ok(()),
            Some(ended) => return Err(ended.to_string()),
            None if started.elapsed().as_secs() > 60 => {
                child.kill().unwrap();
                child.wait().unwrap();
                return Err("it never ended".into());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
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
    let kind = file.extension().unwrap().to_str().unwrap();
    assert!(ffi::set_input_from(toolkit.as_mut(), kind));
    let read = ffi::load_data(toolkit.as_mut(), &score);
    // What Verovio says it cannot read is refused by Gamme.
    if kind == "mei" && !matches!(read, Ok(true)) {
        return;
    }
    assert!(read.unwrap());
    let pages = ffi::page_count(toolkit.as_mut()).unwrap();
    assert!(pages > 0);
    for page in 1..=pages {
        ffi::render_to_svg(toolkit.as_mut(), page, false).unwrap();
    }
    // So is what our corrections stop as it is timed (`build.rs`).
    match ffi::render_to_timemap(toolkit.as_mut(), "{}") {
        Err(why) if why.what().contains("never end") => return,
        timed => timed.unwrap(),
    };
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

/// A chord's name and a tempo are placed as words are.
#[test]
fn a_chord_and_a_tempo_far_away() {
    let mut scores = Vec::new();
    for (chord, tempo, offset) in [
        ("chord-ahead", "tempo-ahead", i32::MAX),
        ("chord-behind", "tempo-behind", i32::MIN),
    ] {
        let offset = format!("<offset>{offset}</offset>");
        let named = format!(
            "<harmony><root><root-step>C</root-step></root><kind>major</kind>{offset}</harmony>"
        );
        let played = format!("<sound tempo=\"60\">{offset}</sound>");
        scores.push((chord, score("", &format!("{NOTE}{named}"))));
        scores.push((tempo, score("", &format!("{NOTE}{played}"))));
    }
    all_drawn(&scores);
}

/// Figures of measures with no note were placed one after another.
#[test]
fn figures_that_never_end() {
    let figures = "<figured-bass><figure><figure-number>6</figure-number></figure><duration>1000000000</duration></figured-bass>".repeat(2);
    let next = "</measure><measure number=\"2\">";
    drawn("figures", &score("", &format!("{figures}{next}{figures}")));
}

/// A clef at the start of a measure is put at the end of the one before, whose length is counted.
#[test]
fn a_clef_after_a_measure_counted_in_millionths() {
    let note = NOTE.replace("<duration>1<", "<duration>1000000<");
    let clef = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>";
    let time = "<time><beats>600</beats><beat-type>128</beat-type></time>";
    let rest = format!("{note}{note}</measure><measure number=\"2\">{clef}{note}");
    let score = score(time, &rest).replace("<divisions>1<", "<divisions>1000000<");
    drawn("clef-millionths", &score);
}

/// A note after 5,000 measures of silence, each as long as a measure may be.
#[test]
fn a_note_after_a_silence_of_years() {
    let start = "<time><beats>1000</beats><beat-type>1</beat-type></time><measure-style><multiple-rest>5000</multiple-rest></measure-style>";
    let silent = "</measure><measure number=\"2\">".repeat(5_000);
    drawn("years", &score(start, &format!("{silent}{NOTE}")));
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

/// A part that says how many staves it has once it has started: at its first notes, or later.
#[test]
fn staves_declared_late() {
    let late = "<attributes><staves>2</staves><clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>";
    let below = NOTE.replace("</type>", "</type><staff>2</staff>");
    let next = format!("{NOTE}</measure><measure number=\"2\">{late}{NOTE}{below}");
    all_drawn(&[
        ("staves-first", score("", &format!("{late}{NOTE}{below}"))),
        ("staves-after", score("", &format!("{NOTE}{late}{below}"))),
        ("staves-next", score("", &next)),
        // The clef comes after notes of its staff.
        ("staves-clef", score("", &format!("{next}{late}{below}"))),
    ]);
}

/// An MEI score of one measure: what its layer holds, and what comes after its staff.
fn mei(layer: &str, after: &str) -> String {
    format!(
        r#"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>Dance</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score><scoreDef meter.count="4" meter.unit="4"><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2"/></staffGrp></scoreDef><section><measure n="1"><staff n="1"><layer n="1">{layer}</layer></staff>{after}</measure></section></score></mdiv></body></music></mei>"#
    )
}

/// Two notes of an MEI score, named `a` and `b`.
const PAIR: &str = r#"<note xml:id="a" pname="c" oct="4" dur="4"/><note xml:id="b" pname="e" oct="4" dur="4"/>"#;

#[test]
fn a_staff_that_is_not_defined() {
    let score = mei(PAIR, "").replace("<staff n=\"1\">", "<staff n=\"2\">");
    drawn("no-definition", &score);
}

/// What belongs to a note, with none.
#[test]
fn what_is_of_no_note() {
    let alone = [
        ("artic", "<artic artic=\"stacc\"/>"),
        ("verse", "<verse n=\"1\"><syl>la</syl></verse>"),
        ("refrain", "<refrain><syl>la</syl></refrain>"),
        ("volta", "<volta><syl>la</syl></volta>"),
        ("syl", "<syl con=\"u\">la</syl><syl con=\"u\">la</syl>"),
        ("stem", "<stem/>"),
        ("tab-dur-sym", "<tabDurSym/>"),
        ("key-accid", "<keyAccid pname=\"c\" accid=\"s\"/>"),
        ("accid", "<accid accid=\"s\"/>"),
        ("dot", "<dot/>"),
        ("custos", "<custos pname=\"c\" oct=\"4\"/>"),
    ];
    all_drawn(&alone.map(|(name, what)| (name, mei(&format!("{what}{PAIR}{what}"), ""))));
}

/// What stands for an element of another kind.
#[test]
fn what_stands_for_another_kind() {
    let beam = r#"<beam xml:id="g"><note pname="c" oct="4" dur="8"/><note pname="d" oct="4" dur="8"/></beam>"#;
    let scores = [
        ("rest-note", "rest", "a"),
        ("note-beam", "note", "g"),
        ("note-measure", "note", "m"),
        ("note-staff", "note", "s"),
        ("chord-note", "chord", "a"),
        ("chord-measure", "chord", "m"),
        ("beam-note", "beam", "a"),
        ("beam-measure", "beam", "m"),
        ("tuplet-note", "tuplet", "a"),
        ("rest-direction", "rest", "d"),
        ("space-beam", "space", "g"),
    ];
    all_drawn(&scores.map(|(name, kind, target)| {
        let layer = format!("{PAIR}{beam}<{kind} sameas=\"#{target}\"/>");
        let score = mei(&layer, r#"<dir xml:id="d" tstamp="1">slow</dir>"#)
            .replace("<measure n", "<measure xml:id=\"m\" n")
            .replace("<staff n", "<staff xml:id=\"s\" n");
        (name, score)
    }));
}

/// What stands for an element that stands for another, of its kind or not, there or not.
#[test]
fn what_stands_for_what_stands_for_another() {
    let beam = r#"<beam xml:id="g"><note pname="c" oct="4" dur="8"/><note pname="d" oct="4" dur="8"/></beam>"#;
    let scores = [
        ("chain", r##"<beam xml:id="h" sameas="#g"/><beam sameas="#h"/>"##),
        ("chain-forward", r##"<beam sameas="#h"/><beam xml:id="h" sameas="#g"/>"##),
        ("chain-kind", r##"<note xml:id="h" sameas="#g"/><note sameas="#h"/>"##),
        ("chain-kinds", r##"<beam xml:id="h" sameas="#a"/><beam sameas="#h"/>"##),
        ("chain-nowhere", r##"<beam xml:id="h" sameas="#none"/><beam sameas="#h"/>"##),
        ("chain-rest", r##"<rest xml:id="r" dur="4"/><rest xml:id="h" sameas="#r"/><rest sameas="#h"/>"##),
    ];
    all_drawn(&scores.map(|(name, what)| (name, mei(&format!("{PAIR}{beam}{what}"), ""))));
}

/// The meters of a group that do not say what they count.
#[test]
fn meters_of_no_unit() {
    let mut scores = Vec::new();
    for func in ["mixed", "interchanging", "alternating"] {
        for (name, meters) in [
            ("sign", r#"<meterSig count="3" unit="4"/><meterSig sym="cut"/>"#),
            ("signs", r#"<meterSig sym="common"/><meterSig sym="cut"/>"#),
            ("count", r#"<meterSig count="3"/><meterSig count="6" unit="8"/>"#),
            ("nothing", "<meterSig/><meterSig/>"),
            ("zero", r#"<meterSig count="3" unit="0"/><meterSig count="3" unit="4"/>"#),
        ] {
            let group = format!("<scoreDef><meterSigGrp func=\"{func}\">{meters}</meterSigGrp>");
            let score = mei(PAIR, "").replace("<scoreDef meter.count=\"4\" meter.unit=\"4\">", &group);
            scores.push((format!("meter-{func}-{name}"), score));
        }
    }
    let scores: Vec<_> = scores
        .iter()
        .map(|(name, score)| (name.as_str(), score.clone()))
        .collect();
    all_drawn(&scores);
}

/// What is placed on a group of notes, which has no place of its own.
#[test]
fn what_is_placed_on_a_group() {
    let notes = r#"<note pname="c" oct="4" dur="4"/><note pname="e" oct="4" dur="4"/>"#;
    let layer = format!(
        "{PAIR}<fTrem xml:id=\"t\" beams=\"3\">{notes}</fTrem><graceGrp xml:id=\"g\">{}</graceGrp>{PAIR}",
        r#"<note grace="acc" pname="c" oct="5" dur="8"/>"#
    )
    .replacen(PAIR, &PAIR.replace("id=\"", "id=\"first-"), 1);
    let mut scores = Vec::new();
    for (group, at) in [("tremolo", "t"), ("graces", "g")] {
        for (name, what) in [
            ("pedal", format!("<pedal dir=\"down\" staff=\"1\" startid=\"#{at}\"/>")),
            ("harm", format!("<harm staff=\"1\" startid=\"#{at}\">C</harm>")),
            ("dynam", format!("<dynam staff=\"1\" startid=\"#{at}\">p</dynam>")),
            ("fermata", format!("<fermata staff=\"1\" startid=\"#{at}\"/>")),
            ("slur", format!("<slur startid=\"#{at}\" endid=\"#b\"/>")),
            ("hairpin", format!("<hairpin form=\"cres\" startid=\"#first-a\" endid=\"#{at}\"/>")),
        ] {
            scores.push((format!("{group}-{name}"), mei(&layer, &what)));
        }
    }
    let scores: Vec<_> = scores
        .iter()
        .map(|(name, score)| (name.as_str(), score.clone()))
        .collect();
    all_drawn(&scores);
}

#[test]
fn an_octave_line_on_a_staff_of_no_layer() {
    let line = r#"<octave staff="2" tstamp="1" tstamp2="0m+2" dis="8" dis.place="above"/>"#;
    let score = mei(PAIR, &format!("<staff n=\"2\"/>{line}")).replace(
        "</staffGrp>",
        r#"<staffDef n="2" lines="5" clef.shape="G" clef.line="2"/></staffGrp>"#,
    );
    drawn("octave-no-layer", &score);
}

#[test]
fn a_direction_that_goes_on_to_none() {
    let scores = [
        ("next-nowhere", "<dir xml:id=\"d\">b</dir>", "d"),
        ("next-note", "", "b"),
        ("next-measure", "", "m"),
    ];
    all_drawn(&scores.map(|(name, more, next)| {
        let first = format!("<dir tstamp=\"1\" extender=\"true\" next=\"#{next}\">a</dir>");
        let score = mei(PAIR, &format!("{first}{more}"));
        (name, score.replace("<measure n", "<measure xml:id=\"m\" n"))
    }));
}

#[test]
fn a_beam_over_what_has_no_duration() {
    let layer = format!("<clef xml:id=\"c\" shape=\"G\" line=\"2\"/>{PAIR}");
    let scores = [("beam-clef", "#c #a #b"), ("beam-measure-of", "#m #a #b"), ("beam-staff", "#a #s #b")];
    all_drawn(&scores.map(|(name, plist)| {
        let beam = format!("<beamSpan startid=\"#a\" endid=\"#b\" plist=\"{plist}\"/>");
        let score = mei(&layer, &beam)
            .replace("<measure n", "<measure xml:id=\"m\" n")
            .replace("<staff n", "<staff xml:id=\"s\" n");
        (name, score)
    }));
}

#[test]
fn a_hairpin_of_no_length() {
    let hairpin = |form: &str| {
        format!("<hairpin form=\"{form}\" niente=\"true\" staff=\"1\" startid=\"#a\" endid=\"#a\" startho=\"0\" endho=\"0\"/><hairpin form=\"{form}\" niente=\"true\" staff=\"1\" tstamp=\"2\" tstamp2=\"0m+2\"/>")
    };
    all_drawn(&[
        ("hairpin-opens", mei(PAIR, &hairpin("cres"))),
        ("hairpin-closes", mei(PAIR, &hairpin("dim"))),
    ]);
}

/// Placed on what is no place in a measure, or almost where it starts.
#[test]
fn what_starts_nowhere_or_ends_at_once() {
    let whole = |after: &str| {
        mei(PAIR, after).replace("<measure n", "<measure xml:id=\"m\" n")
    };
    let hairpin = |form: &str| {
        let of = |end: &str| {
            format!("<hairpin form=\"{form}\" niente=\"true\" staff=\"1\" tstamp=\"2.5\" tstamp2=\"0m+2.{end}\"/>")
        };
        whole(&["5005", "501", "502", "505", "51", "52", "55"].map(of).concat())
    };
    all_drawn(&[
        ("reh-measure", whole("<reh startid=\"#m\">A</reh>")),
        ("reh-nowhere", whole("<reh startid=\"#none\">A</reh>")),
        ("hairpin-short-opens", hairpin("cres")),
        ("hairpin-short-closes", hairpin("dim")),
    ]);
}

#[test]
fn a_beam_over_nothing_it_can_join() {
    let clef = format!("<clef xml:id=\"c\" shape=\"G\" line=\"2\"/>{PAIR}");
    let plucked = format!(
        "{PAIR}<tabGrp dur=\"8\"><note xml:id=\"t\" tab.course=\"1\" tab.fret=\"0\"/></tabGrp>"
    );
    let beam = |end: &str, plist: &str| {
        format!("<beamSpan staff=\"1\" startid=\"#a\" endid=\"#{end}\" {plist}/>")
    };
    all_drawn(&[
        ("beam-nothing", mei(&clef, &beam("b", "plist=\"#c\""))),
        ("beam-plucked", mei(&plucked, &beam("b", "plist=\"#t #a\""))),
        ("beam-to-plucked", mei(&plucked, &beam("t", ""))),
    ]);
}

#[test]
fn an_ossia_of_no_layer() {
    let ossia = "<ossia><oStaff n=\"1\"/></ossia>";
    let with = format!("<ossia><oStaff n=\"1\"/><staff n=\"1\"><layer n=\"1\">{PAIR}</layer></staff></ossia>");
    let notes = r#"<layer n="1"><note pname="c" oct="4" dur="2"/></layer>"#;
    let hidden = format!("<ossia><staff n=\"1\">{notes}</staff><oStaff n=\"1\" visible=\"false\">{notes}</oStaff></ossia>");
    all_drawn(&[
        ("ossia-alone", mei(PAIR, ossia)),
        ("ossia-beside", mei(PAIR, &with)),
        ("ossia-hidden", mei(PAIR, &hidden)),
        ("ossia-shown", mei(PAIR, &hidden.replace(" visible=\"false\"", ""))),
    ]);
}

#[test]
fn an_image_of_no_zone() {
    let score = mei(PAIR, "")
        .replace("<measure n", "<measure facs=\"#none\" n")
        .replace("<staff n", "<staff facs=\"#none\" n")
        .replace("<body>", "<facsimile><surface/></facsimile><body>");
    drawn("no-zone", &score);
}

#[test]
fn a_key_of_no_step() {
    let key = "<key><key-step>H</key-step><key-alter>-1</key-alter></key><clef><sign>G</sign><line>1</line></clef>";
    drawn("key-step", &score(key, NOTE));
}

/// How much of its work Verovio does, counted and not timed: a busy machine changes nothing of it. The
/// linker sends here what the rest of Verovio calls by these names (`COUNTED` in `build.rs`).
mod counted {
    use std::cell::Cell;
    use std::ffi::{c_int, c_void};

    thread_local! {
        static COMPARED: Cell<u64> = const { Cell::new(0) };
        static COPIED: Cell<u64> = const { Cell::new(0) };
        static ADDED: Cell<u64> = const { Cell::new(0) };
    }

    fn count(what: &'static std::thread::LocalKey<Cell<u64>>) {
        what.set(what.get() + 1);
    }

    /// How many notes are compared with another by `work`, on this thread.
    pub fn compared(work: impl FnOnce()) -> u64 {
        COMPARED.set(0);
        work();
        COMPARED.get()
    }

    /// How many MIDI events are copied by `work`, on this thread, and how many are played again.
    pub fn copied_and_added(work: impl FnOnce()) -> (u64, u64) {
        COPIED.set(0);
        ADDED.set(0);
        work();
        (COPIED.get(), ADDED.get())
    }

    extern "C" {
        #[link_name = "__real__ZNK3vrv4Note16IsEnharmonicWithEPKS0_"]
        fn is_enharmonic_with(note: *const c_void, other: *const c_void) -> bool;
        #[link_name = "__real__ZN3smf9MidiEventaSERKS0_"]
        fn copy_over(event: *mut c_void, other: *const c_void) -> *mut c_void;
        #[link_name = "__real__ZN3smf9MidiEventC1ERKS0_"]
        fn copy_new(event: *mut c_void, other: *const c_void);
        #[link_name = "__real__ZN3smf8MidiFile8addEventEiiRSt6vectorIhSaIhEE"]
        fn add(file: *mut c_void, track: c_int, tick: c_int, bytes: *mut c_void) -> *mut c_void;
    }

    #[export_name = "__wrap__ZNK3vrv4Note16IsEnharmonicWithEPKS0_"]
    unsafe extern "C" fn count_compared(note: *const c_void, other: *const c_void) -> bool {
        count(&COMPARED);
        // SAFETY: Verovio's own call, passed on as it came.
        unsafe { is_enharmonic_with(note, other) }
    }

    #[export_name = "__wrap__ZN3smf9MidiEventaSERKS0_"]
    unsafe extern "C" fn count_copied_over(
        event: *mut c_void,
        other: *const c_void,
    ) -> *mut c_void {
        count(&COPIED);
        // SAFETY: as above.
        unsafe { copy_over(event, other) }
    }

    #[export_name = "__wrap__ZN3smf9MidiEventC1ERKS0_"]
    unsafe extern "C" fn count_copied_new(event: *mut c_void, other: *const c_void) {
        count(&COPIED);
        // SAFETY: as above.
        unsafe { copy_new(event, other) }
    }

    #[export_name = "__wrap__ZN3smf8MidiFile8addEventEiiRSt6vectorIhSaIhEE"]
    unsafe extern "C" fn count_added(
        file: *mut c_void,
        track: c_int,
        tick: c_int,
        bytes: *mut c_void,
    ) -> *mut c_void {
        count(&ADDED);
        // SAFETY: as above.
        unsafe { add(file, track, tick, bytes) }
    }
}

/// A toolkit that reads scores of this kind, its resources in a folder of this name.
fn toolkit(name: &str, kind: &str) -> cxx::UniquePtr<ffi::Toolkit> {
    let resources = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("counted-{name}"));
    let _ = std::fs::remove_dir_all(&resources);
    std::fs::create_dir_all(&resources).unwrap();
    verovio_sys::DATA.extract(&resources).unwrap();
    let mut toolkit = ffi::new_toolkit(false);
    let path = resources.to_str().unwrap();
    assert!(ffi::set_resource_path(toolkit.pin_mut(), path));
    assert!(ffi::set_input_from(toolkit.pin_mut(), kind));
    toolkit
}

/// How many notes are compared to read these measures. A last one stops the reading, with a tempo that
/// is no number: nothing is drawn.
fn compared_to_read(name: &str, measures: &str) -> u64 {
    let stop = "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>1e999</per-minute></metronome></direction-type></direction>";
    let rest = format!("{measures}</measure><measure number=\"last\">{stop}");
    let mut toolkit = toolkit(name, "musicxml");
    let score = score("", &rest);
    counted::compared(|| assert!(ffi::load_data(toolkit.pin_mut(), &score).is_err()))
}

/// A note of no length on this step, with as many ties of this kind (`start`, `stop`).
fn tied(step: char, kind: &str, count: usize) -> String {
    let ties = format!("<tied type=\"{kind}\"/>").repeat(count);
    NOTE.replace("<step>C<", &format!("<step>{step}<"))
        .replace("<duration>1<", "<duration>0<")
        .replace("</note>", &format!("<notations>{ties}</notations></note>"))
}

/// Ties that no note ends stay open to the end of the score, and each end of another was compared with
/// all of them, three times: twenty times as many cost no more here.
#[test]
fn ties_left_open_are_not_all_compared_with_each_end() {
    let compared = |name: &str, measures: usize, ties: usize| {
        let open = format!(
            "{}</measure><measure number=\"next\">",
            tied('C', "start", ties)
        )
        .repeat(measures);
        let ends = tied('D', "stop", 1).repeat(100);
        compared_to_read(name, &format!("{open}{ends}"))
    };
    let few = compared("ties-few", 1, 1_000);
    let many = compared("ties-many", 5, 4_000);
    assert!(few >= 100_000, "the notes compared are not counted: {few}");
    assert!(
        many < few * 2,
        "{many} notes compared with 20,000 ties open, and {few} with 1,000"
    );
}

/// The end of a tie was kept once for each tie open on its key, and each of those compared with all that
/// was kept. It is sixteen times at most: no more work than sixteen times as many ends of no tie.
#[test]
fn the_end_of_a_tie_is_not_kept_for_each_one_open() {
    let compared = |name: &str, step: char, ends: usize| {
        // The last tie open is another key's, or an end would be its own at once. The ends are where the
        // ties start: they end none.
        let open = format!("{}{}", tied('C', "start", 999), tied('D', "start", 1));
        compared_to_read(
            name,
            &format!("{open}{}", tied(step, "stop", 1).repeat(ends)),
        )
    };
    let of_none = compared("ends-of-none", 'E', 160);
    let of_all = compared("ends-of-all", 'C', 10);
    assert!(
        of_none >= 160_000,
        "the notes compared are not counted: {of_none}"
    );
    assert!(
        of_all <= of_none,
        "{of_all} notes compared for 10 ends of 999 ties, and {of_none} for 160 of none"
    );
}

/// All that is played before a slash was copied to be looked at, for each slash: twice the score was
/// four times the copies. No more is copied than what the slashes play.
#[test]
fn what_is_played_before_a_slash_is_not_copied_for_each() {
    let notes = r#"<note pname="c" oct="4" dur="4"/>"#.repeat(400);
    let score = mei(&format!("{notes}{}", "<beatRpt/>".repeat(400)), "");
    let mut toolkit = toolkit("slashes", "mei");
    assert!(ffi::load_data(toolkit.pin_mut(), &score).unwrap());
    let (copied, added) = counted::copied_and_added(|| {
        ffi::render_to_midi(toolkit.pin_mut()).unwrap();
    });
    // The start and the end of the note each slash plays.
    assert_eq!(added, 800, "the events the slashes play");
    assert!(
        copied <= added,
        "{copied} events copied for the {added} that 400 slashes play"
    );
}
