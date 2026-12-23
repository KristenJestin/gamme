//! The game is drawn in the regular style, as the rest of the app: nothing in its sources uses the
//! grid or the typeface of the pixel art it had, and neither is shipped.

use std::fs;
use std::path::{Path, PathBuf};

/// What drew the pixel art, by the names it had.
const GONE: [&str; 6] = [
    "pixel::",
    "mod pixel",
    "CELL: f32 = 4.",
    "\"Jersey",
    "Jersey10",
    "TextRenderingMode",
];

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap();
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

#[test]
fn nothing_uses_the_pixel_grid_nor_the_pixel_typeface() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources = files(&root.join("src"));
    assert!(sources.len() > 50, "the sources are read");
    let mut found = Vec::new();
    for file in sources.into_iter().chain([root.join("tools/package.sh")]) {
        let text = fs::read_to_string(&file).unwrap();
        for (number, line) in text.lines().enumerate() {
            if GONE.iter().any(|gone| line.contains(gone)) {
                let name = file.file_name().unwrap().display();
                found.push(format!("{name}:{}: {}", number + 1, line.trim()));
            }
        }
    }
    let typefaces = files(&root.join("assets/fonts"));
    found.extend(
        typefaces
            .iter()
            .map(|file| file.file_name().unwrap().display().to_string())
            .filter(|name| name.starts_with("Jersey")),
    );
    assert!(
        found.is_empty(),
        "the pixel art is still used:\n{}",
        found.join("\n")
    );
}
