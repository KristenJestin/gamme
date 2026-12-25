//! What the scores cost in time, near the most that Gamme lets through. Never merged.

use std::ffi::c_void;
use std::path::Path;
use std::time::Instant;

use verovio_sys::ffi;

// The linker sends the calls here in every test program.
extern "C" {
    #[link_name = "__real__ZNK3vrv4Note16IsEnharmonicWithEPKS0_"]
    fn is_enharmonic_with(note: *const c_void, other: *const c_void) -> bool;
    #[link_name = "__real__ZN3smf9MidiEventaSERKS0_"]
    fn copy_over(event: *mut c_void, other: *const c_void) -> *mut c_void;
    #[link_name = "__real__ZN3smf9MidiEventC1ERKS0_"]
    fn copy_new(event: *mut c_void, other: *const c_void);
    #[link_name = "__real__ZN3smf8MidiFile8addEventEiiRSt6vectorIhSaIhEE"]
    fn add(file: *mut c_void, track: i32, tick: i32, bytes: *mut c_void) -> *mut c_void;
}

#[export_name = "__wrap__ZN3smf8MidiFile8addEventEiiRSt6vectorIhSaIhEE"]
unsafe extern "C" fn d(file: *mut c_void, track: i32, tick: i32, bytes: *mut c_void) -> *mut c_void {
    unsafe { add(file, track, tick, bytes) }
}

#[export_name = "__wrap__ZNK3vrv4Note16IsEnharmonicWithEPKS0_"]
unsafe extern "C" fn a(note: *const c_void, other: *const c_void) -> bool {
    unsafe { is_enharmonic_with(note, other) }
}

#[export_name = "__wrap__ZN3smf9MidiEventaSERKS0_"]
unsafe extern "C" fn b(event: *mut c_void, other: *const c_void) -> *mut c_void {
    unsafe { copy_over(event, other) }
}

#[export_name = "__wrap__ZN3smf9MidiEventC1ERKS0_"]
unsafe extern "C" fn c(event: *mut c_void, other: *const c_void) {
    unsafe { copy_new(event, other) }
}

const NOTE: &str = "<note><pitch><step>C</step><octave>4</octave></pitch><duration>0</duration><type>quarter</type></note>";

fn tied(step: char, kind: &str, count: usize) -> String {
    let ties = format!("<tied type=\"{kind}\"/>").repeat(count);
    NOTE.replace("<step>C<", &format!("<step>{step}<"))
        .replace("</note>", &format!("<notations>{ties}</notations></note>"))
}

fn toolkit(name: &str, kind: &str) -> cxx::UniquePtr<ffi::Toolkit> {
    let resources = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("figures-{name}"));
    let _ = std::fs::remove_dir_all(&resources);
    std::fs::create_dir_all(&resources).unwrap();
    verovio_sys::DATA.extract(&resources).unwrap();
    let mut toolkit = ffi::new_toolkit(false);
    assert!(ffi::set_resource_path(toolkit.pin_mut(), resources.to_str().unwrap()));
    assert!(ffi::set_input_from(toolkit.pin_mut(), kind));
    toolkit
}

fn read(name: &str, measures: &str) {
    let stop = "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>1e999</per-minute></metronome></direction-type></direction>";
    let score = format!(
        r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>1</divisions></attributes>{measures}</measure><measure number="last">{stop}</measure></part></score-partwise>"#
    );
    let mut toolkit = toolkit(name, "musicxml");
    let started = Instant::now();
    assert!(ffi::load_data(toolkit.pin_mut(), &score).is_err());
    println!("FIGURE {name}: read in {:?}", started.elapsed());
}

#[test]
fn ties() {
    let open = format!("{}</measure><measure number=\"n\">", tied('C', "start", 4_000)).repeat(5);
    let ends = tied('D', "stop", 1).repeat(1_000);
    read("20,000 ties open, 1,000 ends", &format!("{open}{ends}"));
    let open = format!("{}{}", tied('C', "start", 999), tied('D', "start", 1));
    read("1,000 ties open, 100 ends of them", &format!("{open}{}", tied('C', "stop", 1).repeat(100)));
}

#[test]
fn slashes() {
    let measure = |layer: &str| format!(r#"<measure n="1"><staff n="1"><layer n="1">{layer}</layer></staff></measure>"#);
    let note = r#"<note pname="c" oct="4" dur="4"/>"#;
    for (notes, slashes) in [(1_000, 1_000), (2_000, 2_000), (10_000, 5_000)] {
        let body = format!(
            "{}{}",
            measure(&note.repeat(100)).repeat(notes / 100),
            measure(&"<beatRpt/>".repeat(100)).repeat(slashes / 100)
        );
        let score = format!(
            r#"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>Dance</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score><scoreDef meter.count="4" meter.unit="4"><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2"/></staffGrp></scoreDef><section>{body}</section></score></mdiv></body></music></mei>"#
        );
        let name = format!("{notes} notes and {slashes} slashes");
        let mut toolkit = toolkit(&name, "mei");
        let started = Instant::now();
        assert!(ffi::load_data(toolkit.pin_mut(), &score).unwrap());
        let read = started.elapsed();
        ffi::render_to_timemap(toolkit.pin_mut(), "{}").unwrap();
        let started = Instant::now();
        ffi::render_to_midi(toolkit.pin_mut()).unwrap();
        println!("FIGURE {name}: read in {read:?}, MIDI in {:?}", started.elapsed());
    }
}
