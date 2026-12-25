//! For a comparison between two builds: writes what each published piece comes to below the folder
//! `GAMME_PIECES`, a folder for each kind of thing, a file for each piece. Verovio's ids are fixed, so that
//! two runs of one build write the same.

use std::collections::BTreeMap;

use super::*;
use crate::timeline::Timeline;

#[test]
fn what_the_published_pieces_come_to() {
    let folder = PathBuf::from(std::env::var_os("GAMME_PIECES").expect("GAMME_PIECES"));
    let write = move || {
        let cache = tempfile::tempdir().unwrap();
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let (mut pieces, mut notes, mut lit) = (0, 0, 0);
        for piece in std::fs::read_dir(scores).unwrap() {
            let piece = piece.unwrap().path();
            let name = piece.file_name().unwrap().to_str().unwrap();
            let bytes = std::fs::read(&piece).unwrap();
            let (_, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
            let score = String::from_utf8(score).unwrap();
            let mut toolkit = Toolkit::new(Some(cache.path())).unwrap();
            assert!(ffi::set_options(toolkit.0.pin_mut(), r#"{"xmlIdSeed": 1}"#));
            let engraved = toolkit.engrave(Kind::MusicXml, &score).unwrap();
            let timeline =
                Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
                    .unwrap()
                    .with_fingers(&engraved.fingers);
            pieces += 1;
            notes += timeline.notes().len();
            let known = timeline.notes().iter();
            lit += known.filter(|note| note.element.is_some()).count();

            let written = BTreeMap::from_iter(&engraved.written);
            let fingers = BTreeMap::from_iter(&engraved.fingers);
            let marks = (
                BTreeMap::from_iter(&engraved.numbers),
                BTreeMap::from_iter(&engraved.spelled),
                &engraved.slurs,
            );
            // The timeline whole: its notes, with their times, hand, staff, measure and engraved note, its
            // measures, its staves and its fingers.
            for (kind, what) in [
                ("pages", engraved.pages.join("\n").into_bytes()),
                ("events", format!("{:#?}", engraved.events).into_bytes()),
                ("midi", engraved.midi.clone()),
                ("staves", format!("{written:#?}").into_bytes()),
                ("fingers", format!("{fingers:#?}").into_bytes()),
                ("marks", format!("{marks:#?}").into_bytes()),
                ("notes", format!("{timeline:#?}").into_bytes()),
            ] {
                let folder = folder.join(kind);
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join(name), what).unwrap();
            }
        }
        println!("{pieces} pieces, {notes} notes, {lit} with their engraved note");
        assert_eq!(pieces, 63);
        assert!(lit > 0);
    };
    // As much as the process of a score has.
    let thread = std::thread::Builder::new().stack_size(32 * 1024 * 1024);
    thread.spawn(write).unwrap().join().unwrap();
}
