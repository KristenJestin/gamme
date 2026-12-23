//! For a while (#183): how long scores of many measures and parts take to read.

use std::fmt::Write as _;
use std::time::Instant;

use verovio_sys::ffi;

/// Each part plays a whole note and a dynamic in every measure.
fn score(parts: usize, measures: usize) -> String {
    let mut score = String::from("<score-partwise version=\"4.0\"><part-list>");
    for part in 0..parts {
        write!(score, "<score-part id=\"P{part}\"><part-name>P</part-name></score-part>").unwrap();
    }
    score += "</part-list>";
    for part in 0..parts {
        write!(score, "<part id=\"P{part}\">").unwrap();
        for measure in 1..=measures {
            write!(score, "<measure number=\"{measure}\">").unwrap();
            if measure == 1 {
                score += "<attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>";
            }
            score += "<direction><direction-type><dynamics><p/></dynamics></direction-type></direction><note><pitch><step>C</step><octave>5</octave></pitch><duration>4</duration><type>whole</type></note></measure>";
        }
        score += "</part>";
    }
    score + "</score-partwise>"
}

#[test]
#[ignore = "for a while"]
fn how_long_many_measures_take() {
    let resources = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("for-a-while");
    let _ = std::fs::remove_dir_all(&resources);
    std::fs::create_dir_all(&resources).unwrap();
    verovio_sys::DATA.extract(&resources).unwrap();
    for (parts, measures) in [
        (2, 200),
        (2, 1_000),
        (20, 200),
        (20, 1_000),
        (20, 3_000),
        (10, 10_000),
    ] {
        let score = score(parts, measures);
        let mut toolkit = ffi::new_toolkit(false);
        let mut toolkit = toolkit.pin_mut();
        assert!(ffi::set_resource_path(toolkit.as_mut(), resources.to_str().unwrap()));
        assert!(ffi::set_input_from(toolkit.as_mut(), "musicxml"));
        let started = Instant::now();
        assert!(ffi::load_data(toolkit.as_mut(), &score).unwrap());
        let read = started.elapsed();
        let mut drawn = String::new();
        if parts * measures <= 20_000 {
            for page in 1..=ffi::page_count(toolkit.as_mut()).unwrap() {
                ffi::render_to_svg(toolkit.as_mut(), page, false).unwrap();
            }
            drawn = format!(", {:.2} s once drawn", started.elapsed().as_secs_f64());
        }
        println!("TIME {parts} parts of {measures} measures: read in {:.2} s{drawn}", read.as_secs_f64());
    }
}
