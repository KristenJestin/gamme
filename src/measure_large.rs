//! Temporary: what large scores ask of the limits.
use std::time::{Duration, Instant};

use crate::piece_file::Kind;
use crate::score_process::{Left, Limits, again, engrave};

fn part(id: usize, staves: usize, measures: usize, notes: usize) -> String {
    let mut part = format!("<part id=\"P{id}\">");
    for n in 1..=measures {
        part += &format!("<measure number=\"{n}\">");
        if n == 1 {
            part += &format!(
                "<attributes><divisions>{notes}</divisions><time><beats>4</beats><beat-type>4</beat-type></time><staves>{staves}</staves></attributes>"
            );
        }
        for staff in 1..=staves {
            if staff > 1 {
                part += &format!("<backup><duration>{}</duration></backup>", 4 * notes);
            }
            for note in 0..notes {
                let step = ["C", "D", "E", "F", "G", "A", "B"][(note * 3 + n) % 7];
                let kind = match notes {
                    1 => "whole",
                    4 => "quarter",
                    8 => "eighth",
                    _ => "16th",
                };
                part += &format!(
                    "<note><pitch><step>{step}</step><octave>{}</octave></pitch><duration>4</duration><voice>{staff}</voice><type>{kind}</type><staff>{staff}</staff></note>",
                    5 - staff % 3
                );
            }
        }
        part += "</measure>";
    }
    part + "</part>"
}

fn score(parts: usize, staves: usize, measures: usize, notes: usize) -> String {
    let list: String = (1..=parts)
        .map(|id| format!("<score-part id=\"P{id}\"><part-name>P</part-name></score-part>"))
        .collect();
    let all: String = (1..=parts)
        .map(|id| part(id, staves, measures, notes))
        .collect();
    format!("<score-partwise version=\"4.0\"><part-list>{list}</part-list>{all}</score-partwise>")
}

fn say(name: &str, kind: Kind, text: &str) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.musicxml");
    std::fs::write(&file, text).unwrap();
    let before = match crate::library::open_score(&file) {
        Ok(_) => "taken".to_owned(),
        Err(why) => format!("refused before: {why}"),
    };
    println!("\nMEASURE {name}, {} bytes, {before}", text.len());
    for memory in [256_u64, 512, 1024, 2048, 4096] {
        let limits = Limits {
            memory: memory << 20,
            time: Duration::from_secs(240),
            answer: 2 << 30,
        };
        let since = Instant::now();
        let cache = folder.path().join("cache");
        let drawn = engrave(
            again(),
            limits,
            Some(&cache),
            (kind, text),
            &Left::default(),
        );
        let took = since.elapsed().as_secs_f64();
        match drawn {
            Ok(Ok(engraved)) => {
                let answer = serde_json::to_vec(&engraved).unwrap().len();
                let size = |page: &str, name: &str| -> f64 {
                    let after = page.split_once(&format!(" {name}=\"")).unwrap().1;
                    after.split_once("px").unwrap().0.parse().unwrap()
                };
                let tall = engraved
                    .pages
                    .iter()
                    .map(|page| size(page, "height") / size(page, "width"))
                    .fold(0., f64::max);
                println!(
                    "MEASURE   {memory} MiB: drawn in {took:.1} s, {} pages, the tallest {tall:.1} times its width, answer {:.1} MB",
                    engraved.pages.len(),
                    answer as f64 / 1e6
                );
                return;
            }
            Ok(Err(why)) => println!("MEASURE   {memory} MiB: refused in {took:.1} s: {why}"),
            Err(fault) => println!("MEASURE   {memory} MiB: {fault:?} in {took:.1} s"),
        }
    }
}

#[test]
fn measure_large() {
    let Some(pieces) = std::env::var_os("MEASURE_PIECES") else {
        return;
    };
    let mut largest = (0, None);
    for entry in std::fs::read_dir(pieces).unwrap() {
        let file = entry.unwrap().path();
        let (kind, score) = crate::library::open_score(&file).unwrap();
        if score.len() > largest.0 {
            largest = (score.len(), Some((kind, String::from_utf8(score).unwrap())));
        }
    }
    let (kind, text) = largest.1.unwrap();
    say("the largest published piece", kind, &text);
    for (name, parts, staves, measures, notes) in [
        ("a piano piece of 500 measures, 16000 notes", 1, 2, 500, 16),
        (
            "a piano piece of 1000 measures, 32000 notes",
            1,
            2,
            1_000,
            16,
        ),
        (
            "a piano piece of 2000 measures, 64000 notes",
            1,
            2,
            2_000,
            16,
        ),
        (
            "a piano piece of 6000 measures, 192000 notes",
            1,
            2,
            6_000,
            16,
        ),
        (
            "an orchestra of 30 parts, 300 measures, 72000 notes",
            30,
            1,
            300,
            8,
        ),
        ("128 parts of 8 staves, 20 measures", 128, 8, 20, 1),
        ("19000 measures of a whole note", 1, 1, 19_000, 1),
    ] {
        say(name, Kind::MusicXml, &score(parts, staves, measures, notes));
    }
}
