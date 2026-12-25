
/// What a score weighs once it is placed, and what its pages cost to draw: appended to `score.rs`,
/// as it is and as it was, in a release build.
#[cfg(test)]
mod measured {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::io::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    use std::time::Instant;

    use super::Score;
    use crate::engraver::{Engraved, Engraver};
    use crate::hand_view::Plan;
    use crate::piece_file::Kind;
    use crate::raster;
    use crate::score_fingers::Numbers;
    use crate::timeline::Timeline;

    struct Counted;

    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static PEAK: AtomicUsize = AtomicUsize::new(0);

    unsafe impl GlobalAlloc for Counted {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let live = LIVE.fetch_add(layout.size(), Relaxed) + layout.size();
            PEAK.fetch_max(live, Relaxed);
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
            LIVE.fetch_sub(layout.size(), Relaxed);
            unsafe { System.dealloc(at, layout) }
        }
    }

    #[global_allocator]
    static COUNTED: Counted = Counted;

    fn mib(bytes: usize) -> f64 {
        bytes as f64 / f64::from(1 << 20)
    }

    /// What the process holds, as the system counts it.
    fn resident() -> f64 {
        unsafe { libc::malloc_trim(0) };
        let said = std::fs::read_to_string("/proc/self/statm").unwrap();
        let pages: usize = said.split_whitespace().nth(1).unwrap().parse().unwrap();
        mib(pages * 4096)
    }

    fn middle(mut all: Vec<f64>) -> f64 {
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(f64::NAN)
    }

    fn deflated(engraved: &Engraved) -> usize {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (at, page) in engraved.pages.iter().enumerate() {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(at.to_string(), options).unwrap();
            zip.write_all(page.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner().len()
    }

    fn measure(name: &str, engraver: &Engraver, song: String) {
        let (base, held) = (LIVE.load(Relaxed), resident());
        let engraved = match engraver.engrave_score(Kind::MusicXml, song) {
            Ok(engraved) => engraved,
            Err(why) => return println!("MEASURE {name}: not engraved: {why}"),
        };
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let pages = engraved.pages.len();
        let text: usize = engraved.pages.iter().map(String::len).sum();
        let small = deflated(&engraved);
        let apart = LIVE.load(Relaxed) - base;
        PEAK.store(LIVE.load(Relaxed), Relaxed);
        let started = Instant::now();
        let score = Score::place(engraved).unwrap();
        let placed = started.elapsed().as_secs_f64() * 1e3;
        println!(
            "MEASURE {name}: {pages} pages, text {:.1} MiB, deflated {:.1} MiB",
            mib(text),
            mib(small)
        );
        println!(
            "MEASURE {name}: before it is placed {:.1} MiB, once placed {:.1} MiB, at most {:.1} MiB, resident {:.1} MiB more, in {placed:.0} ms",
            mib(apart),
            mib(LIVE.load(Relaxed) - base),
            mib(PEAK.load(Relaxed) - base),
            resident() - held,
        );
        let ink = gpui_kit::Rgba {
            a: 1.,
            ..gpui_kit::Rgba::default()
        };
        let draw = |page: usize| {
            let started = Instant::now();
            drop(raster::pages(&score, &[page], 1_600, ink, &[], None));
            started.elapsed().as_secs_f64() * 1e3
        };
        let first: Vec<f64> = (0..pages.min(8)).map(draw).collect();
        let others: Vec<f64> = (8..pages).map(draw).collect();
        println!(
            "MEASURE {name}: a page drawn 1,600 px wide in {:.1} ms (the first 8), {:.1} ms (the others)",
            middle(first),
            middle(others)
        );
        println!(
            "MEASURE {name}: all drawn once, {:.1} MiB, resident {:.1} MiB more",
            mib(LIVE.load(Relaxed) - base),
            resident() - held
        );
        let plan = Plan::of(&timeline);
        let started = Instant::now();
        let numbers = Numbers::of(&score, &timeline, plan.fingering());
        println!(
            "MEASURE {name}: {} fingers placed in {:.0} ms",
            numbers.count(),
            started.elapsed().as_secs_f64() * 1e3
        );
    }

    #[test]
    fn measured() {
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        let exercise = include_str!("../tests/fixtures/exercise-in-c.musicxml");
        let exercise = exercise
            .replace("<repeat direction=\"forward\"/>", "")
            .replace("<repeat direction=\"backward\"/>", "");
        let bars = |song: &str, times: usize| {
            let start = song.find("<measure").unwrap();
            let end = song.rfind("</measure>").unwrap() + "</measure>".len();
            let again = song[start..end].repeat(times);
            format!("{}{again}{}", &song[..start], &song[end..])
        };
        // The fonts and all that is read once.
        measure("warm", &engraver, exercise.clone());
        measure("short", &engraver, exercise.clone());
        measure("exercise x32", &engraver, bars(&exercise, 32));
        let song = include_str!("../tests/fixtures/little-song.musicxml");
        measure("song x1000", &engraver, bars(song, 1_000));
    }
}
