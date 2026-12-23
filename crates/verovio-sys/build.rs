//! Compiles Verovio (`verovio/`, a git submodule) as its own `cmake/CMakeLists.txt` does, then the
//! bridge to it.
//!
//! `VEROVIO_LIBS`: a folder the compiled Verovio is kept in, and taken from when it is there and of
//! these very sources (`kept.rs`); it is compiled again, and kept in its place, when it is not. CI
//! keeps it from one run to the next. The compiler is not looked at.

mod kept;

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

/// The sources compiled otherwise than Verovio wrote them, each with its corrections:
/// [`corrected`].
const CORRECTED: [(&str, &[(&str, &str)]); 4] = [
    ("src/iomusxmlinput.cpp", &CORRECTIONS),
    ("src/midifunctor.cpp", &TIMING_CORRECTIONS),
    ("src/keysig.cpp", &[KEY_OF_NO_STEP]),
    ("src/tuning.cpp", &[STRING_OF_NONE]),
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

    for path in ["build.rs", "kept.rs", "src", "include", "verovio"] {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn archive(lib: &str) -> String {
    format!("lib{lib}.a")
}

/// What the compiled Verovio is made of: its sources, this file with its corrections, the target and
/// how much is optimized.
fn sources(here: &Path, verovio: &Path) -> String {
    let build = here.join("build.rs");
    let code = ["include", "src", "libmei", "external"].map(|folder| verovio.join(folder));
    let mut files: Vec<&Path> = code.iter().map(PathBuf::as_path).collect();
    files.push(&build);
    let with = ["TARGET", "OPT_LEVEL"].map(|name| std::env::var(name).unwrap());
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
const CORRECTIONS: [(&str, &str); 29] = [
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
    GRACE_TIE,
    STAVES_READ,
    OCTAVE_OF_NO_STAFF,
    BACK_TO_START,
    FRET_TOO_LOW,
    CHORD_OF_NO_NOTE,
    NO_TUNING,
];

/// Its corrections to when Verovio plays each note, as [`CORRECTIONS`].
const TIMING_CORRECTIONS: [(&str, &str); 3] = [HELD_GRACE, GRACE_BEAT, GRACE_HOLD];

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
/// - The order clefs and notes are read in.
const KEPT_ASIDE: (&str, &str) = (
    "void MusicXmlInput::ProcessClefChangeQueue(Section *section)\n{",
    r"namespace {
    struct OctaveChange {
        int staff;
        int time;
        int octaves;
        bool drawn; // whether the note it is drawn from was read
    };
    thread_local std::vector<OctaveChange> t_octaveChanges;
    thread_local std::vector<int> t_octavesBefore;
    thread_local std::map<const Object *, int> t_read;
    thread_local int t_readCount = 0;

    // The octaves the notes of a staff are written below where they sound, at a time of the measure.
    int OctavesAt(int staff, int time)
    {
        int octaves = (staff >= 0 && staff < (int)t_octavesBefore.size()) ? t_octavesBefore[staff] : 0;
        int last = std::numeric_limits<int>::min();
        for (const OctaveChange &change : t_octaveChanges) {
            if (change.staff == staff && change.time <= time && change.time >= last) {
                octaves = change.octaves;
                last = change.time;
            }
        }
        return octaves;
    }

    // A note, or a rest, is read at this time.
    void DrawOctavesFrom(int time)
    {
        for (OctaveChange &change : t_octaveChanges) {
            if (!change.drawn) change.time = std::min(change.time, time);
            change.drawn = true;
        }
    }

    // Whether a line starts or stops on a staff in this measure.
    bool OctavesChange(int staff)
    {
        return std::any_of(t_octaveChanges.begin(), t_octaveChanges.end(),
            [staff](const OctaveChange &change) { return change.staff == staff; });
    }
} // namespace

void MusicXmlInput::ProcessClefChangeQueue(Section *section)
{",
);

const SCORE_START: (&str, &str) = (
    "    pugi::xpath_node scoreMidiBpm = root.select_node(",
    "    t_octaveChanges.clear();\n    t_octavesBefore.clear();\n    t_read.clear();\n    pugi::xpath_node scoreMidiBpm = root.select_node(",
);

const MEASURE_START: (&str, &str) = (
    "    // reset clef changed flag\n",
    "    t_octaveChanges.clear();\n    t_octavesBefore = m_octDis;\n    // reset clef changed flag\n",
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
    "            m_octDis[staffNum] = 0;\n            t_octaveChanges.push_back({ staffNum, m_durTotal, 0, true });",
);

const OCTAVE_START: (&str, &str) = (
    "            m_octaveStack.push_back(octave);",
    "            m_octaveStack.push_back(octave);\n            t_octaveChanges.push_back({ staffNum, m_durTotal, m_octDis[staffNum], false });",
);

const NOTE_READ: (&str, &str) = (
    "    Fraction onset = m_durTotal; // keep note onsets for later\n",
    "    Fraction onset = m_durTotal; // keep note onsets for later\n    DrawOctavesFrom(m_durTotal);\n",
);

/// The octave a note sounds at is said on each note of a staff with a line: Verovio would else move
/// those that sound within what it draws.

const NOTE_OCTAVE: (&str, &str) = (
    r"            if ((m_octDis[notationStaffN] != 0) || (m_octDis[staff->GetN()] != 0)) {
                note->SetOct(octaveNum - m_octDis[notationStaffN]);",
    r"            const int octavesHere = OctavesAt(notationStaffN, m_durTotal);
            if ((octavesHere != 0) || (OctavesAt(staff->GetN(), m_durTotal) != 0) || OctavesChange(staff->GetN())) {
                note->SetOct(octaveNum - octavesHere);",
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

/// The octaves of an octave line were written at the number of its staff, one its part does not have
/// even: past the end of the list. The line is left out.
const OCTAVE_OF_NO_STAFF: (&str, &str) = (
    "    if (xmlShift) {\n        const short int staffNum",
    r"    const int shiftStaff = staffNode ? staffNode.text().as_int() + staffOffset : 1;
    if (xmlShift && (shiftStaff > 0) && (shiftStaff < (int)m_octDis.size())) {
        const short int staffNum",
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
