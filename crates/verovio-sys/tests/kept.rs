//! What `build.rs` takes from the folder of an already compiled Verovio.

#[path = "../kept.rs"]
mod kept;

use std::path::{Path, PathBuf};

/// An empty folder of the tests' own.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn an_archive_of_other_sources_is_not_taken() {
    let code = folder("kept-code");
    std::fs::create_dir(code.join("src")).unwrap();
    let file = code.join("src/a.cpp");
    std::fs::write(&file, "int a = 1;").unwrap();
    let sources = |with: &str| kept::sources(&[&code], with).unwrap();
    let first = sources("-O0");

    let libs = folder("kept-libs");
    let archives = ["liba.a".to_owned(), "libb.a".to_owned()];
    assert!(!kept::is_of(&libs, &archives, &first), "nothing is kept");
    for archive in &archives {
        std::fs::write(libs.join(archive), "compiled").unwrap();
    }
    assert!(
        !kept::is_of(&libs, &archives, &first),
        "nothing says of what"
    );
    kept::seal(&libs, &archives, &first).unwrap();
    assert!(kept::is_of(&libs, &archives, &first));
    assert!(kept::is_of(&libs, &archives, &sources("-O0")));

    assert!(
        !kept::is_of(&libs, &archives, &sources("-O3")),
        "compiled otherwise"
    );
    std::fs::write(&file, "int a = 2;").unwrap();
    assert!(
        !kept::is_of(&libs, &archives, &sources("-O0")),
        "a source changed"
    );
    std::fs::rename(&file, code.join("src/b.cpp")).unwrap();
    std::fs::write(code.join("src/b.cpp"), "int a = 1;").unwrap();
    assert!(
        !kept::is_of(&libs, &archives, &sources("-O0")),
        "a source moved"
    );

    std::fs::write(libs.join("libb.a"), "of another").unwrap();
    assert!(!kept::is_of(&libs, &archives, &first), "an archive changed");
}
