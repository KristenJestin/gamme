//! Compiles Verovio (`verovio/`, a git submodule) as its own `cmake/CMakeLists.txt` does, then the
//! bridge to it.
//!
//! `VEROVIO_LIBS`: a folder the compiled Verovio is kept in, and taken from when it is there. CI
//! keeps it from one run to the next: whoever sets it answers for its being of these sources.

use std::path::{Path, PathBuf};

/// The archives Verovio is compiled into.
const LIBS: [&str; 4] = [
    "verovio",
    "verovio_harfbuzz",
    "verovio_woff2",
    "verovio_brotli",
];

/// Where Verovio's headers are, below its sources.
const INCLUDES: [&str; 14] = [
    "include",
    "include/vrv",
    "libmei/dist",
    "libmei/addons",
    "external/crc",
    "external/json",
    "external/midifile/include",
    "external/miniz-cpp",
    "external/pugixml/src",
    "external/tuning-library/include",
    "external/harfbuzz/src",
    "external/woff2/include",
    "external/woff2/src",
    "external/brotli/c/include",
];

/// Where its sources are, but for the libraries it compiles apart, and `src/hum`, which only its
/// reader of Humdrum needs ([`set_up`]).
const SOURCES: [&str; 6] = [
    "src",
    "libmei/dist",
    "libmei/addons",
    "external/crc",
    "external/midifile/src",
    "external/pugixml/src",
];

/// The one source compiled otherwise than Verovio wrote it: [`corrected`].
const CORRECTED: &str = "src/iomusxmlinput.cpp";

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let verovio = here.join("verovio");
    assert!(
        verovio.join("include/vrv/toolkit.h").is_file(),
        "Verovio's sources are not in {}: run `git submodule update --init --depth 1`",
        verovio.display()
    );
    // Verovio adds this to its version, which it says "[undefined]" without.
    std::fs::write(out.join("git_commit.h"), "#define GIT_COMMIT \"\"\n").unwrap();

    println!("cargo:rerun-if-env-changed=VEROVIO_LIBS");
    let kept = std::env::var_os("VEROVIO_LIBS").map(PathBuf::from);
    let all_in = |folder: &Path| LIBS.iter().all(|lib| folder.join(archive(lib)).is_file());
    let libs = match kept {
        Some(kept) if all_in(&kept) => kept,
        kept => {
            compile(&verovio, &out);
            if let Some(kept) = kept {
                std::fs::create_dir_all(&kept).unwrap();
                for lib in LIBS {
                    std::fs::copy(out.join(archive(lib)), kept.join(archive(lib))).unwrap();
                }
            }
            out.clone()
        }
    };

    // Before Verovio, which it calls. It links the C++ library too.
    let mut bridge = cxx_build::bridge("src/lib.rs");
    bridge
        .file("src/vrv_bridge.cpp")
        .include(here.join("include"));
    set_up(&mut bridge, &verovio, &out);
    bridge.compile("verovio_bridge");
    println!("cargo:rustc-link-search=native={}", libs.display());
    for lib in LIBS {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    println!("cargo:rustc-link-lib=dylib=stdc++");

    for path in ["build.rs", "src", "include", "verovio"] {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn archive(lib: &str) -> String {
    format!("lib{lib}.a")
}

/// What Verovio's headers need, whoever reads them: the same for Verovio and the bridge, or their
/// classes would not have the same members.
fn set_up(build: &mut cc::Build, verovio: &Path, out: &Path) {
    build
        .std("c++20")
        .warnings(false)
        .include(out)
        .includes(INCLUDES.map(|folder| verovio.join(folder)))
        // As Verovio is released: a check of its own that fails does not end Gamme.
        .define("NDEBUG", None)
        .define("NO_DARMS_SUPPORT", None)
        // Its reader runs the tools a score names, some of which open files; Gamme reads no
        // Humdrum.
        .define("NO_HUMDRUM_SUPPORT", None)
        .define("NO_RUNTIME", None)
        .define("BROTLI_STATIC", None)
        // Numbers are read alike in every locale.
        .define("PUGIXML_CHARCONV_FLOAT", None);
}

fn compile(verovio: &Path, out: &Path) {
    let build = || {
        let mut build = cc::Build::new();
        // The archives are linked by `main`. No debug information: it is Verovio's, and large.
        build.cpp(true).cargo_metadata(false).debug(false);
        set_up(&mut build, verovio, out);
        build
            .flag("-fvisibility=hidden")
            .flag("-fvisibility-inlines-hidden")
            .flag("-ffunction-sections")
            .flag("-fdata-sections");
        build
    };

    let mut main = build();
    for folder in SOURCES {
        let mut files: Vec<PathBuf> = std::fs::read_dir(verovio.join(folder))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|kind| kind == "cpp"))
            .filter(|path| *path != verovio.join(CORRECTED))
            .collect();
        files.sort();
        main.files(files);
    }
    main.file(corrected(verovio, out)).compile("verovio");

    // The three libraries it reads its fonts with, each one file, small rather than fast.
    build()
        .file(verovio.join("external/harfbuzz/src/verovio-harfbuzz.cc"))
        .define("HB_LEAN", None)
        .define("HB_MINI", None)
        .define("HB_OPTIMIZE_SIZE_MORE", None)
        .define("HB_CONFIG_OVERRIDE_H", "\"verovio-hb-config.h\"")
        .opt_level_str("s")
        .compile("verovio_harfbuzz");
    build()
        .file(verovio.join("external/woff2/src/verovio-woff2.cc"))
        .opt_level_str("s")
        .compile("verovio_woff2");
    cc::Build::new()
        .file(verovio.join("external/brotli/c/verovio-brotli.c"))
        .include(verovio.join("external/brotli/c/include"))
        .define("BROTLI_STATIC", None)
        .warnings(false)
        .cargo_metadata(false)
        .debug(false)
        .opt_level_str("s")
        .compile("verovio_brotli");
}

/// Gamme's corrections to Verovio 6.5.0, made on a copy: each what it wrote, once, and what is
/// compiled in its place.
const CORRECTIONS: [(&str, &str); 8] = [
    HIDDEN_REST,
    OWN_BARLINES,
    NO_EXIT,
    GROUP_END,
    CLEF_OF_NO_STAFF,
    NO_METER,
    VOICE_END,
    NO_DIVISIONS,
];

/// Verovio reads a hidden rest without a written value (`<type>`), as a silent voice is often
/// written, as an `mSpace`, whatever its duration, and gives that no length. What follows one in its
/// measure, the next measure's clef, was then drawn at the measure's start, before notes written in
/// the clef before it (#122). It is read here as the `<forward>` it amounts to: time that passes.
/// One with notations (a fermata) is left as it was, not to lose them.
const HIDDEN_REST: (&str, &str) = (
    r#"else if (IsElement(child, "forward")) {"#,
    r#"else if (IsElement(child, "forward")
            || (IsElement(child, "note") && HasAttributeWithValue(child, "print-object", "no") && child.child("rest")
                && !child.child("type") && !child.child("notations"))) {"#,
);

/// Verovio gives up on a score with a measure whose barline is its part's own (`non-controlling`):
/// it puts the parts together measure by measure, and would draw them apart from each other. A part
/// alone has no other to be apart from: it is drawn.
const OWN_BARLINES: (&str, &str) = (
    r#""/score-partwise/part/measure[@non-controlling='yes']""#,
    r#""/score-partwise[part[2]]/part/measure[@non-controlling='yes']""#,
);

/// It gave up by ending the process, Gamme with it (#144): the score is refused, as any other it
/// cannot read.
const NO_EXIT: (&str, &str) = ("        exit(1);", "        return false;");

/// The end of a group of parts that never started took away the group of all the parts, which the
/// next part was then added to: a crash (#144). There is nothing to end.
const GROUP_END: (&str, &str) = (
    "                m_staffGrpStack.pop_back();",
    "                if (m_staffGrpStack.size() > 1) m_staffGrpStack.pop_back();",
);

/// A clef for a staff its part does not have ended the process: it is left out (#144, as the next
/// three).
const CLEF_OF_NO_STAFF: (&str, &str) = (
    "        Clef *meiClef = ConvertClef(clef);",
    "        if (!staff) continue;\n        Clef *meiClef = ConvertClef(clef);",
);

/// A part that ends without a meter (`senza-misura`) leaves a beat of 0, divided by where a clef
/// changes with a measure. What it computes there only has to be past the end of the measure.
const NO_METER: (&str, &str) = (
    "4 * m_ppq * steps / m_meterUnit;",
    "4 * m_ppq * steps / std::max(m_meterUnit, 1);",
);

/// The end of a principal voice that never started was put on the first of none. There is nothing to
/// end.
const VOICE_END: (&str, &str) = (
    r#"        if (HasAttributeWithValue(lead, "type", "stop")) {"#,
    r#"        if (HasAttributeWithValue(lead, "type", "stop") && m_bracketStack.empty()) {
        }
        else if (HasAttributeWithValue(lead, "type", "stop")) {"#,
);

/// Time that passes was never filled in a score that does not say how it counts it.
const NO_DIVISIONS: (&str, &str) = ("    while (dur > 0) {", "    while (dur > 0 && m_ppq > 0) {");

/// [`CORRECTED`] with its [`CORRECTIONS`], in `out`.
fn corrected(verovio: &Path, out: &Path) -> PathBuf {
    let mut source = std::fs::read_to_string(verovio.join(CORRECTED)).unwrap();
    for (wrote, compiled) in CORRECTIONS {
        assert_eq!(
            source.matches(wrote).count(),
            1,
            "{CORRECTED} is no longer the one corrected here: see whether it still needs to be ({wrote})"
        );
        source = source.replace(wrote, compiled);
    }
    let copy = out.join("iomusxmlinput.cpp");
    std::fs::write(&copy, source).unwrap();
    copy
}
