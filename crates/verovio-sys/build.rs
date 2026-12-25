//! Compiles Verovio (`verovio/`, a git submodule) as its own `cmake/CMakeLists.txt` does, then the
//! bridge to it.
//!
//! `VEROVIO_LIBS`: a folder the compiled Verovio is kept in, and taken from when it is there and of
//! these very sources, by this very compiler (`kept.rs`); it is compiled again, and kept in its place,
//! when it is not. CI keeps it from one run to the next.

mod kept;

use std::path::{Path, PathBuf};

/// The archives Verovio is compiled into.
const LIBS: [&str; 4] = [
    "verovio",
    "verovio_harfbuzz",
    "verovio_woff2",
    "verovio_brotli",
];

/// What the tests count, by its name in the archives: two notes compared, a MIDI event copied, over
/// another or as a new one, and one added to its track from the bytes of another.
const COUNTED: [&str; 4] = [
    "_ZNK3vrv4Note16IsEnharmonicWithEPKS0_",
    "_ZN3smf9MidiEventaSERKS0_",
    "_ZN3smf9MidiEventC1ERKS0_",
    "_ZN3smf8MidiFile8addEventEiiRSt6vectorIhSaIhEE",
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

/// The sources compiled otherwise than Verovio wrote them, each with its corrections:
/// [`corrected`].
const CORRECTED: [(&str, &[(&str, &str)]); 21] = [
    ("src/iomusxmlinput.cpp", &CORRECTIONS),
    (
        "src/iomei.cpp",
        &[FINGERS_READ_IN_LINES, DURATION_LEFT_EMPTY],
    ),
    ("src/midifunctor.cpp", &TIMING_CORRECTIONS),
    ("src/keysig.cpp", &[KEY_OF_NO_STEP]),
    ("src/tuning.cpp", &[STRING_OF_NONE]),
    ("src/fraction.cpp", &FRACTIONS),
    ("src/horizontalaligner.cpp", &[PLACE_FAR_AWAY]),
    (
        "src/expansionmap.cpp",
        &[COPIES_FROM_NONE, COPIES_COUNTED, COPIES_OF_THEMSELVES],
    ),
    (
        "src/midibuilder.cpp",
        &[
            BEATS_FROM_NONE,
            BEAT_ENDS,
            BEAT_LOOKED_AT,
            BEAT_KEPT,
            NOTE_KEPT,
            VOICE_FROM,
        ],
    ),
    ("src/setscoredeffunctor.cpp", &[STAFF_OF_NO_DEFINITION]),
    (
        "src/alignfunctor.cpp",
        &[ARTIC_OF_NO_NOTE, VERSE_OF_NO_NOTE, GROUP_TIMED, PLACE_TIMED],
    ),
    ("src/calcstemfunctor.cpp", &[STEM_OF_NO_NOTE, BEAM_OF_NOTHING]),
    (
        "src/preparedatafunctor.cpp",
        &[
            SIGN_OF_NO_GROUP,
            SAME_KIND,
            NEXT_OF_NO_PLACE,
            NAMED_BY_TEMPO,
            PLACES_FROM_NONE,
        ],
    ),
    (
        "src/timeinterface.cpp",
        &[START_OF_NAMED, START_OF_GROUP, END_OF_GROUP],
    ),
    ("src/drawinginterface.cpp", &[BEAM_OF_NO_DURATION]),
    ("src/view_page.cpp", &[MARK_OF_NO_START, SIGN_OF_A_GROUP]),
    ("src/view_element.cpp", &[COUNT_OF_NO_UNIT]),
    (
        "src/view_control.cpp",
        &[
            DRAWN_WITH,
            HAIRPIN_OPENED,
            HAIRPIN_CLOSED,
            SLIDE_TO_A_SIGN,
            SLIDE_PAST_A_SIGN,
        ],
    ),
    ("src/metersiggrp.cpp", &METERS_OF_A_GROUP),
    (
        "src/doc.cpp",
        &[LINK_TO_THE_END, LINKS_FOLLOWED, FIRST_TEMPO_SAID],
    ),
    ("src/layerelement.cpp", &[LENGTH_OF_ALL]),
];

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
    let libs = match std::env::var_os("VEROVIO_LIBS").map(PathBuf::from) {
        None => {
            compile(&verovio, &out);
            out.clone()
        }
        Some(kept) => {
            let archives = LIBS.map(archive);
            let sources = sources(&here, &verovio);
            if !kept::is_of(&kept, &archives, &sources) {
                compile(&verovio, &out);
                std::fs::create_dir_all(&kept).unwrap();
                for archive in &archives {
                    std::fs::copy(out.join(archive), kept.join(archive)).unwrap();
                }
                kept::seal(&kept, &archives, &sources).unwrap();
            }
            kept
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
    // `tests/numbers.rs` counts the calls of these, and passes them on. The tests' programs only: neither
    // the library nor what is linked with it sees any of it.
    for counted in COUNTED {
        println!("cargo:rustc-link-arg-tests=-Wl,--wrap={counted}");
    }

    for path in ["build.rs", "kept.rs", "src", "include", "verovio"] {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn archive(lib: &str) -> String {
    format!("lib{lib}.a")
}

/// What the compiled Verovio is made of: its sources, this file with its corrections, the target, how
/// much is optimized, and the compilers of C++ and of C with the flags the environment gives them.
fn sources(here: &Path, verovio: &Path) -> String {
    let build = here.join("build.rs");
    let code = ["include", "src", "libmei", "external"].map(|folder| verovio.join(folder));
    let mut files: Vec<&Path> = code.iter().map(PathBuf::as_path).collect();
    files.push(&build);
    let mut with = ["TARGET", "OPT_LEVEL"]
        .map(|name| std::env::var(name).unwrap())
        .to_vec();
    for cpp in [true, false] {
        let compiler = cc::Build::new().cpp(cpp).debug(false).get_compiler();
        with.push(kept::compiler(compiler.path(), compiler.args()).unwrap());
    }
    kept::sources(&files, &with.join(" ")).unwrap()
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
            .filter(|path| {
                CORRECTED
                    .iter()
                    .all(|(file, _)| *path != verovio.join(file))
            })
            .collect();
        files.sort();
        main.files(files);
    }
    main.files(corrected(verovio, out)).compile("verovio");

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

/// Gamme's corrections to Verovio 6.5.0's reader of MusicXML, made on a copy: each what it wrote,
/// once, and what is compiled in its place.
const CORRECTIONS: [(&str, &str); 58] = [
    HIDDEN_REST,
    OWN_BARLINES,
    NO_EXIT,
    GROUP_END,
    CLEF_OF_NO_STAFF,
    NO_METER,
    VOICE_END,
    NO_DIVISIONS,
    KEPT_ASIDE,
    SCORE_START,
    MEASURE_START,
    CLEF_READ,
    ELEMENT_READ,
    CLEF_VOICE,
    CLEF_BEFORE_GRACE,
    SPACE_FROM,
    SPACE_CLEFS,
    SPACE_PARTS,
    OCTAVE_STOP,
    OCTAVE_START,
    NOTE_READ,
    NOTE_OCTAVE,
    NOTE_DROPPED,
    MEASURE_READ,
    GRACE_TIE,
    STAVES_READ,
    STAVES_LATE,
    STAVES_GATHERED,
    STARTED_LATE,
    OCTAVE_OF_NO_STAFF,
    BACK_TO_START,
    FRET_TOO_LOW,
    CHORD_OF_NO_NOTE,
    NO_TUNING,
    SPACE_COUNTED,
    SLASH_COUNTED,
    PLAYED_COUNTED,
    REST_OF_NO_MEASURE,
    MEASURE_NEXT,
    MEASURE_BY_PLACE,
    MEASURE_PLACED,
    PARTS_PLACED,
    SILENCE_READ,
    SILENCE_OF_ANOTHER,
    SILENCE_KNOWN,
    SILENCE_ENDED,
    DIVISIONS_OF_NONE,
    CLEF_COUNTED,
    PASSED_COUNTED,
    ENDING_QUOTED,
    TIES_OPEN,
    TIES_CLOSED,
    MEASURE_IN_SECTION,
    SECTIONS_KNOWN,
    WORD_PLACED,
    CHORD_PLACED,
    TEMPO_PLACED,
    FINGERS_IN_LINES,
];

/// Its corrections to when Verovio plays each note, as [`CORRECTIONS`].
const TIMING_CORRECTIONS: [(&str, &str); 39] = [
    HELD_GRACE,
    GRACE_BEAT,
    GRACE_HOLD,
    BEAT_TIMED,
    BEAT_LENGTH,
    BEAT_SHARED,
    BEAT_NAMED,
    CHORD_SHARED,
    NOTE_SHARED,
    TREMOLO_FROM_NONE,
    TREMOLO_COUNTED,
    LINE_OF_NO_LAYER,
    OSSIA_OF_NO_DEFINITION,
    HEARD_ALREADY,
    HEARD_FROM,
    HEARD_ONCE,
    TREMOLO_STOOD_FOR,
    TIMED_FROM_NONE,
    TIMED_FROM,
    TIMED_ONCE,
    PLACED_FROM_NONE,
    PLACED_WHERE_STOOD_FOR,
    MOVED_FROM_THERE,
    TIES_FROM_NONE,
    TIE_KEPT,
    LATE_KEPT,
    LINE_OVER,
    LINE_FROM,
    TEMPI_FROM_NONE,
    TEMPO_BEFORE,
    TEMPO_DEFINED,
    TEMPO_SAID,
    TEMPI_OF_MEASURE,
    TEMPO_OF_MEASURE,
    ARPEGGIO_TEMPO,
    AFTER_NOTE_TEMPO,
    LAST_GRACE_TEMPO,
    GRACE_TEMPO,
    MEASURES_END,
];

/// Verovio reads a hidden rest without a written value (`<type>`), as a silent voice is often
/// written, as an `mSpace`, whatever its duration, and gives that no length. What follows one in its
/// measure, the next measure's clef, was then drawn at the measure's start, before notes written in
/// the clef before it (#122). It is read here as the `<forward>` it amounts to: time that passes.
/// One with notations (a fermata) is left as it was, not to lose them, and one of a chord, whose time
/// does not pass (#161).
const HIDDEN_REST: (&str, &str) = (
    r#"else if (IsElement(child, "forward")) {"#,
    r#"else if (IsElement(child, "forward")
            || (IsElement(child, "note") && HasAttributeWithValue(child, "print-object", "no") && child.child("rest")
                && !child.child("chord")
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
/// changes with a measure. What it computes there only has to be past the end of the measure: as far as
/// an int goes in a measure of many beats, each counted in millions (#183).
const NO_METER: (&str, &str) = (
    "4 * m_ppq * steps / m_meterUnit;",
    "(int)std::min<long long>(4LL * m_ppq * steps / std::max(m_meterUnit, 1), std::numeric_limits<int>::max());",
);

/// The end of a principal voice that never started was put on the first of none. There is nothing to
/// end.
const VOICE_END: (&str, &str) = (
    r#"        if (HasAttributeWithValue(lead, "type", "stop")) {"#,
    r#"        if (HasAttributeWithValue(lead, "type", "stop") && m_bracketStack.empty()) {
        }
        else if (HasAttributeWithValue(lead, "type", "stop")) {"#,
);

/// Time that passes was never filled in a score that does not say how it counts it. One counted in
/// other divisions than `piece_file.rs` found (given twice, say) filled the memory (#161).
const NO_DIVISIONS: (&str, &str) = (
    "    while (dur > 0) {",
    "    while (dur > 0 && m_ppq > 0 && dur <= 1000.0 * m_ppq) {",
);

/// What the next corrections keep of the score being read (#138). Its reader is one class, whose
/// members the bridge must know as they are: this is beside it, for the one thread that reads.
///
/// - The octave lines of a staff that started or stopped in this measure, and when. Verovio kept the
///   last one read: a voice written after another, back at the measure's start, was drawn an octave
///   low before the line, and an octave high under one that had stopped since. Verovio draws a line
///   from the next note it reads: one that sounds before the line's own time is under it too.
/// - The notes of this measure. A voice may be written whole before the one a line starts or stops in:
///   how they are written is known once all the measure is read (#160). A line ends on the last note
///   read before its stop, however far back that is written. A grace note has the time of the next
///   note: what is written after it does not change it.
/// - The order clefs and notes are read in.
const KEPT_ASIDE: (&str, &str) = (
    "Measure *MusicXmlInput::FindMeasureByCount(int measureCount) const\n{\n",
    r#"namespace {
    struct OctaveChange {
        int staff;
        int time;
        int octaves;
        bool drawn; // whether the note it is drawn from was read
        int after; // how many notes were read before it, and when it is for them
        int timeForThem;
    };
    thread_local std::vector<OctaveChange> t_octaveChanges;
    thread_local std::vector<int> t_octavesBefore;
    struct NoteRead {
        int staff; // the one it is drawn on
        int staffOfVoice;
        int time;
        int octave; // the one it sounds at
        int place; // among the notes read
        bool grace;
    };
    thread_local std::map<Note *, NoteRead> t_notes;
    thread_local int t_notesRead = 0;
    thread_local int t_lastTime = -1; // of the last one read that is no grace note
    thread_local std::map<const Object *, int> t_read;
    thread_local int t_readCount = 0;
    thread_local int t_written = 0;
    // The measures of the score by their place.
    thread_local std::vector<Measure *> t_places;
    thread_local std::set<std::string> t_sectioned; // the names of those in `m_sections`
    // The place of each measure of each part.
    thread_local std::map<pugi::xml_node, std::vector<int>> t_placesOf;
    // The silences of several measures, by place: how many the one that starts there lasts, or 0; and
    // where the one that started before and goes on there did, or -1.
    struct Silence {
        int lasts = 0;
        int from = -1;
    };
    thread_local std::vector<Silence> t_silences;

    Silence SilenceAt(int place)
    {
        return ((place >= 0) && (place < (int)t_silences.size())) ? t_silences[place] : Silence();
    }

    // Whether a measure holds more than its notes and rests: what is written inside a silence of several
    // measures is not read.
    bool SaysMore(pugi::xml_node measure)
    {
        static const std::set<std::string> more = { "direction", "sound", "harmony", "figured-bass" };
        static const std::set<std::string> changes = { "divisions", "key", "time", "clef", "transpose" };
        for (pugi::xml_node held : measure.children()) {
            const std::string name = held.name();
            if (more.contains(name)) return true;
            if (name != "attributes") continue;
            for (pugi::xml_node change : held.children()) {
                if (changes.contains(change.name())) return true;
            }
            if (held.select_node("measure-style/slash | measure-style/measure-repeat")) return true;
        }
        return false;
    }

    // Whether the piece goes elsewhere from a measure, or comes back to it: a silence is of a single
    // section, which may start with it.
    bool Turns(pugi::xml_node measure, bool isStart)
    {
        for (pugi::xml_node barline : measure.children("barline")) {
            const bool isLeft = std::string(barline.attribute("location").as_string()) == "left";
            if ((barline.child("repeat") || barline.child("ending")) && !(isStart && isLeft)) return true;
        }
        return false;
    }

    // Finds the place of each measure, then which silences of several measures are ones: those where every
    // part is silent and says nothing else, that no part cuts otherwise. The others are given a name no one reads, and their measures
    // read one by one.
    void PlaceMeasures(pugi::xml_node root)
    {
        t_placesOf.clear();
        t_silences.clear();
        struct Said {
            bool sounds = false; // whether a part has a note there
            bool more = false; // or what keeps it from being inside a silence of several measures
            bool turns = false; // or from being the first of one
            int lasts = 0; // how many measures are silent from there on, as the parts say
            bool agreed = true;
            std::vector<pugi::xml_node> by;
        };
        std::vector<Said> all;
        std::map<std::string, int> numbers;
        const bool silences = root.select_node(".//multiple-rest");
        size_t first = 0;
        for (const pugi::xpath_node &listed : root.select_nodes("/score-partwise/part-list/score-part")) {
            const std::string id = listed.node().attribute("id").as_string();
            const pugi::xml_node part = root.find_child_by_attribute("part", "id", id.c_str());
            // The reader leaves the others out.
            if (!part.select_node("measure/attributes") || t_placesOf.contains(part)) continue;
            const auto measures = part.children("measure");
            const size_t count = std::distance(measures.begin(), measures.end());
            const bool isFirst = t_placesOf.empty();
            if (isFirst) first = count;
            std::vector<int> &places = t_placesOf[part];
            for (pugi::xml_node measure : measures) {
                int place = (int)places.size();
                const std::string number = measure.attribute("number").as_string();
                if (count != first) {
                    const int next = places.empty() ? 0 : places.back() + 1;
                    const auto same = numbers.find(number);
                    place = ((same != numbers.end()) && (same->second >= next)) ? same->second : std::max(place, next);
                }
                if (isFirst || (count != first)) numbers.emplace(number, place);
                places.push_back(place);
                if (!silences) continue;
                if ((int)all.size() <= place) all.resize(place + 1);
                Said &said = all[place];
                for (pugi::xml_node note : measure.children("note")) {
                    if (!note.child("rest")) said.sounds = true;
                }
                said.more = said.more || SaysMore(measure) || Turns(measure, false);
                said.turns = said.turns || Turns(measure, true);
                for (const pugi::xpath_node &rest : measure.select_nodes(".//multiple-rest")) {
                    const int lasts = std::max(rest.node().text().as_int(), 1);
                    if (said.lasts == 0) said.lasts = lasts;
                    if (said.lasts != lasts) said.agreed = false;
                    said.by.push_back(rest.node());
                }
            }
        }
        // How many places before each one have a note, and how many more, or a silence that starts there.
        std::vector<int> sound(1, 0), cut(1, 0);
        for (const Said &said : all) {
            sound.push_back(sound.back() + (said.sounds ? 1 : 0));
            cut.push_back(cut.back() + ((said.more || (said.lasts > 0)) ? 1 : 0));
        }
        t_silences.resize(all.size());
        for (size_t place = 0; place < all.size(); ++place) {
            const Said &said = all[place];
            if (said.lasts == 0) continue;
            const size_t end = std::min(all.size(), place + said.lasts);
            const bool turns = said.turns && (said.lasts > 1);
            if (said.agreed && !turns && (sound[end] == sound[place]) && (cut[end] == cut[place + 1])) {
                // One that says more measures than are left ends with the piece (#219).
                t_silences[place].lasts = (int)(end - place);
                if (t_silences[place].lasts < said.lasts) {
                    for (pugi::xml_node rest : said.by) rest.text().set(t_silences[place].lasts);
                }
                for (size_t next = place + 1; next < end; ++next) t_silences[next].from = (int)place;
                continue;
            }
            for (pugi::xml_node rest : said.by) rest.set_name("cut-rest");
        }
    }

    // What is written that the score does not hold itself: so much of it is no score's.
    void CountWritten(int count)
    {
        t_written += count;
        if (t_written > 200000) throw std::runtime_error("its silences never end");
    }

    // The octaves a note is written below where it sounds, were it on this staff.
    int OctavesOf(const NoteRead &note, int staff)
    {
        int octaves = (staff >= 0 && staff < (int)t_octavesBefore.size()) ? t_octavesBefore[staff] : 0;
        int last = std::numeric_limits<int>::min();
        for (const OctaveChange &change : t_octaveChanges) {
            const bool before = (note.place <= change.after);
            const int time = before ? change.timeForThem : change.time;
            const bool changed = (time < note.time) || ((time == note.time) && !(before && note.grace));
            if ((change.staff == staff) && changed && (time >= last)) {
                octaves = change.octaves;
                last = time;
            }
        }
        return octaves;
    }

    // A note, or a rest, is read on this staff at this time.
    void DrawOctavesFrom(int staff, int time, bool grace)
    {
        for (OctaveChange &change : t_octaveChanges) {
            if (!change.drawn && (change.staff == staff)) {
                change.time = std::min(change.time, time);
                change.timeForThem = std::min(change.timeForThem, time);
            }
            change.drawn = true;
        }
        ++t_notesRead;
        if (!grace) t_lastTime = time;
    }

    // Whether a line starts or stops on a staff in this measure.
    bool OctavesChange(int staff)
    {
        return std::any_of(t_octaveChanges.begin(), t_octaveChanges.end(),
            [staff](const OctaveChange &change) { return change.staff == staff; });
    }

    // The octave each note of the measure is written at. The one it sounds at is said too on a staff with
    // a line: Verovio would else move those that sound within what it draws.
    void WriteOctaves()
    {
        for (const auto &[note, read] : t_notes) {
            const int octaves = OctavesOf(read, read.staff);
            note->SetOct(read.octave - octaves);
            if ((octaves != 0) || (OctavesOf(read, read.staffOfVoice) != 0) || OctavesChange(read.staffOfVoice)) {
                note->SetOctGes(read.octave);
            }
        }
        t_notes.clear();
    }
} // namespace

Measure *MusicXmlInput::FindMeasureByCount(int measureCount) const
{
    if ((measureCount >= 0) && (measureCount < (int)t_places.size())) return t_places[measureCount];
"#,
);

const SCORE_START: (&str, &str) = (
    "    pugi::xpath_node scoreMidiBpm = root.select_node(",
    "    t_octaveChanges.clear();\n    t_octavesBefore.clear();\n    t_notes.clear();\n    t_read.clear();\n    t_written = 0;\n    t_places.clear();\n    t_sectioned.clear();\n    PlaceMeasures(root);\n    pugi::xpath_node scoreMidiBpm = root.select_node(",
);

/// Figures are placed one after another until a note is read, and those of a measure with none went on
/// from the measure before (#183): each measure starts again.
const MEASURE_START: (&str, &str) = (
    "    // reset clef changed flag\n",
    "    m_durFb = 0;\n    t_octaveChanges.clear();\n    t_notes.clear();\n    t_notesRead = 0;\n    t_lastTime = -1;\n    t_octavesBefore = m_octDis;\n    // reset clef changed flag\n",
);

const CLEF_READ: (&str, &str) = (
    "            m_clefChanged++;",
    "            m_clefChanged++;\n            t_read[meiClef] = ++t_readCount;",
);

const ELEMENT_READ: (&str, &str) = (
    "        m_layerTimes[layer].emplace(m_durTotal + duration, element);",
    "        m_layerTimes[layer].emplace(m_durTotal + duration, element);\n        t_read[element] = ++t_readCount;",
);

/// A clef was drawn in the voice it is written with. When that voice holds a note through the
/// clef's time, it came after that note, past the notes of the other voices it is for. It is
/// drawn in a voice that has something end when it comes, if there is one.
const CLEF_VOICE: (&str, &str) = (
    "    ListOfObjects staffLayers = staff->FindAllDescendantsByType(LAYER, false);\n",
    r"    ListOfObjects staffLayers = staff->FindAllDescendantsByType(LAYER, false);
    const auto changesThen = [this, scoreOnset](Layer *one) {
        const auto times = m_layerTimes.find(one);
        return times != m_layerTimes.end() && times->second.contains(scoreOnset);
    };
    if (scoreOnset && !changesThen(layer)) {
        for (Object *one : staffLayers) {
            if (changesThen(vrv_cast<Layer *>(one))) {
                layer = vrv_cast<Layer *>(one);
                break;
            }
        }
    }
",
);

/// A clef given before a grace note was put after it, both being at the same time.
const CLEF_BEFORE_GRACE: (&str, &str) = (
    "                this->InsertClefIntoObject(layerElement, clefToAdd, otherLayer, actualScoreOnSet, true);",
    r"                bool after = true;
                while (layerElement->IsGraceNote() && t_read[layerElement] > t_read[clef]) {
                    if (end == start) {
                        after = false;
                        break;
                    }
                    layerElement = (--end)->second;
                }
                this->InsertClefIntoObject(layerElement, clefToAdd, otherLayer, actualScoreOnSet, after);",
);

/// The silence between two notes of a voice was timed from its own start, not from the measure's: a
/// clef that changes in it, or after it, was put past notes it is for. Verovio cuts a silence at its
/// clefs, but writes it in halves, quarters, eighths and so on, and drops what is left: cut where
/// they do not add up (at a triplet's note), it was shorter, and what follows it early. It is then
/// left whole, and the clef after it.
const SPACE_FROM: (&str, &str) = (
    "        this->FillSpace(layer, m_durTotal - currTime, true);",
    "        this->FillSpace(layer, m_durTotal - currTime, true, currTime);",
);

const SPACE_CLEFS: (&str, &str) = (
    r"            if (clefChange.m_scoreOnset < dur) {
                durs.push_back(clefChange.m_scoreOnset - processed);
                processed = clefChange.m_scoreOnset;
            }",
    r"            const int until = clefChange.m_scoreOnset - offset;
            const auto adds = [this](int time) {
                while (time > 0) {
                    if (m_ppq <= 0 || time > 1000.0 * m_ppq) return false;
                    const double quarters = pow(2, floor(log((double)time / m_ppq) / log(2)));
                    const double part = m_ppq * std::min(quarters, 2.0);
                    if (part != floor(part)) return false;
                    time -= (int)part;
                }
                return true;
            };
            if (until > processed && until < dur && adds(until - processed) && adds(dur - until)) {
                durs.push_back(until - processed);
                processed = until;
            }",
);

const SPACE_PARTS: (&str, &str) = (
    "                this->FillSpace(layer, durList, false, processed);",
    "                this->FillSpace(layer, durList, false, offset + processed);",
);

const OCTAVE_STOP: (&str, &str) = (
    "            m_octDis[staffNum] = 0;",
    "            m_octDis[staffNum] = 0;\n            t_octaveChanges.push_back(\n                { staffNum, m_durTotal, 0, true, t_notesRead, std::max(m_durTotal, t_lastTime + 1) });",
);

const OCTAVE_START: (&str, &str) = (
    "            m_octaveStack.push_back(octave);",
    "            m_octaveStack.push_back(octave);\n            t_octaveChanges.push_back(\n                { staffNum, m_durTotal, m_octDis[staffNum], false, t_notesRead, m_durTotal });",
);

const NOTE_READ: (&str, &str) = (
    "    Fraction onset = m_durTotal; // keep note onsets for later\n",
    r#"    Fraction onset = m_durTotal; // keep note onsets for later
    const int staffRead = node.child("staff").text().as_int();
    DrawOctavesFrom((staffRead > 0) ? staffRead + staffOffset : staff->GetN(), m_durTotal, node.child("grace"));
"#,
);

const NOTE_OCTAVE: (&str, &str) = (
    r"            if ((m_octDis[notationStaffN] != 0) || (m_octDis[staff->GetN()] != 0)) {
                note->SetOct(octaveNum - m_octDis[notationStaffN]);
                note->SetOctGes(octaveNum);
            }
            else {
                note->SetOct(octaveNum);
            }
",
    r"            note->SetOct(octaveNum);
            t_notes[note]
                = { notationStaffN, staff->GetN(), m_durTotal, octaveNum, t_notesRead, static_cast<bool>(grace) };
",
);

const NOTE_DROPPED: (&str, &str) = (
    "                delete note;\n",
    "                t_notes.erase(note);\n                delete note;\n",
);

const MEASURE_READ: (&str, &str) = (
    "    this->MatchTies(true);\n",
    "    WriteOctaves();\n    this->MatchTies(true);\n",
);

/// A tie ends on a note that starts after its own, but a grace note's own time is its main note's: it
/// stayed open, and took the end of the next tie of its key, however far, whose note was silent.
const GRACE_TIE: (&str, &str) = (
    "                && (iter->m_note->GetScoreTimeOnset() < jter->m_note->GetScoreTimeOnset())",
    r"                && ((iter->m_note->GetScoreTimeOnset() < jter->m_note->GetScoreTimeOnset())
                    || ((iter->m_note->GetScoreTimeOnset() == jter->m_note->GetScoreTimeOnset())
                        && iter->m_note->IsGraceNote() && !jter->m_note->IsGraceNote()))",
);

/// The end of a tie is not struck, and was passed over with the grace notes before it: one tied to
/// its main note was played before the next note instead.
const HELD_GRACE: (&str, &str) = (
    r"    if (note->GetScoreTimeTiedDuration() < 0) {
        return FUNCTOR_SIBLINGS;
    }

    // Handle grace notes",
    r"    if (note->GetScoreTimeTiedDuration() < 0) {
        const bool held = std::any_of(m_graces.begin(), m_graces.end(), [](const auto &grace) {
            return std::any_of(grace.notes.begin(), grace.notes.end(),
                [](const Note *one) { return one->GetScoreTimeTiedDuration() > 0; });
        });
        if (held && !note->IsGraceNote()) {
            this->SetGraceNotesFor(note);
            m_graces.clear();
        }
        return FUNCTOR_SIBLINGS;
    }

    // Handle grace notes",
);

const GRACE_BEAT: (&str, &str) = (
    "SetGraceNotesFor(Note *refNote)\n{\n    Fraction startTime = refNote->GetScoreTimeOnset();\n",
    "SetGraceNotesFor(Note *refNote)\n{\n    Fraction startTime = refNote->GetScoreTimeOnset();\n    const Fraction beat = startTime;\n",
);

/// A grace note tied to its main note is held until the end of that one: no later for the time the
/// grace notes take from it, no sooner for those that come between.
const GRACE_HOLD: (&str, &str) = (
    r"            this->SetNoteOrChordStartStop(refNote, startTime + totalDur);
        }
    }
",
    r"            this->SetNoteOrChordStartStop(refNote, startTime + totalDur);
        }
    }

    Fraction graceEnd = startTime;
    for (const auto &grace : m_graces) {
        graceEnd = graceEnd + graceNoteDur;
        for (Note *note : grace.notes) {
            const Fraction tied = note->GetScoreTimeTiedDuration();
            if (tied > 0) note->SetScoreTimeTiedDuration((beat + tied > graceEnd) ? beat + tied - graceEnd : Fraction(0));
        }
    }
",
);

/// A part has as many staves as it says, none even: its notes were then put on a staff that is not
/// there. As many as `piece_file.rs` lets through (#161, as those below).
const STAVES_READ: (&str, &str) = (
    "        nbStaves = staves.node().text().as_int();",
    "        nbStaves = std::clamp(staves.node().text().as_int(), 1, 16);",
);

/// A part has the staves its first attributes say, but it may say them later, when its left hand comes
/// in (#153). They are said at once, each with its first clef, unless notes of its come before that
/// one.
const STAVES_LATE: (&str, &str) = (
    "short int MusicXmlInput::ReadMusicXmlPartAttributesAsStaffDef(\n",
    r#"static void DeclareStavesAtOnce(pugi::xml_node part)
{
    pugi::xml_node first = part.child("measure").child("attributes");
    if (!first) return;
    const auto said = [](pugi::xml_node staves) { return staves ? std::clamp(staves.text().as_int(), 1, 16) : 1; };
    const int declared = said(first.child("staves"));
    int most = declared;
    std::map<int, pugi::xml_node> clefs;
    std::set<int> started;
    for (pugi::xml_node measure : part.children("measure")) {
        for (pugi::xml_node child : measure.children()) {
            const std::string name = child.name();
            if (name == "note") {
                started.insert(child.child("staff").text().as_int(1));
            }
            if (name != "attributes") continue;
            for (pugi::xml_node staves : child.children("staves")) most = std::max(most, said(staves));
            for (pugi::xml_node clef : child.children("clef")) {
                const int staff = clef.attribute("number").as_int(1);
                if (!started.contains(staff)) clefs.emplace(staff, clef);
            }
        }
    }
    if (most == declared) return;
    pugi::xml_node staves = first.child("staves");
    if (!staves) staves = first.append_child("staves");
    staves.text().set(most);
    for (const auto &[staff, clef] : clefs) {
        if ((staff <= declared) || (staff > most) || (clef.parent() == first)) continue;
        first.append_copy(clef);
        clef.parent().remove_child(clef);
    }
}

short int MusicXmlInput::ReadMusicXmlPartAttributesAsStaffDef(
"#,
);

/// A part whose first measure says nothing of it, but a later one does, was left out without a word.
const STARTED_LATE: (&str, &str) = (
    "            if (!partFirstMeasure.child(\"attributes\")) {\n",
    r#"            if (partFirstMeasure && !partFirstMeasure.child("attributes") && part.select_node("measure/attributes")) {
                pugi::xml_node(partFirstMeasure).prepend_child("attributes");
            }
            if (!partFirstMeasure.child("attributes")) {
"#,
);

const STAVES_GATHERED: (&str, &str) = (
    "    // First get the number of staves in the part\n",
    "    DeclareStavesAtOnce(node.parent());\n    // First get the number of staves in the part\n",
);

/// The octaves of an octave line were written at the number of its staff, one its part does not have
/// even: past the end of the list. The line is left out. One that says no staff is its part's first,
/// and was taken for the score's (#160).
const OCTAVE_OF_NO_STAFF: (&str, &str) = (
    "    if (xmlShift) {\n        const short int staffNum = (!staffNode) ? 1 : staffNode.text().as_int() + staffOffset;\n",
    r"    const int shiftStaff = (staffNode ? staffNode.text().as_int() : 1) + staffOffset;
    if (xmlShift && (shiftStaff > 0) && (shiftStaff < (int)m_octDis.size())) {
        const short int staffNum = shiftStaff;
",
);

/// A voice that goes back to before its measure had a clef looked for among notes that all come
/// earlier, and put before the one after the last. A measure starts at its start.
const BACK_TO_START: (&str, &str) = (
    r#"    m_durTotal -= node.child("duration").text().as_int();"#,
    r#"    m_durTotal = std::max(m_durTotal - node.child("duration").text().as_int(), 0);"#,
);

/// What an open string sounds is counted down from a note by its fret: below the lowest C, its name
/// was looked for before the first.
const FRET_TOO_LOW: (&str, &str) = (
    "    const int semitones = midi - 12; // C0 = 0\n",
    "    const int semitones = std::max(midi - 12, 0); // C0 = 0\n",
);

/// The staff of all the notes of a chord was given to the chord, and to what holds a tablature's notes
/// too, as if it were one: written elsewhere in it.
const CHORD_OF_NO_NOTE: (&str, &str) = (
    "    Chord *chord = vrv_cast<Chord *>(m_elementStackMap.at(layer).back());",
    "    if (!m_elementStackMap.at(layer).back()->Is(CHORD)) return;\n    Chord *chord = vrv_cast<Chord *>(m_elementStackMap.at(layer).back());",
);

/// A tuning a score brings is read without a check: one with no names, or whose notes never rise, ends
/// the process or never ends. A piano has its own.
const NO_TUNING: (&str, &str) = ("    if (abletonTuning) {", "    if (false) {");

/// A silence is written in halves at most, again and again in a voice that goes back and forth, or in
/// each of many voices: a small score filled the memory (#172, as those below). As many as the notes
/// `piece_file.rs` lets through; a score has a few for each voice of a measure.
const SPACE_COUNTED: (&str, &str) = (
    "        durStr = std::to_string(int(4 / quarters));\n",
    "        CountWritten(1);\n        durStr = std::to_string(int(4 / quarters));\n",
);

/// A rest among slashes is written as a slash for each beat. Each counts for many: what is played
/// before it is looked through for each.
const SLASH_COUNTED: (&str, &str) = (
    "                    BeatRpt *slash = new BeatRpt;\n",
    "                    CountWritten(20);\n                    BeatRpt *slash = new BeatRpt;\n",
);

/// A repeat that starts nowhere goes back to the start: many of them, each played many times, never
/// end. A piece plays its sections some hundred times in all.
const PLAYED_COUNTED: (&str, &str) = (
    "    auto addRef = [expansion](musicxml::SectionInfo &sectionInfo) {\n",
    r#"    int played = 0;
    auto addRef = [expansion, &played](musicxml::SectionInfo &sectionInfo) {
        if (++played > 4000) throw std::runtime_error("its repeats never end");
"#,
);

/// A rest of 0 measures counted one less than there are: the next parts were put past the end.
const REST_OF_NO_MEASURE: (&str, &str) = (
    "const int multiRestLength = multiRestNode.text().as_int();",
    "const int multiRestLength = std::max(multiRestNode.text().as_int(), 1);",
);

/// The measures of a part are put with those of the same number. A part that counts otherwise, from its
/// upbeat or not, was moved by one, and what had no place left was left out. A part of as many measures
/// as the first is put with it measure by measure, whatever their numbers. They say only which measures
/// another part lacks, and Gamme refuses one they do not say it of (`piece_file.rs`). The place is found
/// before the measure is read ([`KEPT_ASIDE`]): what goes by it, a dynamic or a clef, was put by the
/// place among the part's own measures, one early after an upbeat the part lacks (#234).
const MEASURE_BY_PLACE: (&str, &str) = (
    r"        Measure *existingMeasure = NULL;
        // Search by measure number first
        ListOfObjects matchingMeasures;
        AttNNumberLikeComparison comparisonMeasure(MEASURE, measure->GetN());
        section->FindAllDescendantsByComparison(&matchingMeasures, &comparisonMeasure, 1);
        // For now take the first match
        if (!matchingMeasures.empty()) {
            existingMeasure = vrv_cast<Measure *>(matchingMeasures.front());
        }
        // Prefer any measure with matching index (measure numbers might be non-unique)
        for (Object *object : matchingMeasures) {
            Measure *matchingMeasure = vrv_cast<Measure *>(object);
            if (m_measureCounts.at(matchingMeasure) == i) {
                existingMeasure = matchingMeasure;
                break;
            }
        }
        if (existingMeasure) {
",
    r"        const Staff *itsStaff = vrv_cast<const Staff *>(measure->GetFirst(STAFF));
        const auto isFree = [itsStaff](Measure *one) {
            AttNIntegerComparison same(STAFF, itsStaff ? itsStaff->GetN() : -1);
            return one && !one->FindDescendantByComparison(&same, 1);
        };
        Measure *existingMeasure = isFree(there) ? there : NULL;
        if (existingMeasure) {
",
);

const MEASURE_PLACED: (&str, &str) = (
    "        section->AddChild(measure);\n        contentMeasure = measure;\n",
    r"        section->AddChild(measure);
        contentMeasure = measure;
        if ((int)t_places.size() <= i) t_places.resize(i + 1, NULL);
        t_places[i] = measure;
",
);

/// Each measure of each part was looked for among all the others, up to four times: a long score of many
/// parts was slow to put together (#183, as the next two and [`KEPT_ASIDE`]). Where each is and which are
/// in a section are kept.
const MEASURE_NEXT: (&str, &str) = (
    "    if (section->GetChildCount(MEASURE) <= i - GetMrestMeasuresCountBeforeIndex(i)) {\n",
    "    Measure *there = (i < (int)t_places.size()) ? t_places[i] : NULL;\n    if (!there) {\n",
);

const MEASURE_IN_SECTION: (&str, &str) = (
    "            m_sections.back().second.push_back(contentMeasure);\n",
    "            m_sections.back().second.push_back(contentMeasure);\n            t_sectioned.insert(contentMeasure->GetID());\n",
);

const SECTIONS_KNOWN: (&str, &str) = (
    r"    for (const auto &section : m_sections) {
        for (Measure *sectionMeasure : section.second) {
            if (sectionMeasure->GetID() == measure->GetID()) return true;
        }
    }
    return false;
",
    "    return t_sectioned.contains(measure->GetID());\n",
);

/// How far a word, a chord's name or a tempo is placed from where it is written was added to it past
/// what an int holds: one far ahead came before its measure (#183).
const WORD_PLACED: (&str, &str) = (
    "    const double timeStamp = (double)(m_durTotal + offset) * (double)m_meterUnit / (double)(4 * m_ppq) + 1.0;\n\n    if (voice) {\n",
    "    const double timeStamp = ((double)m_durTotal + offset) * (double)m_meterUnit / (double)(4 * m_ppq) + 1.0;\n\n    if (voice) {\n",
);

const CHORD_PLACED: (&str, &str) = (
    "(double)(m_durTotal + durOffset)",
    "((double)m_durTotal + durOffset)",
);

const TEMPO_PLACED: (&str, &str) = (
    "        const double timeStamp = (double)(m_durTotal + offset) * (double)m_meterUnit / (double)(4 * m_ppq) + 1.0;\n        Tempo *tempo",
    "        const double timeStamp = ((double)m_durTotal + offset) * (double)m_meterUnit / (double)(4 * m_ppq) + 1.0;\n        Tempo *tempo",
);

/// The fingers of a chord may be one fingering of several lines: its line break was kept as a
/// character, which no font has, and they were drawn side by side (#248). Each is on a line of its
/// own, as Verovio does of words.
const FINGERS_IN_LINES: (&str, &str) = (
    r"                    Text *text = new Text();
                    text->SetText(UTF8to32(fingText));
",
    r"                    std::stringstream lines(fingText);
                    std::string line;
                    std::getline(lines >> std::ws, line);
                    Text *text = new Text();
                    text->SetText(UTF8to32(line));
                    while (std::getline(lines >> std::ws, line)) {
                        fing->AddChild(text);
                        fing->AddChild(new Lb());
                        text = new Text();
                        text->SetText(UTF8to32(line));
                    }
",
);

/// Its reader of MEI, which it times every score with too, left out the line break of a fingering,
/// which it draws and writes: "3" over "1" was read "31" (#248).
const FINGERS_READ_IN_LINES: (&str, &str) = (
    "    // filter for dynam\n    else if (filterParent->Is(DYNAM)) {\n",
    "    // filter for dynam and fing\n    else if (filterParent->IsAnyOf(std::array{ DYNAM, FING })) {\n",
);

/// A silence of several measures that a part says was one of all the parts, whatever they hold: the notes
/// of another there were lost, and the measures after it moved when two parts said other lengths (#234,
/// as the next three). Which are silences of all is found before any part is read ([`KEPT_ASIDE`]).
const PARTS_PLACED: (&str, &str) = (
    r"    int i = 0;
    for (pugi::xpath_node_set::const_iterator it = measures.begin(); it != measures.end(); ++it) {
        pugi::xpath_node xmlMeasure = *it;
        if (!IsMultirestMeasure(i)) {
",
    r"    int i = 0;
    size_t read = 0;
    const std::vector<int> &places = t_placesOf[node];
    for (pugi::xpath_node_set::const_iterator it = measures.begin(); it != measures.end(); ++it) {
        pugi::xpath_node xmlMeasure = *it;
        i = (read < places.size()) ? places[read] : (int)read;
        ++read;
        const int from = SilenceAt(i).from;
        if (from < 0) {
",
);

/// A part that is silent with the others without saying so was given as many silences as its measure holds
/// elements, one after the other. It has one on each staff, and the rest of the measure is read.
const SILENCE_READ: (&str, &str) = (
    r#"    const bool isMultiRest = node.select_node(".//multiple-rest");

    const auto mrestPositonIter = m_multiRests.find(index);
    bool isMRestInOtherSystem = (mrestPositonIter != m_multiRests.end());
    int multiRestStaffNumber = 1;
"#,
    r#"    const int silence = SilenceAt(index).lasts;
    const bool isMultiRest = (silence > 0);
    if (isMultiRest && !node.select_node(".//multiple-rest")) {
        for (int staffNum = 1; staffNum <= nbStaves; ++staffNum) {
            MultiRest *multiRest = new MultiRest;
            multiRest->SetNum(silence);
            this->AddLayerElement(SelectLayer(staffNum, measure), multiRest);
        }
    }
"#,
);

const SILENCE_OF_ANOTHER: (&str, &str) = (
    r#"        else if (isMRestInOtherSystem && !isMultiRest) {
            if ((multiRestStaffNumber > 1) && !IsElement(child, "backup")) continue;
            MultiRest *multiRest = new MultiRest;
            multiRest->SetNum(mrestPositonIter->second - mrestPositonIter->first + 1);
            Layer *layer = SelectLayer(multiRestStaffNumber, measure);
            this->AddLayerElement(layer, multiRest);
            if (multiRestStaffNumber < nbStaves) multiRestStaffNumber++;
            continue;
        }
"#,
    "",
);

/// Which silences there are is known already.
const SILENCE_KNOWN: (&str, &str) = (
    "            m_multiRests[index] = index + multiRestLength - 1;\n",
    "",
);

/// The measure such a silence starts in was looked for at its end, among all those of the score: a long
/// one of many silences was slow to read.
const SILENCE_ENDED: (&str, &str) = (
    r#"            auto lastElementIter = std::find_if(m_multiRests.begin(), m_multiRests.end(),
                [i](const std::pair<int, int> &elem) { return i == elem.second; });
            if (lastElementIter != m_multiRests.end()) {
                auto measureIter = std::find_if(m_measureCounts.begin(), m_measureCounts.end(),
                    [lastElementIter](
                        const std::pair<Measure *, int> &elem) { return lastElementIter->first == elem.second; });
                if (measureIter != m_measureCounts.end()) {
                    for (auto it = xmlMeasure.node().begin(); it != xmlMeasure.node().end(); ++it) {
                        if (IsElement(*it, "barline")) {
                            this->ReadMusicXmlBarLine(*it, measureIter->first);
"#,
    r#"            if (SilenceAt(i + 1).from != from) {
                if (Measure *start = this->FindMeasureByCount(from)) {
                    for (auto it = xmlMeasure.node().begin(); it != xmlMeasure.node().end(); ++it) {
                        if (IsElement(*it, "barline")) {
                            this->ReadMusicXmlBarLine(*it, start);
"#,
);

/// How a score counts, when it does not say, is found from its first note: 0 for a short one, which
/// what is placed in the measure was divided by.
const DIVISIONS_OF_NONE: (&str, &str) = (
    "        m_ppq = (double)duration * pow(2, ConvertTypeToDur(typeStr) - 2) / 4;\n",
    "        m_ppq = std::max<int>((double)duration * pow(2, ConvertTypeToDur(typeStr) - 2) / 4, 1);\n",
);

/// What is placed in a measure by its time (a word, a tempo) was counted past what an int holds. As far
/// as this, in beats, is past any measure.
const PLACE_FAR_AWAY: (&str, &str) = (
    "    time = time - 1.0;\n",
    r"    time = time - 1.0;
    if (!(time > -300000.0)) time = -300000.0;
    if (time > 300000.0) time = 300000.0;
",
);

/// The copies of what is played again are named after all those before them, for each note: many of
/// them filled the memory. A long piece played three times has some 100,000 names.
const COPIES_FROM_NONE: (&str, &str) = (
    "void ExpansionMap::Reset()\n{\n",
    "static thread_local size_t t_named = 0;\n\nvoid ExpansionMap::Reset()\n{\n    t_named = 0;\n",
);

const COPIES_COUNTED: (&str, &str) = (
    "    auto list = m_map.find(origXmlId);\n",
    r#"    auto list = m_map.find(origXmlId);
    t_named += ((list != m_map.end()) ? 2 * list->second.size() : 4) * (1 + newXmlId.size() / 32);
    if (t_named > 2000000) throw std::runtime_error("its repeats never end");
"#,
);

/// A note named as the copy of another is in the list of its own copies, which grew as it was read.
const COPIES_OF_THEMSELVES: (&str, &str) = (
    "        for (std::string s : list->second) {\n",
    "        const std::vector<std::string> before = list->second;\n        for (const std::string &s : before) {\n",
);

/// A clef is written in each voice of its staff.
const CLEF_COUNTED: (&str, &str) = (
    "            clefToAdd = new Clef();\n",
    "            CountWritten(1);\n            clefToAdd = new Clef();\n",
);

/// An ending of no number plays nothing, and one that led to itself was gone through for ever.
const PASSED_COUNTED: (&str, &str) = (
    "        // increment visited count\n",
    "        if (++played > 4000) throw std::runtime_error(\"its repeats never end\");\n        // increment visited count\n",
);

/// The number of an ending is put between quotes in a question to the file, which one in it ended.
const ENDING_QUOTED: (&str, &str) = (
    "        std::string endingNumber = ending.attribute(\"number\").as_string();\n",
    "        std::string endingNumber = ending.attribute(\"number\").as_string();\n        std::erase(endingNumber, '\\'');\n",
);

/// Each end of a tie was kept as many times as there are ties open on its key, those never ended too. A
/// key has a few in each voice, and all of them together some tens.
const TIES_OPEN: (&str, &str) = (
    "    m_tieStack.push_back(musicxml::OpenTie(tie, note, layerNum));\n",
    "    if (m_tieStack.size() >= 1000) m_tieStack.erase(m_tieStack.begin());\n    m_tieStack.push_back(musicxml::OpenTie(tie, note, layerNum));\n",
);

const TIES_CLOSED: (&str, &str) = (
    "std::max(matchingTies, 1)",
    "std::clamp(matchingTies, 1, 16)",
);

/// A slash plays the beat before it again. That beat was a quarter whatever the meter: in eighths each
/// took the one before with it, twice as many notes every time. It is as long as the slash itself is,
/// whose meter may be one its voice changes to (#189).
const BEAT_LENGTH: (&str, &str) = (
    "    AlignMeterParams params;\n    double beatLength = beatRpt->GetAlignmentDuration(params).ToDouble() * SCORE_TIME_UNIT;\n",
    "    const auto timed = t_beats.find(beatRpt);\n    const double beatLength = (timed != t_beats.end()) ? timed->second.ToDouble() : 0.0;\n",
);

/// A slash that stands for another (`@sameas`) has its own time: it was given to the other, which was
/// played there, and had none itself (#362).
const BEAT_TIMED: (&str, &str) = (
    "        rpt->SetScoreTimeOnset(m_currentScoreTime);\n",
    r"        BeatRpt *slash = (layerElement == element) ? rpt : dynamic_cast<BeatRpt *>(layerElement);
        if (slash) {
            slash->SetScoreTimeOnset(m_currentScoreTime);
            t_beats[slash] = incrementScoreTime;
        }
",
);

/// What a voice shares with another is played once, by the other ([`HEARD_ALREADY`]): it is the voice's
/// too, for its slashes to repeat.
const BEAT_SHARED: (&str, &str) = (
    "FunctorCode GenerateMIDIFunctor::VisitBeatRpt(const BeatRpt *beatRpt)\n{\n    // Sameas not taken into account for now\n",
    r"bool HasSlashes()
{
    return !t_beats.empty();
}

// Says the notes of something of the voice being played that another plays.
static void Share(const Object *what, double totalTime, int tpq)
{
    if (!HasSlashes()) return;
    if (what->Is(NOTE)) {
        const Note *note = vrv_cast<const Note *>(what);
        const Object *played = note->HasSameasLink() ? note->GetSameasLink() : note;
        const int from = (totalTime + note->GetScoreTimeOnset().ToDouble()) * tpq;
        const int to = (totalTime + note->GetScoreTimeOffset().ToDouble()) * tpq;
        void ShareNote(const std::string &id, int from, int to);
        ShareNote(played->GetID(), from, std::max(to, from + 1));
        return;
    }
    const LayerElement *element = dynamic_cast<const LayerElement *>(what);
    const Object *link = element ? element->GetSameasLink() : NULL;
    if (link && IsGroup(element)) {
        const StandingFor its(element, link);
        for (const Object *child : link->GetChildren()) Share(child, totalTime, tpq);
        return;
    }
    // A chord, a group of grace notes: its notes keep the times they are written at.
    if (link) what = link;
    for (const Object *child : what->GetChildren()) Share(child, totalTime, tpq);
}

FunctorCode GenerateMIDIFunctor::VisitBeatRpt(const BeatRpt *beatRpt)
{
",
);

/// A slash that stands for another plays the beat that one does (`midibuilder.cpp`), when it is one that is
/// played.
const BEAT_NAMED: (&str, &str) = (
    "    const int tpq = m_midiBuilder.GetTPQ();\n    m_midiBuilder.CopyNotesForBeatRepeat(\n",
    r"    const int tpq = m_midiBuilder.GetTPQ();
    const BeatRpt *named = dynamic_cast<const BeatRpt *>(beatRpt->GetSameasLink());
    int namedAt = -1;
    if (named) {
        const Staff *staff = dynamic_cast<const Staff *>(named->GetFirstAncestor(STAFF));
        const Measure *measure = dynamic_cast<const Measure *>(named->GetFirstAncestor(MEASURE));
        if (measure && (!staff || !staff->IsOssia()) && !IsAside(named)) {
            namedAt = (measure->GetScoreTimeOnset().ToDouble() + named->GetScoreTimeOnset().ToDouble()) * tpq;
        }
        else {
            named = NULL;
        }
    }
    void SaySlash(const Object *slash, const Object *named, int namedAt);
    SaySlash(beatRpt, named, namedAt);
    m_midiBuilder.CopyNotesForBeatRepeat(
",
);

const CHORD_SHARED: (&str, &str) = (
    "    this->HandleOctave(chord);\n",
    "    this->HandleOctave(chord);\n    if (chord->HasSameasLink()) Share(chord, m_totalTime, m_midiBuilder.GetTPQ());\n",
);

const NOTE_SHARED: (&str, &str) = (
    "    m_midiBuilder.SetNotePitch(note->GetID(), this->GetMIDIPitch(note));\n",
    "    m_midiBuilder.SetNotePitch(note->GetID(), this->GetMIDIPitch(note));\n    if (note->HasSameasLink()) Share(note, m_totalTime, m_midiBuilder.GetTPQ());\n",
);

/// What starts with the slash itself was taken for the beat before it, and so was what ended with that
/// beat's start.
const BEAT_ENDS: (&str, &str) = (
    "        if (event.tick >= firstTick && (command == 0x80 || command == 0x90)) {\n",
    r#"        const bool starts = event.isNoteOn() && (event.tick >= firstTick) && (event.tick < lastTick);
        const bool ends = event.isNoteOff() && (event.tick > firstTick);
        if (starts || ends) {
            CountRepeated();
"#,
);

/// A beat repeated may hold others that are, as may each of its voices: the notes doubled with each slash
/// (#189). All that is copied is counted, a note as its start and its end.
///
/// The voices of a staff, and the staves of one track, are played one after the other into that track: a
/// slash repeated the first one's beat, whatever voice it is in. It is its own voice's, with what that
/// one shares with another, which is known by its notes (#362). What two voices share and both repeat is
/// heard once there too. A slash with nothing before it in its voice repeats nothing.
const BEATS_FROM_NONE: (&str, &str) = (
    "void MIDIBuilder::Build(Doc &doc)\n{\n",
    r#"bool HasSlashes();

// An event, by its place in its track.
struct EventAt {
    int track;
    int at;
};
// What a slash played: the events of its track from one to another, and the starts of the notes another
// slash played for it.
struct BeatPlayed {
    int track;
    int from;
    int to;
    std::vector<EventAt> shared;
};
// The slash to play, and when the one it stands for is, if any.
struct Slash {
    const Object *slash;
    const Object *named;
    int namedAt;
};
static thread_local int t_repeated = 0;
static thread_local Slash t_slash = { NULL, NULL, -1 };
// Where the voice being played starts.
static thread_local EventAt t_voice = { 0, 0 };
// The starts of each note, by its name, then by their time.
static thread_local std::map<std::string, std::multimap<int, EventAt>> t_notes;
// Those that are of the voice being played too, but that another plays, by their time.
static thread_local std::set<std::tuple<int, int, int>> t_shared;
// The copy of the start of a note, by its track, its place there and the time of the copy.
static thread_local std::map<std::tuple<int, int, int>, EventAt> t_copies;
// What each slash played, at each time it, or one that stands for it, did.
static thread_local std::map<std::pair<const Object *, int>, BeatPlayed> t_played;

static void CountRepeated()
{
    if (++t_repeated > 1000000) throw std::runtime_error("its repeated beats never end");
}

void SaySlash(const Object *slash, const Object *named, int namedAt)
{
    t_slash = { slash, named, namedAt };
}

static void ShareEvent(int tick, const EventAt &event)
{
    CountRepeated();
    if ((event.track == t_voice.track) && (event.at >= t_voice.at)) return;
    t_shared.insert({ tick, event.track, event.at });
}

void ShareNote(const std::string &id, int from, int to)
{
    const auto its = t_notes.find(id);
    if (its == t_notes.end()) return;
    const auto last = its->second.lower_bound(to);
    for (auto one = its->second.lower_bound(from); one != last; ++one) ShareEvent(one->first, one->second);
}

// A note, whose end is written right after its start.
static void CopyNote(smf::MidiFile &file, int track, const EventAt &start, int by)
{
    const int key = file.getEvent(start.track, start.at).getKeyNumber();
    const int last = std::min(start.at + 2, file.getEventCount(start.track));
    for (int i = start.at; i < last; ++i) {
        smf::MidiEvent &event = file.getEvent(start.track, i);
        if ((i > start.at) && (!event.isNoteOff() || (event.getKeyNumber() != key))) break;
        CountRepeated();
        file.addEvent(track, event.tick + by, event);
    }
}

// Whether a slash that stands for another is done with: that one's beat is played, or it is already, by
// another voice at this time. One that comes later is not known yet: the slash is as any other.
static bool PlaysNamed(smf::MidiFile &file, int track, int at)
{
    const auto [slash, named, namedAt] = t_slash;
    if (!named) return false;
    const auto heard = t_played.find({ named, at });
    if (heard != t_played.end()) {
        const BeatPlayed &beat = heard->second;
        for (int i = beat.from; i < beat.to; ++i) {
            smf::MidiEvent &event = file.getEvent(beat.track, i);
            if (event.isNoteOn()) ShareEvent(event.tick, { beat.track, i });
        }
        for (const EventAt &one : beat.shared) ShareEvent(file.getEvent(one.track, one.at).tick, one);
        return true;
    }
    if (namedAt == at) return true;
    const auto its = t_played.find({ named, namedAt });
    if (its == t_played.end()) return false;
    const BeatPlayed beat = its->second;
    const int from = file.getEventCount(track);
    for (int i = beat.from; i < beat.to; ++i) {
        smf::MidiEvent &event = file.getEvent(beat.track, i);
        CountRepeated();
        file.addEvent(track, event.tick + at - namedAt, event);
    }
    for (const EventAt &one : beat.shared) CopyNote(file, track, one, at - namedAt);
    t_played[{ named, at }] = { track, from, file.getEventCount(track), {} };
    return true;
}

void MIDIBuilder::Build(Doc &doc)
{
    t_repeated = 0;
    t_notes.clear();
    t_shared.clear();
    t_copies.clear();
    t_played.clear();
"#,
);

const NOTE_KEPT: (&str, &str) = (
    "    if (m_midiFile) m_midiFile->addNoteOn(track, tick, channel, key, velocity);\n",
    r"    if (m_midiFile) {
        m_midiFile->addNoteOn(track, tick, channel, key, velocity);
        if (HasSlashes()) t_notes[id].insert({ tick, { track, m_midiFile->getEventCount(track) - 1 } });
    }
",
);

const VOICE_FROM: (&str, &str) = (
    "            doc.Process(generateMIDI);\n",
    r"            t_shared.clear();
            t_voice = { midiTrack, 0 };
            if (m_midiFile && (midiTrack < m_midiFile->getTrackCount())) {
                t_voice.at = m_midiFile->getEventCount(midiTrack);
            }
            doc.Process(generateMIDI);
",
);

/// All that is played before a slash was copied to be looked at, for each slash.
const BEAT_LOOKED_AT: (&str, &str) = (
    "    smf::MidiEvent event;\n    for (int i = 0; i < eventCount; ++i) {\n        event = m_midiFile->getEvent(track, i);\n",
    r"    if (PlaysNamed(*m_midiFile, track, (int)lastTick)) return;
    for (int i = t_voice.at; i < eventCount; ++i) {
        smf::MidiEvent &event = m_midiFile->getEvent(track, i);
",
);

/// What the voice shares, then what the slash played, for those that stand for it.
const BEAT_KEPT: (&str, &str) = (
    "            m_midiFile->addEvent(track, tick, event);\n        }\n    }\n",
    r"            m_midiFile->addEvent(track, tick, event);
            if (starts) t_copies[{ track, i, tick }] = { track, m_midiFile->getEventCount(track) - 1 };
        }
    }
    std::vector<EventAt> shared;
    for (auto one = t_shared.lower_bound({ (int)firstTick, 0, 0 }); one != t_shared.end(); ++one) {
        const auto [start, from, at] = *one;
        if (start >= lastTick) break;
        if (start < firstTick) continue;
        const int tick = start + (int)tickOffset;
        // Another voice repeats it here already.
        const auto copy = t_copies.find({ from, at, tick });
        if (copy != t_copies.end()) {
            shared.push_back(copy->second);
            ShareEvent(tick, copy->second);
            continue;
        }
        t_copies[{ from, at, tick }] = { track, m_midiFile->getEventCount(track) };
        CopyNote(*m_midiFile, track, { from, at }, (int)tickOffset);
    }
    const Object *played = t_slash.named ? t_slash.named : t_slash.slash;
    t_played[{ played, (int)lastTick }] = { track, eventCount, m_midiFile->getEventCount(track), shared };
",
);

/// A tremolo is played as the notes it stands for: as many as its tuplet says, for each note. All
/// together they are five times the notes a score may have.
const TREMOLO_FROM_NONE: (&str, &str) = (
    "InitMIDIFunctor::InitMIDIFunctor() : ConstFunctor()\n{\n",
    "static thread_local long long t_trembled = 0;\n\nInitMIDIFunctor::InitMIDIFunctor() : ConstFunctor()\n{\n    t_trembled = 0;\n    t_heard.clear();\n",
);

const TREMOLO_COUNTED: (&str, &str) = (
    "        if (multiplicity < 1 || totalInQuarterDur <= 0.0) return;\n",
    r#"        if (multiplicity < 1 || totalInQuarterDur <= 0.0) return;
        t_trembled += multiplicity;
        if (t_trembled > 1000000) throw std::runtime_error("its tremolos never end");
"#,
);

/// Verovio counts time in fractions of two ints, which overflowed: a time that is none, or one before
/// the measure. They are counted in 64 bits, then made to fit, the nearest that does.
const FRACTIONS: [(&str, &str); 10] = [
    (
        "Fraction::Fraction(int num, int denom)\n{",
        r"static std::pair<int, int> Fit(long long num, long long denom)
{
    constexpr long long most = std::numeric_limits<int>::max();
    if (denom == 0) denom = 1;
    if (denom < 0) {
        num = -num;
        denom = -denom;
    }
    const long long common = std::gcd(num, denom);
    num /= common;
    denom /= common;
    while ((denom > 1) && ((num > most) || (num < -most) || (denom > most))) {
        num /= 2;
        denom /= 2;
    }
    return { (int)std::clamp(num, -most, most), (int)denom };
}

Fraction::Fraction(int num, int denom)
{",
    ),
    (
        "#include <cassert>\n",
        "#include <algorithm>\n#include <cassert>\n#include <limits>\n#include <tuple>\n",
    ),
    (
        "    int num = m_numerator * other.m_denominator + other.m_numerator * m_denominator;\n    int denom = m_denominator * other.m_denominator;\n",
        r"    const auto [num, denom] = Fit(
        (long long)m_numerator * other.m_denominator + (long long)other.m_numerator * m_denominator,
        (long long)m_denominator * other.m_denominator);
",
    ),
    (
        "    int num = m_numerator * other.m_denominator - other.m_numerator * m_denominator;\n    int denom = m_denominator * other.m_denominator;\n",
        r"    const auto [num, denom] = Fit(
        (long long)m_numerator * other.m_denominator - (long long)other.m_numerator * m_denominator,
        (long long)m_denominator * other.m_denominator);
",
    ),
    (
        "    int num = m_numerator * other.m_numerator;\n    int denom = m_denominator * other.m_denominator;\n",
        "    const auto [num, denom]\n        = Fit((long long)m_numerator * other.m_numerator, (long long)m_denominator * other.m_denominator);\n",
    ),
    (
        "    int num = m_numerator * other.m_denominator;\n    int denom = m_denominator * other.m_numerator;\n",
        "    const auto [num, denom]\n        = Fit((long long)m_numerator * other.m_denominator, (long long)m_denominator * other.m_numerator);\n",
    ),
    (
        r"    int commonDenominator = m_denominator * other.m_denominator;
    int leftNumerator = m_numerator * other.m_denominator;
    int rightNumerator = other.m_numerator * m_denominator;

    // Integer quotient
    int quotient = leftNumerator / rightNumerator;

    // Remainder as a fraction
    Fraction remainder(leftNumerator - quotient * rightNumerator, commonDenominator);
    remainder.Reduce();

    return remainder;
",
        r"    const auto [num, denom]
        = Fit(((long long)m_numerator * other.m_denominator) % ((long long)other.m_numerator * m_denominator),
            (long long)m_denominator * other.m_denominator);
    return Fraction(num, denom);
",
    ),
    (
        "    return m_numerator * other.m_denominator == other.m_numerator * m_denominator;",
        "    return (long long)m_numerator * other.m_denominator == (long long)other.m_numerator * m_denominator;",
    ),
    (
        "    return m_numerator * other.m_denominator <=> other.m_numerator * m_denominator;",
        "    return (long long)m_numerator * other.m_denominator <=> (long long)other.m_numerator * m_denominator;",
    ),
    (
        r"    if (m_denominator < 0) { // Keep the denominator positive
        m_numerator = -m_numerator;
        m_denominator = -m_denominator;
    }
    const int gcdVal = std::gcd(m_numerator, m_denominator);
    if (gcdVal != 1) {
        m_numerator /= gcdVal;
        m_denominator /= gcdVal;
    }
",
        "    std::tie(m_numerator, m_denominator) = Fit(m_numerator, m_denominator);\n",
    ),
];

/// The octave of an accidental of the key is looked for by its step, one that is no step even.
const KEY_OF_NO_STEP: (&str, &str) = (
    "[keySet][pitch - 1]",
    "[keySet][std::max<int>(pitch, 1) - 1]",
);

/// The strings of an instrument were counted in bytes, four for each.
const STRING_OF_NONE: (&str, &str) = (
    "course <= pitchSize)",
    "course <= pitchSize / (int)sizeof(int))",
);

/// What follows is of its reader of MEI, which takes a file at its word (#181). A staff that no
/// `staffDef` defines was looked at all the same: the score is refused.
const STAFF_OF_NO_DEFINITION: (&str, &str) = (
    "    m_currentStaffDef = m_currentScoreDef->GetStaffDef(staff->GetN());\n    assert(m_currentStaffDef);\n",
    r#"    m_currentStaffDef = m_currentScoreDef->GetStaffDef(staff->GetN());
    if (!m_currentStaffDef) throw std::runtime_error("a staff of it is not defined");
"#,
);

/// What belongs to a note, in a voice with none around it, was placed where that note is.
const ARTIC_OF_NO_NOTE: (&str, &str) = (
    "        assert(note);\n        layerElement->SetAlignment(note->GetAlignment());\n    }\n    else if (layerElement->Is(SYL)) {",
    "        if (!note) throw std::runtime_error(\"an articulation of it is of no note\");\n        layerElement->SetAlignment(note->GetAlignment());\n    }\n    else if (layerElement->Is(SYL)) {",
);

const VERSE_OF_NO_NOTE: (&str, &str) = (
    "        assert(parent);\n",
    "        if (!parent) throw std::runtime_error(\"words of it are of no note\");\n",
);

const STEM_OF_NO_NOTE: (&str, &str) = (
    "    assert(m_staff);\n    assert(m_layer);\n    assert(m_interface);\n\n    const int staffSize",
    "    if (!m_staff || !m_layer || !m_interface) throw std::runtime_error(\"a stem of it is of no note\");\n\n    const int staffSize",
);

const SIGN_OF_NO_GROUP: (&str, &str) = (
    "    assert(tabGrp);\n",
    "    if (!tabGrp) throw std::runtime_error(\"a duration of its tablature is of no note\");\n",
);

/// What stands for another element (`@sameas`) is read as one of its kind, whatever that is: a measure
/// even. It stands for one of its own kind only.
const SAME_KIND: (&str, &str) = (
    "            j->second->SetSameasLink(object);\n",
    "            const Object *standing = dynamic_cast<const Object *>(j->second);\n            if (standing && (standing->GetClassId() == object->GetClassId())) j->second->SetSameasLink(object);\n",
);

/// A word goes on to the next (`@next`), which may be placed nowhere.
const NEXT_OF_NO_PLACE: (&str, &str) = (
    "                assert(nextInterface);\n                endParent = vrv_cast<Measure *>(nextInterface->GetStart()->GetFirstAncestor(MEASURE));\n",
    "                if (nextInterface && nextInterface->GetStart()) {\n                    endParent = vrv_cast<Measure *>(nextInterface->GetStart()->GetFirstAncestor(MEASURE));\n                }\n",
);

/// A tremolo of two notes and a group of grace notes have no place of their own: what starts or ends on
/// one does on its first note or chord, or its last.
const START_OF_GROUP: (&str, &str) = (
    "    m_start = start;\n",
    r"    if (start) start = StartOfNamed(start);
    if (start && start->IsAnyOf(std::array{ FTREM, GRACEGRP })) {
        ClassIdsComparison notes({ NOTE, CHORD });
        start = dynamic_cast<LayerElement *>(start->FindDescendantByComparison(&notes));
    }
    m_start = start;
",
);

/// A tempo that names a beam or a tuplet was not drawn: Verovio looks for neither, only for what they hold
/// (#346). It is drawn over what that one starts with.
const NAMED_BY_TEMPO: (&str, &str) = (
    "    if (layerElement->IsAnyOf(std::array{ ARTIC, BEAM, FLAG, REFRAIN, TUPLET, STEM, VERSE })) {\n        return FUNCTOR_CONTINUE;\n    }\n\n    ListOfSpanningInterOwnerPairs::iterator iter = m_timeSpanningInterfaces.begin();\n",
    r"    if (layerElement->IsAnyOf(std::array{ BEAM, TUPLET })) {
        for (const auto &[interface, owner] : m_timeSpanningInterfaces) {
            if (!owner->Is(TEMPO)) continue;
            // Its place is one of its own measure.
            if (owner->GetFirstAncestor(MEASURE) != layerElement->GetFirstAncestor(MEASURE)) continue;
            interface->SetStartOnly(layerElement);
        }
    }
    if (layerElement->IsAnyOf(std::array{ ARTIC, BEAM, FLAG, REFRAIN, TUPLET, STEM, VERSE })) {
        return FUNCTOR_CONTINUE;
    }

    ListOfSpanningInterOwnerPairs::iterator iter = m_timeSpanningInterfaces.begin();
",
);

const PLACES_FROM_NONE: (&str, &str) = (
    "PrepareTimeSpanningFunctor::PrepareTimeSpanningFunctor() : Functor(), CollectAndProcess()\n{\n",
    "PrepareTimeSpanningFunctor::PrepareTimeSpanningFunctor() : Functor(), CollectAndProcess()\n{\n    void ForgetPlaces();\n    ForgetPlaces();\n",
);

/// One that stands for another holds nothing: it is given a place in its measure, as a tempo said by its
/// beat is, whose time is known later (`PLACE_TIMED`). What it is placed at until then is no beat a score
/// has.
const START_OF_NAMED: (&str, &str) = (
    "namespace vrv {\n",
    r#"#include "timestamp.h"

namespace vrv {

static LayerElement *StartOfNamed(LayerElement *group)
{
    ClassIdsComparison held({ NOTE, CHORD, REST, SPACE, BEAM, FTREM, TUPLET });
    while (group->IsAnyOf(std::array{ BEAM, TUPLET })) {
        LayerElement *first = dynamic_cast<LayerElement *>(group->FindDescendantByComparison(&held));
        Measure *measure = dynamic_cast<Measure *>(group->GetFirstAncestor(MEASURE));
        if (!first && measure) {
            TimestampAttr *place = new TimestampAttr();
            place->SetDrawingPos(1000.5);
            measure->m_timestampAligner.AddChild(place);
            void SayPlace(const Object *place, const Object *group);
            SayPlace(place, group);
            return place;
        }
        if (!first) return NULL;
        group = first;
    }
    return group;
}
"#,
);

const PLACE_TIMED: (&str, &str) = (
    "            m_time = duration;\n",
    "            Fraction TimeOfPlace(const Object *place, const Fraction &own);\n            m_time = TimeOfPlace(layerElement, duration);\n",
);

const END_OF_GROUP: (&str, &str) = (
    "    m_end = end;\n",
    r"    if (end && end->IsAnyOf(std::array{ FTREM, GRACEGRP })) {
        ClassIdsComparison notes({ NOTE, CHORD });
        end = dynamic_cast<LayerElement *>(end->FindDescendantByComparison(&notes, UNLIMITED_DEPTH, BACKWARD));
    }
    m_end = end;
",
);

/// A beam over a list of elements (`beamSpan`) takes any: those with no duration are left out, and the
/// notes of a tablature, which have no stem.
const BEAM_OF_NO_DURATION: (&str, &str) = (
    "void BeamDrawingInterface::InitCoords(const ListOfObjects &childList, Staff *staff, data_BEAMPLACE place)\n{\n",
    r"void BeamDrawingInterface::InitCoords(const ListOfObjects &all, Staff *staff, data_BEAMPLACE place)
{
    ListOfObjects childList;
    for (Object *one : all) {
        if (!dynamic_cast<LayerElement *>(one) || !one->GetDurationInterface()) continue;
        if (one->Is(NOTE) && vrv_cast<Note *>(one)->IsTabGrpNote()) continue;
        childList.push_back(one);
    }
",
);

/// None may be left: the beam is of no measure then, and is not drawn.
const BEAM_OF_NOTHING: (&str, &str) = (
    "    BeamSpanSegment *firstSegment = beamSpan->GetSegment(0);\n",
    "    if (beamSpan->m_beamElementCoords.empty()) return FUNCTOR_CONTINUE;\n    BeamSpanSegment *firstSegment = beamSpan->GetSegment(0);\n",
);

/// A rehearsal mark placed on what is not there starts nowhere.
const MARK_OF_NO_START: (&str, &str) = (
    "        const bool hasRehearsal = reh\n",
    "        const bool hasRehearsal = reh && reh->GetStart()\n",
);

/// An octave line on a staff with no voice moves no note.
const LINE_OF_NO_LAYER: (&str, &str) = (
    "    assert(layer);\n",
    "    if (!layer) return FUNCTOR_CONTINUE;\n",
);

/// An ossia that is hidden, or that is of no staff, is given no definition.
const OSSIA_OF_NO_DEFINITION: (&str, &str) = (
    "    assert(drawingStaffDef);\n\n    m_notationType = (drawingStaffDef->HasNotationtype())",
    "    m_notationType = (drawingStaffDef && drawingStaffDef->HasNotationtype())",
);

/// What stands for a beam or a tuplet played it again, at its own time in the measure: a beam two
/// voices share sounded twice at once, each key struck twice (#153). It is heard once at a time, where
/// it is written and wherever it is stood for, each time at that one's own time (#300). Two staves that
/// share one are played by the same keys: once too. One that an ossia writes, or a reading left aside
/// ([`LINK_TO_THE_END`]), is not heard where it is written, only where it is stood for (#219).
const HEARD_ALREADY: (&str, &str) = (
    "namespace vrv {\n",
    r#"#include <limits>

namespace vrv {

using HeardIn = std::set<std::tuple<const Object *, const Object *, double>>;
static thread_local HeardIn t_heard, t_timed;
static thread_local const Measure *t_heardIn = NULL, *t_timedIn = NULL;

// Whether it is in what is neither drawn nor played: a reading left aside, a hidden staff.
static bool IsAside(const Object *what)
{
    for (; what; what = what->GetParent()) {
        const VisibilityDrawingInterface *drawn = what->GetVisibilityDrawingInterface();
        if (drawn && drawn->IsHidden()) return true;
    }
    return false;
}

// When a note or a rest is played, and how long it is tied on: less than none when it is tied to one before.
struct TimePlayed {
    Fraction on;
    Fraction off;
    double realOn;
    double realOff;
    Fraction tied;
};
// A beam as it is stood for: when it starts, and its notes and rests.
struct StoodFor {
    Fraction start;
    std::vector<TimePlayed> times;
};
// What stands for a beam, last, after what stands for the one it is in, if any does, and so on: a beam is
// stood for at as many times as there are ways to it.
using Standing = std::vector<const LayerElement *>;
static thread_local std::map<Standing, StoodFor> t_stoodFor;
// What is being placed or played in the place of a beam.
static thread_local Standing t_standing;
// When each beam starts, where it is written.
static thread_local std::map<const Object *, Fraction> t_starts;
// When each beam held by one that is stood for starts there, by the way to it.
static thread_local std::map<Standing, Fraction> t_startsWithin;
// The note each note is tied to.
static thread_local std::map<const DurationInterface *, const DurationInterface *> t_ties;
// The times the notes of a beam that is stood for have: once all are placed, then once some were moved a
// little (a grace note, an arpeggio). Then how late some are for the grace notes written before the beam.
struct TimesHeld {
    std::vector<TimePlayed> placed;
    std::vector<TimePlayed> moved;
    std::map<const DurationInterface *, TimePlayed> late;
};
static thread_local std::map<const Object *, TimesHeld> t_held;
static thread_local bool t_allMoved = false;

static bool IsGroup(const Object *what)
{
    return what && what->IsAnyOf(std::array{ BEAM, FTREM, TUPLET });
}

static std::vector<DurationInterface *> TimedIn(const Object *what)
{
    ListOfObjects found;
    ClassIdsComparison timed({ NOTE, REST });
    const_cast<Object *>(what)->FindAllDescendantsByComparison(&found, &timed);
    std::vector<DurationInterface *> all;
    for (Object *one : found) all.push_back(one->GetDurationInterface());
    return all;
}

static std::vector<TimePlayed> TimesOf(const std::vector<DurationInterface *> &timed)
{
    std::vector<TimePlayed> times;
    for (const DurationInterface *one : timed) {
        times.push_back({ one->GetScoreTimeOnset(), one->GetScoreTimeOffset(),
            one->GetRealTimeOnsetMilliseconds() / 1000.0, one->GetRealTimeOffsetMilliseconds() / 1000.0,
            one->GetScoreTimeTiedDuration() });
    }
    return times;
}

static void SetTimes(const std::vector<DurationInterface *> &timed, const std::vector<TimePlayed> &times)
{
    for (size_t i = 0; i < std::min(timed.size(), times.size()); ++i) {
        timed[i]->SetScoreTimeOnset(times[i].on);
        timed[i]->SetScoreTimeOffset(times[i].off);
        timed[i]->SetRealTimeOnsetSeconds(times[i].realOn);
        timed[i]->SetRealTimeOffsetSeconds(times[i].realOff);
        timed[i]->SetScoreTimeTiedDuration(times[i].tied);
    }
}

// A tie between a note of a beam and one before it or after it is of the notes written there, not of what
// stands for the beam: one is struck there, the other is let go at its end. Those inside the beam stay.
static void TieWithin(const std::vector<DurationInterface *> &timed, const std::vector<TimePlayed> &own,
    std::vector<TimePlayed> &times)
{
    const size_t count = std::min({ timed.size(), own.size(), times.size() });
    std::map<const DurationInterface *, size_t> places;
    for (size_t i = 0; i < count; ++i) places[timed[i]] = i;
    std::vector<Fraction> tied(count, Fraction(0));
    std::vector<bool> goesOut(count, false);
    std::vector<bool> isHeld(count, false);
    for (size_t i = count; i-- > 0;) {
        const auto tie = t_ties.find(timed[i]);
        if (tie == t_ties.end()) continue;
        const auto next = places.find(tie->second);
        goesOut[i] = (next == places.end());
        if (goesOut[i] || (next->second <= i)) continue;
        const size_t to = next->second;
        tied[i] = own[to].off - own[to].on + tied[to];
        goesOut[i] = goesOut[to];
        isHeld[to] = true;
    }
    for (size_t i = 0; i < count; ++i) {
        if (!isHeld[i] && (goesOut[i] || (times[i].tied < 0))) times[i].tied = tied[i];
    }
}

// Where the notes of a beam are placed. A grace note is given its end later, but in a beam left aside: it is
// as far from its start wherever the beam is stood for.
static std::vector<TimePlayed> PlacesOf(const Object *what)
{
    const std::vector<DurationInterface *> timed = TimedIn(what);
    std::vector<TimePlayed> times = TimesOf(timed);
    if (IsAside(what)) return times;
    for (size_t i = 0; i < timed.size(); ++i) {
        const Note *note = dynamic_cast<const Note *>(timed[i]);
        if (!note || !note->IsGraceNote()) continue;
        times[i].off = times[i].on;
        times[i].realOff = times[i].realOn;
    }
    return times;
}

// All are placed: keeps where the notes of the beams that are stood for are, before some are moved.
static void HoldPlaces()
{
    t_held.clear();
    t_allMoved = false;
    for (const auto &[standing, stood] : t_stoodFor) {
        const Object *what = standing.back()->GetSameasLink();
        if (!t_held.contains(what)) t_held[what].placed = PlacesOf(what);
    }
}

static bool IsWithin(const Object *one, const Object *what)
{
    while (one && (one != what)) one = one->GetParent();
    return one != NULL;
}

// A note was moved for the grace notes before it, each of this length: says how late it is, with the grace
// notes of its own beam, for those that are written before the beam.
template <class Graces>
static void KeepLate(Note *note, const Graces &graces, const Fraction &length, double tempo)
{
    for (const Object *what = note->GetParent(); what; what = what->GetParent()) {
        const auto held = t_held.find(what);
        if (held == t_held.end()) continue;
        int before = 0;
        for (const auto &grace : graces) {
            if (!grace.notes.empty() && !IsWithin(grace.notes.front(), what)) ++before;
        }
        if (!before) continue;
        const Fraction late = length * before;
        const double realLate = late.ToDouble() * 60.0 / tempo;
        std::map<const DurationInterface *, TimePlayed> &all = held->second.late;
        for (const auto &grace : graces) {
            for (const Note *one : grace.notes) all[one] = { late, late, realLate, realLate, Fraction(0) };
        }
        // Its end is where it was.
        const TimePlayed onset = { late, Fraction(0), realLate, 0.0, Fraction(0) };
        all[note] = onset;
        if (Chord *chord = note->IsChordTone()) {
            for (Object *one : chord->FindAllDescendantsByType(NOTE)) all[vrv_cast<Note *>(one)] = onset;
        }
    }
}

// The grace notes a beam starts with are before its first beat: on the first one of a measure there is
// nothing before, and what is struck there comes after them, as Verovio has it.
static void StartWithin(std::vector<TimePlayed> &times)
{
    Fraction first = 0;
    double realFirst = 0.0;
    for (const TimePlayed &one : times) {
        first = std::min(first, one.on);
        realFirst = std::min(realFirst, one.realOn);
    }
    if (first == 0) return;
    const Fraction late = Fraction(0) - first;
    for (TimePlayed &one : times) {
        if (one.on < late) one.on = one.on + late;
        if (one.off < late) one.off = one.off + late;
        if (one.realOn < -realFirst) one.realOn -= realFirst;
        if (one.realOff < -realFirst) one.realOff -= realFirst;
    }
}

// The times of a beam, while it is played for what stands for it: where that one is, its notes moved as
// they are where they were placed.
class StandingFor {
public:
    StandingFor(const LayerElement *standing, const Object *what)
    {
        if (!t_allMoved) {
            // The first of all: none is played at the time of another yet.
            for (auto &[held, times] : t_held) times.moved = TimesOf(TimedIn(held));
            t_allMoved = true;
        }
        t_standing.push_back(standing);
        const auto its = t_stoodFor.find(t_standing);
        const auto held = t_held.find(what);
        if ((its == t_stoodFor.end()) || (held == t_held.end())) return;
        const std::vector<TimePlayed> &own = its->second.times;
        const std::vector<TimePlayed> &placed = held->second.placed;
        m_timed = TimedIn(what);
        m_before = TimesOf(m_timed);
        std::vector<TimePlayed> times = held->second.moved;
        for (size_t i = 0; i < std::min({ times.size(), placed.size(), own.size() }); ++i) {
            times[i].on = times[i].on - placed[i].on + own[i].on;
            times[i].off = times[i].off - placed[i].off + own[i].off;
            times[i].realOn += own[i].realOn - placed[i].realOn;
            times[i].realOff += own[i].realOff - placed[i].realOff;
            const auto late = held->second.late.find(m_timed[i]);
            if (late == held->second.late.end()) continue;
            times[i].on = times[i].on - late->second.on;
            times[i].off = times[i].off - late->second.off;
            times[i].realOn -= late->second.realOn;
            times[i].realOff -= late->second.realOff;
        }
        TieWithin(m_timed, own, times);
        StartWithin(times);
        SetTimes(m_timed, times);
    }
    ~StandingFor()
    {
        SetTimes(m_timed, m_before);
        t_standing.pop_back();
    }
    StandingFor(const StandingFor &) = delete;
    StandingFor &operator=(const StandingFor &) = delete;

private:
    std::vector<DurationInterface *> m_timed;
    std::vector<TimePlayed> m_before;
};

static bool IsHeard(HeardIn &heard, const Measure *measure, const LayerElement *standing, const Object *what)
{
    Standing way = t_standing;
    way.push_back(standing);
    const auto stood = t_stoodFor.find(way);
    const bool isTimed = (stood != t_stoodFor.end());
    // What an ossia writes is not played, unlike the staff it is written over, which it holds too.
    const Staff *staff = dynamic_cast<const Staff *>(what->GetFirstAncestor(STAFF));
    const bool plays = (!staff || !staff->IsOssia()) && !IsAside(what);
    if (plays && measure && (what->GetFirstAncestor(MEASURE) == measure)) {
        const auto start = t_starts.find(what);
        if (!isTimed || (start == t_starts.end()) || (start->second == stood->second.start)) return true;
    }
    const double time = isTimed ? stood->second.start.ToDouble() : 0.0;
    return !heard.insert({ measure, what, time }).second;
}

// Whether a beam held by the one being played for what stands for it is heard at this time already: it may
// be stood for by itself too.
static bool IsHeardWithin(HeardIn &heard, const Measure *measure, const LayerElement *element)
{
    if (t_standing.empty() || !IsGroup(element) || element->HasSameasLink()) return false;
    if (element == t_standing.back()->GetSameasLink()) return false;
    Standing way = t_standing;
    way.push_back(element);
    const auto start = t_startsWithin.find(way);
    if (start == t_startsWithin.end()) return false;
    return !heard.insert({ measure, element, start->second.ToDouble() }).second;
}

// The tempi said in each measure, with their place in it, in quarter notes: as they are read, then in the
// order they are played in once it is read whole ([`EndTempi`]). The one it starts with is the first, but
// in a piece that has said none yet.
struct TempoSaid {
    double place;
    double tempo;
};
static thread_local std::map<const Measure *, std::vector<TempoSaid>> t_tempi;
static thread_local const Measure *t_adjusted = NULL;
static thread_local bool t_tempoSaid = false;
// The place of each tempo, by its name: `engraver.rs` asks for those written on something.
static thread_local std::map<std::string, double> t_tempoPlaces;
// Less than half a tick is the rounding of a place.
static constexpr double PLACE_ROUNDED = 1.0 / 240;

// A tempo is played as the millionths of a second of its quarter note, which a MIDI file writes on 24
// bits: a slower one was played at another tempo, and the fastest in no time.
static double Playable(double bpm)
{
    const double quarter = 60.0 / bpm * 1000000.0 + 0.5;
    if (!((quarter >= 1.0) && (quarter < 16777216.0))) {
        throw std::runtime_error("a tempo of it is too slow or too fast to be played");
    }
    return bpm;
}

// Whether a piece says a tempo before its measures. 120 is one, and what one that says none is played at.
void SayFirstTempo(bool said)
{
    t_tempoSaid = said;
}

// When each beam or tuplet starts in its measure, what stands for another too: nothing else says it.
static thread_local std::map<const Object *, Fraction> t_groupTimes;

void SayGroupTime(const Object *group, const Fraction &time)
{
    t_groupTimes[group] = time;
}

// The place in its measure of what a tempo names, for one that stands for another: it has none by itself.
static thread_local std::map<const Object *, const Object *> t_places;

void ForgetPlaces()
{
    t_places.clear();
}

void SayPlace(const Object *place, const Object *group)
{
    t_places[place] = group;
}

// The time of a place, once the voices of its measure are read: its own, when it is of no such thing.
Fraction TimeOfPlace(const Object *place, const Fraction &own)
{
    const auto group = t_places.find(place);
    if (group == t_places.end()) return own;
    const auto time = t_groupTimes.find(group->second);
    return (time != t_groupTimes.end()) ? time->second : own;
}

// Not a number for one that is not played: that of a reading left aside.
double PlaceOfTempo(const std::string &id)
{
    const auto place = t_tempoPlaces.find(id);
    return (place != t_tempoPlaces.end()) ? place->second : std::numeric_limits<double>::quiet_NaN();
}

static void KeepTempo(const Tempo *tempo, double bpm)
{
    Playable(bpm);
    t_tempoSaid = true;
    const Object *measure = tempo->GetFirstAncestor(MEASURE);
    if (!measure) return;
    double place = 0.0;
    const LayerElement *start = tempo->GetStart();
    if (start && start->GetAlignment()
        && (start->Is(TIMESTAMP_ATTR) || (start->GetFirstAncestor(MEASURE) == measure))) {
        place = (start->GetAlignment()->GetTime() * SCORE_TIME_UNIT).ToDouble();
    }
    // Of a beam or a tuplet, it has what that one starts with (`NAMED_BY_TEMPO`): it is played from its time.
    const std::string startID = tempo->HasStartid() ? ExtractIDFragment(tempo->GetStartid()) : "";
    if (!startID.empty() && (!start || !start->GetAlignment() || (start->GetID() != startID))) {
        const Object *named = measure->FindDescendantByID(startID);
        const auto time = t_groupTimes.find(named);
        if (IsGroup(named) && !IsAside(named) && (time != t_groupTimes.end())) {
            place = (time->second * SCORE_TIME_UNIT).ToDouble();
        }
    }
    t_tempoPlaces[tempo->GetID()] = place;
    t_tempi[vrv_cast<const Measure *>(measure)].push_back({ place, bpm });
}

// A measure is read, and lasts so many quarter notes: puts its tempi in the order they are played in, the
// last written of those at one place last, as `engraver.rs` does, and says the one the next measure starts
// with. The one it started with goes when its first beat has another: it is not heard.
static double EndTempi(const Measure *measure, double lasts, double tempo)
{
    const auto said = t_tempi.find(measure);
    if ((said == t_tempi.end()) || said->second.empty()) return Playable(tempo);
    std::vector<TempoSaid> &tempi = said->second;
    for (TempoSaid &one : tempi) one.place = std::max(std::min(one.place, lasts), 0.0);
    std::stable_sort(tempi.begin(), tempi.end(),
        [](const TempoSaid &one, const TempoSaid &other) { return one.place < other.place; });
    const auto later = std::find_if(
        tempi.begin() + 1, tempi.end(), [](const TempoSaid &one) { return one.place > PLACE_ROUNDED; });
    tempi.erase(tempi.begin(), later - 1);
    Playable(tempi.front().tempo);
    return tempi.back().tempo;
}

// The tempo at a time of the measure being adjusted, or just before it; its last one if none is known.
static int TempoAt(const Fraction &time, bool justBefore, double last)
{
    const auto said = t_tempi.find(t_adjusted);
    if ((said == t_tempi.end()) || said->second.empty()) return (int)last;
    const double at = time.ToDouble() + (justBefore ? -PLACE_ROUNDED : PLACE_ROUNDED);
    const auto after = [](double at, const TempoSaid &one) { return at < one.place; };
    const auto next = std::upper_bound(said->second.begin(), said->second.end(), std::max(at, PLACE_ROUNDED), after);
    return (int)((next == said->second.begin()) ? next->tempo : std::prev(next)->tempo);
}
"#,
);

const HEARD_FROM: (&str, &str) = (
    "    // Here we need to update the m_totalTime from the starting time of the measure.\n",
    "    t_heardIn = measure;\n    // Here we need to update the m_totalTime from the starting time of the measure.\n",
);

const HEARD_ONCE: (&str, &str) = (
    r"    this->HandleOctave(layerElement);

    // Only resolve simple sameas links to avoid infinite recursion
    const LayerElement *sameas = dynamic_cast<const LayerElement *>(layerElement->GetSameasLink());
    if (sameas && !sameas->HasSameasLink()) {
",
    r"    this->HandleOctave(layerElement);

    // Only resolve simple sameas links to avoid infinite recursion
    const LayerElement *sameas = dynamic_cast<const LayerElement *>(layerElement->GetSameasLink());
    const bool isHeard
        = sameas && !sameas->HasSameasLink() && IsHeard(t_heard, t_heardIn, layerElement, sameas);
    const bool isHeardWithin = !sameas && IsHeardWithin(t_heard, t_heardIn, layerElement);
    if (isHeard || isHeardWithin) Share(layerElement, m_totalTime, m_midiBuilder.GetTPQ());
    if (isHeardWithin) return FUNCTOR_SIBLINGS;
    if (sameas && !sameas->HasSameasLink() && !isHeard) {
        const StandingFor its(layerElement, sameas);
",
);

/// A tremolo that stands for another was silent, though the timemap had its notes.
const TREMOLO_STOOD_FOR: (&str, &str) = (
    "    this->HandleOctave(fTrem);\n",
    "    if (this->VisitLayerElement(fTrem) == FUNCTOR_SIBLINGS) return FUNCTOR_SIBLINGS;\n",
);

const TIMED_FROM_NONE: (&str, &str) = (
    "    m_timemap = timemap;\n",
    "    m_timemap = timemap;\n    t_timed.clear();\n",
);

const TIMED_FROM: (&str, &str) = (
    "    m_currentScoreTime = measure->GetScoreTimeOnset();\n",
    "    t_timedIn = measure;\n    m_currentScoreTime = measure->GetScoreTimeOnset();\n",
);

const TIMED_ONCE: (&str, &str) = (
    r"    if (layerElement->IsScoreDefElement()) return FUNCTOR_SIBLINGS;

    // Only resolve simple sameas links to avoid infinite recursion
    const LayerElement *sameas = dynamic_cast<const LayerElement *>(layerElement->GetSameasLink());
    if (sameas && !sameas->HasSameasLink()) {
",
    r"    if (layerElement->IsScoreDefElement()) return FUNCTOR_SIBLINGS;

    // Only resolve simple sameas links to avoid infinite recursion
    const LayerElement *sameas = dynamic_cast<const LayerElement *>(layerElement->GetSameasLink());
    if (!sameas && IsHeardWithin(t_timed, t_timedIn, layerElement)) return FUNCTOR_SIBLINGS;
    if (sameas && !sameas->HasSameasLink() && !IsHeard(t_timed, t_timedIn, layerElement, sameas)) {
        const StandingFor its(layerElement, sameas);
",
);

const PLACED_FROM_NONE: (&str, &str) = (
    "InitOnsetOffsetFunctor::InitOnsetOffsetFunctor(Doc *doc) : DocFunctor(doc)\n{\n",
    "// How long each slash is, as is the beat it plays again.\nstatic thread_local std::map<const Object *, Fraction> t_beats;\n\nInitOnsetOffsetFunctor::InitOnsetOffsetFunctor(Doc *doc) : DocFunctor(doc)\n{\n    t_stoodFor.clear();\n    t_standing.clear();\n    t_starts.clear();\n    t_startsWithin.clear();\n    t_beats.clear();\n",
);

/// The notes of a beam are placed where it is written, and only there: they are wherever it is stood for
/// too, which is kept (#300), and have their own times back. Those of a reading left aside are given none
/// of their own: they keep the last. Its grace notes are not moved before their note, as others are later:
/// they are struck with it, and let go as soon as others.
const PLACED_WHERE_STOOD_FOR: (&str, &str) = (
    "    else if (layerElement->IsAnyOf(std::array{ BEAM, LIGATURE, FTREM, TUPLET }) && layerElement->HasSameasLink()) {\n",
    r"    else if (IsGroup(layerElement) && !layerElement->HasSameasLink()) {
        if (t_standing.empty()) {
            t_starts[layerElement] = m_currentScoreTime;
        }
        else {
            Standing way = t_standing;
            way.push_back(layerElement);
            t_startsWithin[way] = m_currentScoreTime;
        }
    }
    else if (IsGroup(layerElement) && IsGroup(layerElement->GetSameasLink())) {
        Object *what = layerElement->GetSameasLink();
        const bool isAside = IsAside(what);
        const std::vector<DurationInterface *> timed = TimedIn(what);
        const std::vector<TimePlayed> before = TimesOf(timed);
        const Fraction start = m_currentScoreTime;
        const double realStart = m_currentRealTimeSeconds;
        const AlignMeterParams params = m_meterParams;
        t_standing.push_back(layerElement);
        what->Process(*this);
        if (isAside) {
            const Fraction length = UNACC_GRACENOTE_FRACTION * (int)m_currentTempo;
            for (Object *one : what->FindAllDescendantsByType(NOTE)) {
                Note *note = vrv_cast<Note *>(one);
                if (!note->IsGraceNote()) continue;
                const Fraction stopTime = note->GetScoreTimeOnset() + length;
                note->SetScoreTimeOffset(stopTime);
                note->SetRealTimeOffsetSeconds(stopTime.ToDouble() * 60.0 / m_currentTempo);
            }
        }
        t_stoodFor[t_standing] = { start, PlacesOf(what) };
        t_standing.pop_back();
        if (!isAside) {
            SetTimes(timed, before);
            m_meterParams = params;
            incrementScoreTime
                = layerElement->GetSameAsContentAlignmentDuration(m_meterParams, true, m_notationType) * SCORE_TIME_UNIT;
            m_currentScoreTime = start + incrementScoreTime;
            m_currentRealTimeSeconds = realStart + incrementScoreTime.ToDouble() * 60.0 / m_currentTempo;
        }
    }
    else if (layerElement->IsAnyOf(std::array{ BEAM, LIGATURE, FTREM, TUPLET }) && layerElement->HasSameasLink()) {
",
);

/// A tie and the grace notes before a beam are of the place it is written at: what stands for it had them
/// too, its first note silent or late, its last one held (#346).
const TIES_FROM_NONE: (&str, &str) = (
    "InitTimemapTiesFunctor::InitTimemapTiesFunctor() : Functor() {}\n",
    "InitTimemapTiesFunctor::InitTimemapTiesFunctor() : Functor()\n{\n    t_ties.clear();\n}\n",
);

const TIE_KEPT: (&str, &str) = (
    "    note2->SetScoreTimeTiedDuration(-1);\n",
    "    note2->SetScoreTimeTiedDuration(-1);\n    if (!t_stoodFor.empty()) t_ties[note1] = note2;\n",
);

const LATE_KEPT: (&str, &str) = (
    "    for (const auto &grace : m_graces) {\n        const Fraction stopTime = startTime + graceNoteDur;\n",
    "    if (refNote->GetScoreTimeOnset() != beat) KeepLate(refNote, m_graces, graceNoteDur, m_currentTempo);\n    for (const auto &grace : m_graces) {\n        const Fraction stopTime = startTime + graceNoteDur;\n",
);

/// An octave line is over what stands for a beam when it is over its place, wherever the beam is written:
/// its notes, at their own places, started and ended lines there, and moved what follows it too (#346). It
/// is under the line, or not, as a whole.
const LINE_OVER: (&str, &str) = (
    "    if (!layerElement->GetAlignment()) return;\n",
    r"    if (!t_standing.empty()) return;
    const auto stands
        = layerElement->HasSameasLink() ? t_stoodFor.find(Standing(1, layerElement)) : t_stoodFor.end();
    const bool isStanding = (stands != t_stoodFor.end());
    if (!isStanding && !layerElement->GetAlignment()) return;
",
);

const LINE_FROM: (&str, &str) = (
    "    const auto isBefore = [](const LayerElement *element, const LayerElement *other) {\n",
    r"    const auto isBefore = [&](const LayerElement *element, const LayerElement *other) {
        if (isStanding) {
            const Object *measure = element->GetFirstAncestor(MEASURE);
            const Object *otherMeasure = other->GetFirstAncestor(MEASURE);
            if (measure != otherMeasure) return Object::IsPreOrdered(measure, otherMeasure);
            const auto timeOf = [&](const LayerElement *one) {
                return (one == layerElement) ? stands->second.start : one->GetAlignment()->GetTime() * SCORE_TIME_UNIT;
            };
            const Fraction time = timeOf(element);
            const Fraction otherTime = timeOf(other);
            if (time == otherTime) return element->IsGraceNote() && !other->IsGraceNote();
            return time < otherTime;
        }
",
);

const MOVED_FROM_THERE: (&str, &str) = (
    "InitTimemapAdjustNotesFunctor::InitTimemapAdjustNotesFunctor() : Functor()\n{\n",
    "InitTimemapAdjustNotesFunctor::InitTimemapAdjustNotesFunctor() : Functor()\n{\n    HoldPlaces();\n",
);

/// A grace note, and the time between two notes of an arpeggio, are as long at any tempo, some 29 ms:
/// so much of a beat, by the last tempo of the measure. When the tempo changes inside it, which Gamme
/// plays from where it is written (`engraver.rs`), they were too long or too short (#160). It is by the
/// tempo they are played at.
const TEMPI_FROM_NONE: (&str, &str) = (
    "InitMaxMeasureDurationFunctor::InitMaxMeasureDurationFunctor() : Functor()\n{\n",
    "InitMaxMeasureDurationFunctor::InitMaxMeasureDurationFunctor() : Functor()\n{\n    t_tempi.clear();\n    t_tempoPlaces.clear();\n    t_tempoSaid = false;\n    t_adjusted = NULL;\n",
);

/// The first tempo of a piece may be given after its first beat, and is its tempo before too: unless the
/// piece said one before its measures, 120 even, which was taken for none (#219).
const TEMPO_BEFORE: (&str, &str) = (
    "    measure->ClearScoreTimeOnset();\n",
    r"    if ((m_currentScoreTime > 0) || t_tempoSaid) t_tempi[measure].push_back({ 0.0, this->GetAdjustedTempo() });
    measure->ClearScoreTimeOnset();
",
);

const TEMPO_DEFINED: (&str, &str) = (
    "    if (scoreDef->HasMidiBpm()) {\n        m_currentTempo = scoreDef->GetMidiBpm();\n",
    "    if (scoreDef->HasMidiBpm() || scoreDef->HasMm()) t_tempoSaid = true;\n    if (scoreDef->HasMidiBpm()) {\n        m_currentTempo = scoreDef->GetMidiBpm();\n",
);

/// The score's own definition is looked at before its measures.
const FIRST_TEMPO_SAID: (&str, &str) = (
    "    initMaxMeasureDuration.SetCurrentTempo(tempo);\n",
    "    initMaxMeasureDuration.SetCurrentTempo(tempo);\n    void SayFirstTempo(bool said);\n    SayFirstTempo(scoreDef->HasMidiBpm() || scoreDef->HasMm());\n",
);

const TEMPO_SAID: (&str, &str) = (
    r"    if (tempo->HasMidiBpm()) {
        m_currentTempo = tempo->GetMidiBpm();
    }
    else if (tempo->HasMm()) {
        m_currentTempo = Tempo::CalcTempo(tempo);
    }
",
    r"    if (tempo->HasMidiBpm()) {
        m_currentTempo = tempo->GetMidiBpm();
    }
    else if (tempo->HasMm()) {
        m_currentTempo = Tempo::CalcTempo(tempo);
    }
    if (tempo->HasMidiBpm() || tempo->HasMm()) KeepTempo(tempo, this->GetAdjustedTempo());
",
);

const TEMPI_OF_MEASURE: (&str, &str) = (
    "    // Update the current tempo\n",
    "    t_adjusted = measure;\n    // Update the current tempo\n",
);

/// The tempo each measure is played at, wherever it is said (#234): the last one played in it, which the
/// next measure starts with, was the last one written (#219).
const TEMPO_OF_MEASURE: (&str, &str) = (
    "    const double tempo = this->GetAdjustedTempo();\n    measure->SetCurrentTempo(tempo);\n",
    r"    const Fraction lasts = measure->m_measureAligner.GetRightAlignment()->GetTime() * m_multiRestFactor * SCORE_TIME_UNIT;
    const double tempo = EndTempi(measure, lasts.ToDouble(), this->GetAdjustedTempo());
    m_currentTempo = tempo / m_tempoAdjustment;
    measure->SetCurrentTempo(tempo);
",
);

const ARPEGGIO_TEMPO: (&str, &str) = (
    "    const Fraction increment = UNACC_GRACENOTE_FRACTION * (int)m_currentTempo;\n",
    "    const Fraction increment = UNACC_GRACENOTE_FRACTION * TempoAt(startTime, false, m_currentTempo);\n",
);

const AFTER_NOTE_TEMPO: (&str, &str) = (
    "        const Fraction graceNoteDur = UNACC_GRACENOTE_FRACTION * (int)m_currentTempo;\n",
    "        const Fraction graceNoteDur = UNACC_GRACENOTE_FRACTION * TempoAt(startTime, true, m_currentTempo);\n",
);

const LAST_GRACE_TEMPO: (&str, &str) = (
    "        Fraction graceNoteDur = UNACC_GRACENOTE_FRACTION * (int)m_currentTempo;\n",
    "        Fraction graceNoteDur = UNACC_GRACENOTE_FRACTION * TempoAt(startTime, true, m_currentTempo);\n",
);

const GRACE_TEMPO: (&str, &str) = (
    "        graceNoteDur = UNACC_GRACENOTE_FRACTION * (int)m_currentTempo;\n",
    "        graceNoteDur = UNACC_GRACENOTE_FRACTION * TempoAt(startTime, true, m_currentTempo);\n",
);

/// When each note is played is counted in ints, 120 to a quarter note: measures of silence, each as long
/// as one may be, went past them (#183). This many quarter notes last for weeks.
const MEASURES_END: (&str, &str) = (
    "    m_currentScoreTime = m_currentScoreTime + scoreTimeIncrement;\n",
    "    m_currentScoreTime = m_currentScoreTime + scoreTimeIncrement;\n    if (m_currentScoreTime > 10000000) throw std::runtime_error(\"its measures never end\");\n",
);

/// A meter of a group that shows its sign only (`@sym`) was left out of the drawing.
const SIGN_OF_A_GROUP: (&str, &str) = (
    "|| !meterSig->HasCount());",
    "|| !(meterSig->HasCount() || meterSig->HasSym()));",
);

/// A meter that says no unit was drawn over the number that stands for none.
const COUNT_OF_NO_UNIT: (&str, &str) = (
    "meterSig, meterSig->GetUnit(), staff, fontName)",
    "meterSig, meterSig->HasUnit() ? meterSig->GetUnit() : 0, staff, fontName)",
);

/// A hairpin from or to nothing (`@niente`) was divided by its length, which may be none (#189): it is then
/// as high at both ends.
const HAIRPIN_OPENED: (&str, &str) = (
    "startY = unit * endY / (x2 - x1) / 2;",
    "startY = (x2 > x1) ? unit * endY / (x2 - x1) / 2 : endY;",
);

const HAIRPIN_CLOSED: (&str, &str) = (
    "endY = unit * startY / (x2 - x1) / 2;",
    "endY = (x2 > x1) ? unit * startY / (x2 - x1) / 2 : startY;",
);

/// A glissando to a note with an accidental ends before it, then goes on, a step at a time, until it is
/// past it: for ever, when it is nearly flat, whose step up is none, and the accidental is not beside its
/// note, or not placed yet. It takes no more steps than there are to the note.
const SLIDE_TO_A_SIGN: (&str, &str) = (
    r"        if (accid && (accid->GetAccid() != ACCIDENTAL_WRITTEN_NONE)) {
            const int dist = x2 - accid->GetContentLeft() + 0.5 * unit;
            x2 -= dist;
            y2 = note2->GetDrawingY() - dist * tan(angle);
            while (((firstLoc",
    r"        if (accid && (accid->GetAccid() != ACCIDENTAL_WRITTEN_NONE) && accid->HasContentBB()) {
            const int dist = x2 - accid->GetContentLeft() + 0.5 * unit;
            x2 -= dist;
            y2 = note2->GetDrawingY() - std::clamp(dist * tan(angle), -100.0 * unit, 100.0 * unit);
            const double back = dist / std::max(std::abs(cos(angle)), 0.01) - note2->GetDrawingRadius(m_doc) - unit;
            int steps = std::clamp(back / unit, 0.0, 1000.0);
            while ((steps-- > 0) && (((firstLoc",
);

const SLIDE_PAST_A_SIGN: (&str, &str) = (
    "(y2 + 0.5 * unit * sin(angle) < accid->GetContentBottom()))) {\n",
    "(y2 + 0.5 * unit * sin(angle) < accid->GetContentBottom())))) {\n",
);

const DRAWN_WITH: (&str, &str) = (
    "#include <sstream>\n",
    "#include <algorithm>\n#include <cmath>\n#include <sstream>\n",
);

/// A performed duration left empty (`@dur.ges`), in an MEI file older than its version 4, was looked for
/// its last letter.
const DURATION_LEFT_EMPTY: (&str, &str) = (
    "        if (durGes.back() == 'p') {\n",
    "        if (durGes.empty()) {\n        }\n        else if (durGes.back() == 'p') {\n",
);

/// The meters of a group are put together by their units, and one may say none (#153): it is its sign's,
/// or else a quarter, as Verovio takes a meter alone. What they make says both its count and its unit.
const METERS_OF_A_GROUP: [(&str, &str); 5] = [
    (
        "MeterSig *MeterSigGrp::GetSimplifiedMeterSig() const\n{\n",
        r"static int UnitOf(const MeterSig *meterSig)
{
    if (meterSig->HasUnit() && (meterSig->GetUnit() > 0)) return meterSig->GetUnit();
    return meterSig->HasSym() ? meterSig->GetSymImplicitUnit() : 4;
}

MeterSig *MeterSigGrp::GetSimplifiedMeterSig() const
{
",
    ),
    (
        "(double)firstMeterSig->GetTotalCount() / (double)firstMeterSig->GetUnit();",
        "(double)firstMeterSig->GetTotalCount() / (double)UnitOf(firstMeterSig);",
    ),
    (
        "(double)secondMeterSig->GetTotalCount() / (double)secondMeterSig->GetUnit();",
        "(double)secondMeterSig->GetTotalCount() / (double)UnitOf(secondMeterSig);",
    ),
    (
        r"                if (meterSig->GetUnit() > maxUnit) maxUnit = meterSig->GetUnit();
            });

            newMeterSig = vrv_cast<MeterSig *>((*it)->Clone());
            if (newMeterSig->GetUnit() < maxUnit) {
                const int ratio = maxUnit / newMeterSig->GetUnit();
",
        r"                maxUnit = std::max(maxUnit, UnitOf(meterSig));
            });

            newMeterSig = vrv_cast<MeterSig *>((*it)->Clone());
            const int unit = UnitOf(newMeterSig);
            if (!newMeterSig->HasCount()) {
                newMeterSig->SetCount({ { newMeterSig->GetTotalCount() }, MeterCountSign::None });
            }
            newMeterSig->SetUnit(unit);
            if (unit < maxUnit) {
                const int ratio = maxUnit / unit;
",
    ),
    (
        "                const int currentUnit = meterSig->GetUnit();\n",
        "                const int currentUnit = UnitOf(meterSig);\n",
    ),
];

/// What stands for an element that stands for another was read as nothing: Verovio follows one link
/// only, not to go round for ever. Each is made to lead to the last (#153). `piece_file.rs` lets
/// through none that leads back, but Verovio names what it plays again itself: all the links of a score
/// are followed for so long only.
///
/// What an edition leaves aside (another reading, `rdg`) is not looked at either: a beam that stands for
/// one written there was empty, silent, and what follows it early (#160). It is led there too, as is what
/// the reading itself holds that stands for another (#300).
const LINK_TO_THE_END: (&str, &str) = (
    "namespace vrv {\n",
    r#"namespace vrv {

static void LinkToTheEnd(Object *object, int &left)
{
    LinkingInterface *linking = object->GetLinkingInterface();
    if (linking && linking->GetSameasLink()) {
        Object *end = linking->GetSameasLink();
        LinkingInterface *next = end->GetLinkingInterface();
        while (next && next->GetSameasLink()) {
            if (--left < 0) throw std::runtime_error("what stands for another never ends");
            end = next->GetSameasLink();
            next = end->GetLinkingInterface();
        }
        linking->SetSameasLink(end);
    }
    for (Object *child : object->GetChildren()) LinkToTheEnd(child, left);
}

// What stands for another in what is left aside, by the name of the other.
static void FindAside(Object *object, bool isAside, MapOfLinkingInterfaceIDPairs &found)
{
    const VisibilityDrawingInterface *drawn = object->GetVisibilityDrawingInterface();
    isAside = isAside || (drawn && drawn->IsHidden());
    if (isAside && object->IsAnyOf(std::array{ BEAM, FTREM, TUPLET })) {
        LinkingInterface *linking = object->GetLinkingInterface();
        if (linking && linking->HasSameas()) found.insert({ ExtractIDFragment(linking->GetSameas()), linking });
    }
    for (Object *child : object->GetChildren()) FindAside(child, isAside, found);
}

static void LinkAside(Object *object, const MapOfLinkingInterfaceIDPairs &left)
{
    if (object->IsAnyOf(std::array{ BEAM, FTREM, TUPLET })) {
        const auto [first, last] = left.equal_range(object->GetID());
        for (auto one = first; one != last; ++one) {
            const Object *standing = dynamic_cast<const Object *>(one->second);
            if (standing && (standing->GetClassId() == object->GetClassId())) one->second->SetSameasLink(object);
        }
    }
    for (Object *child : object->GetChildren()) LinkAside(child, left);
}
"#,
);

/// Nothing says when a beam or a tuplet starts, which a tempo may name (`KeepTempo`, #300).
const GROUP_TIMED: (&str, &str) = (
    "        Fraction duration = layerElement->GetSameAsContentAlignmentDuration(m_currentParams, true, m_notationType);\n",
    "        void SayGroupTime(const Object *group, const Fraction &time);\n        SayGroupTime(layerElement, m_time);\n        Fraction duration = layerElement->GetSameAsContentAlignmentDuration(m_currentParams, true, m_notationType);\n",
);

/// What stands for a tuplet was as long as the notes right in it, none when a beam holds them: the next
/// measure came early.
const LENGTH_OF_ALL: (&str, &str) = (
    "        // Skip everything that does not have a duration interface and notes in chords\n",
    r"        if (child->IsAnyOf(std::array{ BEAM, FTREM, TUPLET })) {
            const LayerElement *group = vrv_cast<const LayerElement *>(child);
            duration = duration + group->GetContentAlignmentDuration(params, notGraceOnly, notationType)
                + group->GetSameAsContentAlignmentDuration(params, notGraceOnly, notationType);
            continue;
        }
        // Skip everything that does not have a duration interface and notes in chords
",
);

const LINKS_FOLLOWED: (&str, &str) = (
    "    /************ Resolve @plist ************/\n",
    "    MapOfLinkingInterfaceIDPairs sameasLeft = prepareLinking.GetSameasIDPairs();\n    FindAside(root, false, sameasLeft);\n    if (!sameasLeft.empty()) LinkAside(root, sameasLeft);\n    int linksLeft = 1000000;\n    LinkToTheEnd(root, linksLeft);\n\n    /************ Resolve @plist ************/\n",
);

/// Each of [`CORRECTED`] with its corrections, in `out`.
fn corrected(verovio: &Path, out: &Path) -> Vec<PathBuf> {
    let correct = |(file, corrections): (&str, &[(&str, &str)])| {
        let mut source = std::fs::read_to_string(verovio.join(file)).unwrap();
        for (wrote, compiled) in corrections {
            assert_eq!(
                source.matches(wrote).count(),
                1,
                "{file} is no longer the one corrected here: see whether it still needs to be ({wrote})"
            );
            source = source.replace(wrote, compiled);
        }
        let copy = out.join(Path::new(file).file_name().unwrap());
        std::fs::write(&copy, source).unwrap();
        copy
    };
    CORRECTED.map(correct).into()
}
