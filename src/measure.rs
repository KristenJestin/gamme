//! Temporary: what the published pieces give and how long they take to open, before and after.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::engraver::Engraver;
use crate::score::Score;
use crate::timeline::Timeline;

fn open(engraver: &Engraver, piece: &Path) -> Result<(Timeline, Score), String> {
    let (kind, score) = crate::library::open_score(piece).map_err(|why| why.to_string())?;
    let engraved = engraver.engrave_score(kind, String::from_utf8(score).unwrap())?;
    let timeline = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?
        .with_fingers(&engraved.fingers);
    Ok((timeline, Score::place(engraved)?))
}

#[test]
fn measure_published() {
    let Some(out) = std::env::var_os("MEASURE_OUT").map(PathBuf::from) else {
        return;
    };
    let pieces = PathBuf::from(std::env::var_os("MEASURE_PIECES").unwrap());
    let cache = tempfile::tempdir().unwrap();
    let engraver = Engraver::start(Some(cache.path().join("gamme")));
    let mut files: Vec<_> = std::fs::read_dir(&pieces)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    let mut said = String::new();
    let mut refused = 0;
    for piece in &files {
        let name = piece.file_name().unwrap().to_str().unwrap();
        match open(&engraver, piece) {
            Err(why) => {
                refused += 1;
                writeln!(said, "{name} REFUSED {why}").unwrap();
            }
            Ok((timeline, score)) => {
                writeln!(
                    said,
                    "{name} pages {} measures {} ends {}",
                    score.pages().len(),
                    score.measures().len(),
                    score.duration().to_bits()
                )
                .unwrap();
                for note in timeline.notes() {
                    writeln!(
                        said,
                        "{} {} {} {} {:?} {} {} {:?} {:?}",
                        note.on_ms.to_bits(),
                        note.off_ms.to_bits(),
                        note.key,
                        note.velocity,
                        note.hand,
                        note.part,
                        note.measure,
                        note.element,
                        timeline.finger(note)
                    )
                    .unwrap();
                }
            }
        }
    }
    println!(
        "\nMEASURE pieces {} refused {refused} lines {}",
        files.len(),
        said.lines().count()
    );
    std::fs::write(out, said).unwrap();
    let mut sizes: Vec<_> = files
        .iter()
        .map(|file| (crate::library::open_score(file).unwrap().1.len(), file))
        .collect();
    sizes.sort();
    let short = sizes.iter().find(|(size, _)| *size > 100_000).unwrap();
    for (size, file) in [&sizes[0], short, sizes.last().unwrap()] {
        let mut times: Vec<f64> = (0..15)
            .map(|_| {
                let since = Instant::now();
                open(&engraver, file).unwrap();
                since.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        let mut first: Vec<f64> = (0..5)
            .map(|_| {
                let engraver = Engraver::start(Some(cache.path().join("gamme")));
                let since = Instant::now();
                open(&engraver, file).unwrap();
                since.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        first.sort_by(f64::total_cmp);
        println!(
            "MEASURE {} ({size} bytes): first {:.0} ms, after {:.0} ms (from {:.0} to {:.0})",
            file.file_name().unwrap().to_str().unwrap(),
            first[2],
            times[7],
            times[0],
            times[14]
        );
    }
}
