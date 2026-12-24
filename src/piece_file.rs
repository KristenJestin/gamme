//! Reading what the library imports: MusicXML (`.musicxml`, or `.mxl` compressed) and MEI, which
//! are engraved, and MIDI, which has falling notes only. A file is read for its kind, its title and
//! its composer, and checked to hold notes: what is not a score is refused with a reason that
//! reads after the file's name ("is not a MIDI file: ..."), which the library turns into the
//! sentence the player sees.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read as _};
use std::str::Chars;

use icu_properties::props::{
    DefaultIgnorableCodePoint, EmojiModifier, ExtendedPictographic, GeneralCategory, Ideographic,
    IndicSyllabicCategory, JoinControl, JoiningType, PrependedConcatenationMark, VariationSelector,
};
use icu_properties::{CodePointMapData, CodePointSetData};
use midly::{MetaMessage, MidiMessage, Smf, TrackEventKind};
use roxmltree::{Document, Node, ParsingOptions};
use serde::{Deserialize, Serialize};
use unicode_normalization::char::is_combining_mark;

/// What a piece is made of, which says what Gamme can show of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// MusicXML, plain or compressed: engraved, and falling notes.
    MusicXml,
    /// MEI: engraved, and falling notes.
    Mei,
    /// MIDI: falling notes only, no score.
    Midi,
}

impl Kind {
    /// Its name, for the tests of what was imported.
    #[cfg(test)]
    pub fn label(self) -> &'static str {
        match self {
            Kind::MusicXml => "MusicXML",
            Kind::Mei => "MEI",
            Kind::Midi => "MIDI",
        }
    }

    /// Whether the piece has a score to engrave (MIDI has not).
    pub fn engraved(self) -> bool {
        !matches!(self, Kind::Midi)
    }
}

/// What a file turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub struct Read {
    pub kind: Kind,
    pub title: Option<String>,
    pub composer: Option<String>,
    /// The extension the library keeps the file under: its content decides it, not the name it
    /// came with.
    pub extension: &'static str,
}

/// The most a score may weigh, plain or inflated: an archive that unpacks to more is refused.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// How large a score may be: what it weighs once unpacked, and how many elements, texts and
/// attributes its XML may have. Each of these costs some 70 bytes in memory and as few as 4 in the
/// file, and a few KiB of archive hold a million of them: the weight alone bounds little.
struct Bounds {
    bytes: u64,
    nodes: u32,
}

/// A file the player imports: 4 million nodes are some 100,000 notes, far over any piano piece.
/// With as many attributes, 600 MB in memory at most.
const IMPORTED: Bounds = Bounds {
    bytes: MAX_BYTES,
    nodes: 4_000_000,
};

/// A file nobody vouches for: half of it.
const DOWNLOADED: Bounds = Bounds {
    bytes: 32 * 1024 * 1024,
    nodes: 2_000_000,
};

/// How deep the elements may be nested: what engraves the score goes down them one call inside
/// another. A score has some twenty levels.
const MAX_DEPTH: u16 = 100;

/// The most attributes of one element, and the most namespaces declared in a file: the parser
/// compares the first two by two, and copies the second into each element that declares one more. A
/// score has ten or so of either; an “=” in a comment counts too.
const MAX_ALIKE: usize = 1_000;

/// The most a MIDI file may weigh, as a repository's: its events, two bytes at least, cost 32 in
/// memory. An hour of dense playing is under 1 MiB.
const MAX_MIDI: usize = 8 * 1024 * 1024;

/// The most parts a MIDI file may have, the channels of its tracks that hold notes: the timeline
/// goes through all the notes for each. An orchestra has under a hundred.
const MAX_PARTS: usize = 256;

/// The most notes a MIDI file may strike: over an hour of a dense piece.
const MAX_NOTES: usize = 200_000;

/// The most notes a track of a MIDI file may hold at once: the timeline looks through them at each
/// note that ends. Far over the keys of a piano, for files that leave notes held to their end.
const MAX_HELD: usize = 4_096;

/// The most octave lines (8va, 15ma) a score may have: each may go through all of it.
const MAX_OCTAVES: usize = 1_000;

/// The most characters in a row without a letter, in an attribute or a text of a score: Verovio reads
/// numbers with regular expressions that go one call deeper at each, up to the end of the stack.
const MAX_RUN: usize = 1_000;

/// The most characters kept of a title or a composer, as in a repository's list: they are drawn
/// whole.
const MAX_NAME: usize = 200;

/// The most an archive may weigh: scores pack ten times and more, and each file an archive says it
/// has, 46 bytes at least there, costs hundreds in memory.
const MAX_ARCHIVE: u64 = 16 * 1024 * 1024;

/// The most `META-INF/container.xml` may weigh unpacked: it names a file or two.
const MAX_CONTAINER: u64 = 64 * 1024;

/// The sentence that ends a refusal for a file with no known extension.
const KNOWN: &str = "Gamme reads .mxl, .musicxml, .mei, .mid and .midi files";

/// Reads a file the player imports, given its name (for its extension) and its content, and gives
/// back the bytes to keep: the score itself, out of its archive when it came in one, so that nothing
/// else ever opens that archive. The error says why it is refused, as a phrase that goes after the
/// file's name.
pub fn read_imported(name: &str, bytes: &[u8]) -> Result<(Read, Vec<u8>), String> {
    read_within(name, bytes, &IMPORTED)
}

/// The same for a file nobody vouches for (one a repository gives), within tighter bounds.
pub fn read_untrusted(name: &str, bytes: &[u8]) -> Result<(Read, Vec<u8>), String> {
    read_within(name, bytes, &DOWNLOADED)
}

/// What a file is, for the tests that do not keep it.
#[cfg(test)]
pub fn read(name: &str, bytes: &[u8]) -> Result<Read, String> {
    read_imported(name, bytes).map(|(read, _)| read)
}

fn read_within(name: &str, bytes: &[u8], bounds: &Bounds) -> Result<(Read, Vec<u8>), String> {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    let read = match extension.as_deref() {
        Some("mxl") => return read_compressed(bytes, bounds),
        Some("musicxml" | "xml" | "mei") => read_xml(bytes, bounds)?,
        Some("mid" | "midi") => read_midi(bytes)?,
        Some(other) => return Err(format!("is not a score Gamme reads (.{other}): {KNOWN}")),
        None => return Err(format!("has no extension to tell what it is: {KNOWN}")),
    };
    Ok((read, bytes.to_vec()))
}

/// Whether the elements of a document are nested deeper than `most`.
fn is_deeper(document: &Document, most: u16) -> bool {
    let mut depths: Vec<u16> = Vec::new();
    for node in document.descendants() {
        // A parent comes before its children.
        let depth = node
            .parent()
            .map_or(0, |parent| depths[parent.id().get_usize()] + 1);
        if depth > most {
            return true;
        }
        let at = node.id().get_usize();
        depths.resize(depths.len().max(at + 1), 0);
        depths[at] = depth;
    }
    false
}

/// Whether a text goes on for more than [`MAX_RUN`] characters with no `letter`.
fn runs_on(text: &str, letter: fn(char) -> bool) -> bool {
    text.len() > MAX_RUN && text.split(letter).any(|run| run.chars().count() > MAX_RUN)
}

/// What a document holds that would end or hold up what engraves it, as a refusal.
fn too_much(document: &Document) -> Option<&'static str> {
    let octave = match is(&document.root_element(), "mei") {
        true => "octave",
        false => "octave-shift",
    };
    // What ends one in a MusicXML file is another element.
    let ends = |node: &Node| matches!(node.attribute("type"), Some("stop" | "continue"));
    let octaves = document
        .descendants()
        .filter(|node| is(node, octave) && !ends(node));
    if octaves.count() > MAX_OCTAVES {
        return Some("holds too many octave lines to be a score");
    }
    let endless = document.descendants().any(|node| {
        // Those of the lyrics are read byte by byte, for ASCII's letters only.
        let lyric = node
            .parent()
            .is_some_and(|parent| is(&parent, "text") || is(&parent, "other-play"));
        let letter: fn(char) -> bool = match lyric {
            true => |c| c.is_ascii_alphabetic(),
            false => char::is_alphabetic,
        };
        // Blanks alone are the layout of the file, which no one reads.
        let text = node.text().filter(|text| {
            node.is_text() && text.len() > MAX_RUN && (lyric || !text.trim().is_empty())
        });
        text.is_some_and(|text| runs_on(text, letter))
            || node
                .attributes()
                .any(|attribute| runs_on(attribute.value(), char::is_alphabetic))
    });
    if endless {
        return Some("holds a number or a text too long, as no score has");
    }
    if is(&document.root_element(), "mei") && in_old_notation(document) {
        return Some(
            "is written in mensural notation or neumes: Gamme reads modern notation, in measures",
        );
    }
    let sound = match is(&document.root_element(), "mei") {
        true => mei_makes_sense(document),
        false => musicxml_makes_sense(document),
    };
    if !sound {
        return Some("holds a number or a reference that no score has");
    }
    if !parts_are_read(document) {
        return Some(
            "has a part that never says its clef, its beats or how its notes are counted, and would be left out: export it again from the program it was written with",
        );
    }
    (!parts_go_together(document)).then_some(
        "has parts that do not hold the same measures, and Gamme cannot tell which go together: export it again from the program it was written with, every measure in every part",
    )
}

/// Whether a part says anything of itself. Verovio leaves out one that does not.
fn has_attributes(part: Node) -> bool {
    let mut measures = part.children().filter(|node| is(node, "measure"));
    measures.any(|measure| child(measure, "attributes").is_some())
}

/// Whether each part that has notes is read. A score none of whose parts is has nothing to draw, which
/// Verovio says.
fn parts_are_read(document: &Document) -> bool {
    let root = document.root_element();
    let parts = root.children().filter(|node| is(node, "part"));
    let (read, left_out): (Vec<Node>, Vec<Node>) = parts.partition(|part| has_attributes(*part));
    let sounds = |part: &Node| {
        let mut notes = part.descendants().filter(|node| is(node, "note"));
        notes.any(|note| child(note, "rest").is_none())
    };
    read.is_empty() || !left_out.iter().any(sounds)
}

/// Whether Verovio puts the measures of the parts together as they are played: by their place when a
/// part has as many as the first (`build.rs` of verovio-sys), else by their numbers. Those of a part
/// with an upbeat the other lacks may lead a measure astray: they are to say it all.
fn parts_go_together(document: &Document) -> bool {
    /// A measure's number, and how long it is, in quarter notes.
    type Measure<'a> = (&'a str, f64);
    fn by_number(first: &[Measure], part: &[Measure]) -> bool {
        let places: HashMap<_, _> = first
            .iter()
            .enumerate()
            .map(|(place, (number, _))| (*number, place))
            .collect();
        let numbers: HashSet<_> = part.iter().map(|(number, _)| *number).collect();
        if places.len() < first.len() || numbers.len() < part.len() {
            return false;
        }
        // One that goes on after the end of the first, or that lacks some of its measures.
        let follows = if part.len() > first.len() {
            first.iter().zip(part).all(|(one, other)| one.0 == other.0)
        } else {
            let found: Option<Vec<_>> = part.iter().map(|(number, _)| places.get(number)).collect();
            found.is_some_and(|found| found.is_sorted())
        };
        // An upbeat is shorter than the measure of its number in a part that has none.
        let as_long = |number: &str| {
            let of = |part: &[Measure]| part.iter().find(|it| it.0 == number).map(|it| it.1);
            of(first)
                .zip(of(part))
                .is_none_or(|(one, other)| (one - other).abs() < 1e-6)
        };
        follows && as_long(first[0].0) && as_long(part[0].0)
    }

    let root = document.root_element();
    let named = |id| {
        root.children()
            .find(|node| is(node, "part") && node.attribute("id") == id)
    };
    // They are read in the order of the list. How many divisions make a quarter note is said once for
    // all of them, or again.
    let mut divisions = 1;
    let listed: Vec<Node> = document
        .descendants()
        .filter(|node| is(node, "score-part"))
        .filter_map(|listed| named(listed.attribute("id")))
        .collect();
    // The first is the first of those Verovio reads.
    let any = listed.iter().any(|part| has_attributes(*part));
    let mut parts = listed
        .into_iter()
        .filter(|part| !any || has_attributes(*part))
        .map(|part| {
            let mut measures: Vec<Measure> = Vec::new();
            for measure in part.children().filter(|node| is(node, "measure")) {
                let number = measure.attribute("number").unwrap_or_default();
                measures.push((number, lasts(measure, &mut divisions)));
            }
            measures
        })
        .filter(|part| !part.is_empty());
    let Some(first) = parts.next() else {
        return true;
    };
    parts.all(|part| part.len() == first.len() || by_number(&first, &part))
}

/// How long a measure is, in quarter notes: as far as what it holds goes.
fn lasts(measure: Node, divisions: &mut i64) -> f64 {
    let (mut at, mut end) = (0.0_f64, 0.0_f64);
    for node in measure.children() {
        let said = |name: &str| child(node, name).and_then(number);
        let long = said("duration").unwrap_or(0) as f64 / *divisions as f64;
        match node.tag_name().name() {
            "attributes" => *divisions = said("divisions").unwrap_or(*divisions).max(1),
            "backup" => at = (at - long).max(0.0),
            "forward" => at += long,
            "note" if child(node, "chord").is_none() => at += long,
            _ => {}
        }
        end = end.max(at);
    }
    end
}

/// The number a text starts with, as Verovio's parser reads it: 0 for none, as after a blank that is
/// not one of XML's.
fn whole(text: &str) -> i64 {
    let text = text.trim_start_matches([' ', '\t', '\r', '\n']);
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    // It reads hexadecimal too, which no score is written in.
    if digits.starts_with("0x") || digits.starts_with("0X") {
        return i64::MAX;
    }
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let number = match end {
        0 => 0,
        _ => digits[..end].parse().unwrap_or(i64::MAX),
    };
    if text.starts_with('-') {
        -number
    } else {
        number
    }
}

/// The number an element holds. None for one in several pieces (a comment, a CDATA), which Verovio's
/// parser does not put together as ours does.
fn number(node: Node) -> Option<i64> {
    let written = &node.document().input_text()[node.range()];
    let plain = !written.contains("<!") && node.children().all(|child| child.is_text());
    plain.then(|| whole(node.text().unwrap_or_default()))
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| is(child, name))
}

/// The most measures of a score: hours of music.
const MAX_MEASURES: usize = 20_000;

/// Whether the numbers of a MusicXML file are ones that Verovio can count with (#144). It checks
/// few: it divides by some, makes as many things as others say, and finds a staff by its number, so
/// that one may end it, never end, or fill the memory.
fn musicxml_makes_sense(document: &Document) -> bool {
    /// The most parts, a large orchestra's being under sixty.
    const MAX_PARTS: usize = 128;
    /// The most staves of a part: an organ has three.
    const MAX_STAVES: i64 = 16;
    /// The most quarter notes in a measure, a cadenza's even.
    const LONGEST: i64 = 1_000;
    /// The most notes of a part in a measure.
    const MAX_CROWD: usize = 2_000;
    /// The most groups of parts, which may all be one in another, and the most tuplets and beams
    /// that start in a measure.
    const MAX_GROUPS: usize = 100;
    const MAX_OPENED: usize = 1_000;
    /// The last string of an instrument, and the last fret: a harp has under fifty.
    const MAX_STRING: i64 = 100;
    /// The most voices of a part in a measure: programs give four to each staff.
    const MAX_VOICES: usize = 64;
    /// The most voices of all the parts, and the most lines of words under them: Verovio goes
    /// through all the score for each. A large orchestra has some two hundred voices.
    const MAX_LINES: usize = 1_000;
    /// The most staves of all the measures, each with something on it: a long movement for a large
    /// orchestra has under a hundred thousand.
    const MAX_DRAWN: i64 = 200_000;
    /// The most dots of a note.
    const MAX_DOTS: usize = 10;
    /// The most of all that a part has in a measure, notes included; of those the measure is gone
    /// through for each; and of the ties of its notes, two for each.
    const MAX_HELD: usize = 10_000;
    const MAX_CHANGES: usize = 2_000;
    const MAX_TIES: usize = 4_000;
    /// The most notes in the time of others.
    const MAX_RATIO: i64 = 1_000;

    // It reads the names as they are written: a prefixed one is another element for it.
    let input = document.input_text();
    let prefixed = document.descendants().any(|node| {
        let mut written = input[node.range()].split([' ', '\t', '\n', '\r', '/', '>']);
        node.is_element() && written.next().is_some_and(|name| name.contains(':'))
    });
    let starts = |node: &Node| node.attribute("type") == Some("start");
    let groups = document
        .descendants()
        .filter(|node| is(node, "part-group") && starts(node));
    let root = document.root_element();
    let parts: Vec<_> = root.children().filter(|node| is(node, "part")).collect();
    if prefixed || groups.count() > MAX_GROUPS || parts.len() > MAX_PARTS {
        return false;
    }
    // A part listed twice is read twice, the second time with other staves than those counted here.
    let mut listed = HashSet::new();
    let mut names = document
        .descendants()
        .filter(|node| is(node, "score-part"))
        .map(|node| node.attribute("id").unwrap_or_default());
    if !names.all(|name| listed.insert(name)) {
        return false;
    }
    let mut all = 0;
    // How many make a quarter note: said once for all the parts, or again.
    let mut divisions = None;
    let mut drawn = 0;
    let (mut voices, mut words) = (HashSet::new(), HashSet::new());
    for (which, part) in parts.into_iter().enumerate() {
        let measures: Vec<_> = part.children().filter(|node| is(node, "measure")).collect();
        // Said at any time: Verovio is given the most of them from the start (`build.rs` of
        // verovio-sys).
        let said = measures
            .iter()
            .flat_map(|measure| measure.children().filter(|node| is(node, "attributes")))
            .flat_map(|node| node.children().filter(|node| is(node, "staves")));
        let mut staves = 1;
        for said in said.map(number) {
            match said {
                Some(said @ 1..=MAX_STAVES) => staves = staves.max(said),
                _ => return false,
            }
        }
        if measures.len() > MAX_MEASURES {
            return false;
        }
        drawn += staves * measures.len() as i64;
        if drawn > MAX_DRAWN {
            return false;
        }
        for measure in measures {
            let mut here = HashSet::new();
            let (mut at, mut notes, mut opened) = (0, 0, 0);
            let (mut held, mut changes, mut ties) = (0, 0, 0);
            // The time of all it holds, chords included: Verovio's own count is of 32 bits.
            let mut lasting = 0;
            for node in measure.children() {
                let name = node.tag_name().name();
                // A voice is one of a staff, and a word's too makes one.
                let said = |name: &str| child(node, name).map_or(Some(1), number);
                let (Some(staff), Some(voice)) = (said("staff"), said("voice")) else {
                    return false;
                };
                // More than it can say, or in hexadecimal: Verovio reads another there.
                if voice == i64::MAX {
                    return false;
                }
                // Verovio keeps 16 bits of it, and takes none below 1.
                let voice = voice.clamp(i32::MIN.into(), i32::MAX.into()) as i16;
                let voice = voice.max(1);
                held += usize::from(node.is_element());
                here.insert((staff, voice));
                voices.insert((which, staff, voice));
                for lyric in node.children().filter(|node| is(node, "lyric")) {
                    words.insert((which, staff, voice, lyric.attribute("number")));
                }
                if here.len() > MAX_VOICES || voices.len().max(words.len()) > MAX_LINES {
                    return false;
                }
                match name {
                    "attributes" => {
                        for said in node.children().filter(|node| is(node, "divisions")) {
                            match number(said) {
                                Some(said @ 1..=1_000_000) => divisions = Some(said),
                                _ => return false,
                            }
                        }
                    }
                    "note" | "forward" | "backup" | "figured-bass" => {
                        let longest = divisions.map_or(10_000, |said| said * LONGEST);
                        let lasts = child(node, "duration").map_or(Some(0), number);
                        let Some(lasts) = lasts.filter(|lasts| (0..=longest).contains(lasts))
                        else {
                            return false;
                        };
                        lasting += lasts;
                        notes += usize::from(name == "note");
                        match name {
                            // Not before the measure, as Verovio (`build.rs` of verovio-sys).
                            "backup" => at = (at - lasts).max(0),
                            "figured-bass" => {}
                            _ if child(node, "chord").is_some() => {}
                            _ => at += lasts,
                        }
                        if at > longest || lasting > i64::from(i32::MAX) {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
            for node in measure.descendants().filter(Node::is_element) {
                let said = |name: &str| node.attribute(name).map_or(1, whole);
                let holds = |bounds: std::ops::RangeInclusive<i64>| {
                    number(node).is_some_and(|number| bounds.contains(&number))
                };
                let sound = match node.tag_name().name() {
                    "staff" => holds(1..=staves),
                    "string" | "fret" => holds(0..=MAX_STRING),
                    "note" => {
                        let dots = node.children().filter(|node| is(node, "dot"));
                        dots.count() <= MAX_DOTS
                    }
                    // The clef's: what is written is drawn as far from the staff.
                    "line" => holds(-10..=20),
                    "beat-type" => holds(1..=1_024),
                    // "3+2" too.
                    "beats" => {
                        let text = node.text().unwrap_or_default();
                        let counts = || text.split('+').map(whole);
                        number(node).is_some()
                            && counts().all(|count| (0..=1_000).contains(&count))
                            && counts().sum::<i64>() <= 1_000
                    }
                    "interchangeable" => {
                        child(node, "beats").is_some() && child(node, "beat-type").is_some()
                    }
                    // What is drawn as many times: ledger lines, and lines of the staff.
                    "octave" | "display-octave" => holds(0..=9),
                    "staff-lines" => holds(0..=20),
                    "multiple-rest" => holds(0..=10_000),
                    "repeat" => (0..=32).contains(&said("times")),
                    "print" => (0..=1_000).contains(&said("blank-page")),
                    "actual-notes" | "normal-notes" | "tuplet-number" => holds(0..=MAX_RATIO),
                    "attributes" | "clef" | "ending" | "octave-shift" => {
                        changes += 1;
                        true
                    }
                    "tied" => {
                        ties += 1;
                        true
                    }
                    "tuplet" => {
                        opened += usize::from(starts(&node));
                        true
                    }
                    "tremolo" => {
                        opened += usize::from(starts(&node));
                        holds(0..=8)
                    }
                    "beam" => {
                        // Verovio looks at each piece of its text, which a comment or a CDATA cuts
                        // for it.
                        let mut texts = node.children().filter(Node::is_text);
                        opened += usize::from(
                            texts.any(|it| it.text().unwrap_or_default().contains("begin")),
                        );
                        true
                    }
                    _ => true,
                };
                if !sound {
                    return false;
                }
            }
            all += notes;
            if notes > MAX_CROWD || opened > MAX_OPENED || all > MAX_NOTES {
                return false;
            }
            if held > MAX_HELD || changes > MAX_CHANGES || ties > MAX_TIES {
                return false;
            }
        }
    }
    true
}

/// Whether an MEI file is written, even in part, in a notation older than the measure: a piano has no
/// use for it, and Verovio reads it by ways of its own that nothing here checked.
fn in_old_notation(document: &Document) -> bool {
    // What the header says of the music's source is not read as music.
    let mut music = document
        .root_element()
        .children()
        .filter(|node| !is(node, "meiHead"))
        .flat_map(|node| node.descendants())
        .filter(Node::is_element);
    music.any(|node| {
        let old = match node.tag_name().name() {
            "mensur" | "proport" | "ligature" | "plica" | "syllable" | "neume" | "nc"
            | "episema" | "liquescent" | "oriscus" | "quilisma" | "strophicus" | "divLine" => true,
            // It is of no measure.
            "staff" => !node.ancestors().any(|above| is(&above, "measure")),
            "section" => node.attribute("type").map(str::trim) == Some("neon-neume-line"),
            _ => false,
        };
        old || node.attributes().any(|attribute| {
            let value = attribute.value().trim();
            match attribute.name() {
                "notationtype" => value.starts_with("mensural") || value.starts_with("neume"),
                "dur" | "dur.ges" | "dur.default" => matches!(
                    value,
                    "maxima"
                        | "longa"
                        | "brevis"
                        | "semibrevis"
                        | "minima"
                        | "semiminima"
                        | "fusa"
                        | "semifusa"
                ),
                "tempus" | "prolatio" | "modusmaior" | "modusminor" | "divisio" => true,
                name => name.starts_with("mensur.") || name.starts_with("proport."),
            }
        })
    })
}

/// The same for an MEI file: it follows the references without looking whether they lead back.
fn mei_makes_sense(document: &Document) -> bool {
    /// The most sections played again.
    const MAX_PLAYED: usize = 1_000;
    /// The most notes in a measure, all its staves counted.
    const MAX_CROWD: usize = 10_000;
    /// The last number of a staff, and of a track: each number up to it takes room.
    const LAST: i64 = 1_000;
    /// The most slashes that repeat a beat: all that is played before one is looked through for it. As
    /// many as are written for a MusicXML score (`build.rs` of verovio-sys).
    const MAX_REPEATED: usize = 10_000_000;

    /// Whether Verovio can count with what an attribute says.
    fn holds(element: &str, attribute: &str, value: &str) -> bool {
        // In hundredths, and said so: Verovio reads any other as nothing. It takes the spaces around
        // it away, and no other blank.
        if (element, attribute) == ("staffDef", "scale") {
            let number = value
                .trim_matches(' ')
                .strip_suffix('%')
                .unwrap_or_default();
            let plain = number.chars().all(|c| c.is_ascii_digit() || c == '.')
                && number.matches('.').count() <= 1;
            // What is drawn on a staff of no size is never far enough.
            return plain && (10..=1_000).contains(&whole(number));
        }
        // Verovio refuses by itself a number that is none.
        if value.trim().is_empty() {
            return true;
        }
        let bounds = match (element, attribute) {
            ("staff" | "oStaff" | "staffDef", "n") | (_, "midi.track") => 0..=LAST,
            ("meterSig", "unit") | (_, "meter.unit") => 1..=1_024,
            // What is drawn as many times: lines, beams, and lines between a note and its staff.
            ("staffDef", "lines") => 0..=20,
            (_, "bar.len") => 0..=200,
            ("fTrem", "beams" | "beams.float" | "slash") => 0..=8,
            (_, "loc") => -200..=200,
            (_, "tab.course") => 0..=100,
            _ => return true,
        };
        bounds.contains(&whole(value))
    }
    // Verovio reads the names as they are written: a prefixed one is another element for it.
    let bare = |node: &Node, name: &str| {
        let written = &document.input_text()[node.range()];
        is(node, name) && written[1..].starts_with(name)
    };

    fn id<'a>(node: &Node<'a, '_>) -> Option<&'a str> {
        node.attribute(("http://www.w3.org/XML/1998/namespace", "id"))
    }
    let elements = || document.descendants().filter(Node::is_element);
    // What the header says is not counted with.
    let header: HashSet<_> = document
        .root_element()
        .children()
        .filter(|node| is(node, "meiHead"))
        .flat_map(|node| node.descendants())
        .map(|node| node.id())
        .collect();
    let (mut notes, mut measures, mut repeated) = (0, 0, 0);
    // What each expansion plays, by its id, and what they all do.
    let mut expansions: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut played = Vec::new();
    for node in elements() {
        let sound = match node.tag_name().name() {
            // Verovio's own files, laid out already.
            "pages" => false,
            "note" => {
                notes += 1;
                true
            }
            "beatRpt" => {
                repeated += 1;
                repeated <= MAX_REPEATED
            }
            "measure" => {
                measures += 1;
                let held = node.descendants().filter(|node| is(node, "note"));
                held.count() <= MAX_CROWD
            }
            // Drawn as its image is, by places the file may not give.
            "facsimile" => node.attribute("type").map(str::trim) != Some("transcription"),
            // It takes them by turns, or divides by the unit of each: the one it says, or the one of its
            // sign or its count alone (`build.rs` of verovio-sys). Its own only: it reads no other.
            "meterSigGrp" => {
                let mut meters = node.children().filter(|node| bare(node, "meterSig"));
                match node.attribute("func") {
                    Some("alternating") => meters.next().is_some(),
                    Some("interchanging" | "mixed") => {
                        let counts = |meter: Node| match meter.attribute("unit") {
                            Some(unit) => whole(unit) > 0,
                            None => ["sym", "count"].iter().any(|it| meter.has_attribute(*it)),
                        };
                        meters.next().is_some_and(counts) && meters.all(counts)
                    }
                    _ => false,
                }
            }
            "expansion" => {
                let list = node.attribute("plist").unwrap_or_default();
                let list = list
                    .split_whitespace()
                    .map(|id| id.strip_prefix('#').unwrap_or(id));
                played.extend(list.clone());
                if let Some(id) = id(&node) {
                    expansions.entry(id).or_default().extend(list);
                }
                played.len() <= MAX_PLAYED
            }
            _ => true,
        };
        let dots = node.attribute("dots").map_or(0, whole);
        let name = node.tag_name().name();
        let counts = header.contains(&node.id())
            || node
                .attributes()
                .all(|attribute| holds(name, attribute.name(), attribute.value()));
        if !sound || !counts || !(0..=10).contains(&dots) {
            return false;
        }
    }
    if notes > MAX_NOTES || measures > MAX_MEASURES {
        return false;
    }
    if !links_end(document) {
        return false;
    }
    // One that plays itself never ends.
    let mut left = MAX_PLAYED;
    while let Some(id) = played.pop() {
        if left == 0 {
            return false;
        }
        left -= 1;
        if let Some(more) = expansions.get(id) {
            played.extend(more);
        }
    }
    true
}

/// Whether what stands for another element (`@sameas`) ends somewhere, and soon enough: Verovio reads
/// the other in its place, and what that one holds stands for others in turn. One that leads back never
/// ends, and each that holds two of the one before doubles the work.
fn links_end(document: &Document) -> bool {
    /// The most elements read in the place of others, all together.
    const MAX_READ: usize = 200_000;
    /// The most that are read one inside another: each goes deeper in the stack.
    const MAX_INSIDE: usize = 100;

    /// The elements of a name that others stand for. Verovio keeps one of those of the same name:
    /// they are taken for one that holds what they all do.
    #[derive(Default)]
    struct Target {
        /// How many elements it is read as, and how many are inside one another.
        read: usize,
        inside: usize,
        /// Those it stands for, or that what it holds does, not yet counted.
        left: usize,
        /// Those that stand for it, or hold what does, and whether they hold it.
        by: Vec<(usize, bool)>,
    }

    /// The name of what an element stands for, as Verovio reads it: whole when nothing follows its
    /// last “#”. It reads none on what holds the voices.
    fn target<'a>(node: &Node<'a, '_>) -> Option<&'a str> {
        let link = node.attribute("sameas")?;
        let holds = matches!(
            node.tag_name().name(),
            "mdiv" | "score" | "section" | "ending" | "measure" | "staff" | "layer"
        );
        let name = link.rsplit('#').next().filter(|name| !name.is_empty());
        (!holds).then_some(name.unwrap_or(link))
    }
    let mut places: HashMap<&str, usize> = HashMap::new();
    for name in document.descendants().filter_map(|node| target(&node)) {
        let next = places.len();
        places.entry(name).or_insert(next);
    }
    let mut targets: Vec<Target> = Vec::new();
    targets.resize_with(places.len(), Target::default);
    let place = |node: &Node| {
        let id = node.attribute(("http://www.w3.org/XML/1998/namespace", "id"))?;
        places.get(id).copied()
    };
    // The place of each element, by its number: looked for once, not for each link below it.
    let mut placed: Vec<Option<u32>> = Vec::new();
    let (mut held, mut linked) = (0, 0);
    for node in document.descendants().filter(Node::is_element) {
        let number = node.id().get_usize();
        placed.resize(number + 1, None);
        if let Some(at) = place(&node) {
            placed[number] = u32::try_from(at).ok();
            // Each is read once at least.
            let elements = node.descendants().filter(Node::is_element);
            let count = elements.take(MAX_READ - held + 1).count();
            held += count;
            targets[at].read += count;
        }
        if let Some(to) = target(&node).and_then(|name| places.get(name)) {
            for above in node.ancestors() {
                if let Some(at) = placed[above.id().get_usize()] {
                    let at = at as usize;
                    linked += 1;
                    targets[at].left += 1;
                    targets[*to].by.push((at, above != node));
                }
            }
        }
        if held > MAX_READ || linked > MAX_READ {
            return false;
        }
    }
    // From those that stand for nothing on: what leads back is never reached.
    let mut ready: Vec<usize> = (0..targets.len())
        .filter(|&at| targets[at].left == 0)
        .collect();
    let mut ended = 0;
    while let Some(at) = ready.pop() {
        ended += 1;
        let Target { read, inside, .. } = targets[at];
        if read > MAX_READ || inside > MAX_INSIDE {
            return false;
        }
        for (by, holds) in std::mem::take(&mut targets[at].by) {
            let by_it = &mut targets[by];
            by_it.read += read;
            by_it.inside = by_it.inside.max(inside + usize::from(holds));
            by_it.left -= 1;
            if by_it.left == 0 {
                ready.push(by);
            }
        }
    }
    let mut left = MAX_READ;
    ended == targets.len()
        && document.descendants().all(|node| {
            let to = target(&node).and_then(|name| places.get(name));
            let read = to.map_or(0, |&to| targets[to].read);
            let fits = read <= left;
            left = left.saturating_sub(read);
            fits
        })
}

fn read_midi(bytes: &[u8]) -> Result<Read, String> {
    if !bytes.starts_with(b"MThd") {
        return Err("is not a MIDI file: it does not start with a MIDI header".into());
    }
    if bytes.len() > MAX_MIDI {
        return Err("is too large to be a MIDI file".into());
    }
    let smf = Smf::parse(bytes).map_err(|error| format!("is not a valid MIDI file ({error})"))?;
    let (mut notes, mut parts) = (0, 0);
    let mut title = None;
    for track in &smf.tracks {
        let mut channels = 0u16;
        // How many notes sound, in all and on each key of each channel.
        let mut held = 0;
        let mut on_key: HashMap<(u8, u8), usize> = HashMap::new();
        for event in track {
            match &event.kind {
                TrackEventKind::Midi {
                    channel,
                    message: MidiMessage::NoteOn { key, vel },
                } if vel.as_int() > 0 => {
                    notes += 1;
                    held += 1;
                    channels |= 1 << channel.as_int();
                    *on_key.entry((channel.as_int(), key.as_int())).or_default() += 1;
                    if notes > MAX_NOTES {
                        return Err("is a MIDI file of too many notes to be a piece".into());
                    }
                    if held > MAX_HELD {
                        return Err("is a MIDI file that holds too many notes at once".into());
                    }
                }
                TrackEventKind::Midi {
                    channel,
                    message: MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. },
                } => {
                    if let Some(sounding) = on_key.get_mut(&(channel.as_int(), key.as_int()))
                        && *sounding > 0
                    {
                        *sounding -= 1;
                        held -= 1;
                    }
                }
                TrackEventKind::Meta(MetaMessage::TrackName(name)) if title.is_none() => {
                    title = clean(&String::from_utf8_lossy(name));
                }
                _ => {}
            }
        }
        parts += channels.count_ones() as usize;
        if parts > MAX_PARTS {
            return Err("is a MIDI file of too many tracks to be a piece".into());
        }
    }
    if notes == 0 {
        return Err("is a MIDI file with no notes in it".into());
    }
    Ok(Read {
        kind: Kind::Midi,
        title,
        composer: None,
        extension: "mid",
    })
}

/// A compressed MusicXML, by the score in it, and that score.
fn read_compressed(bytes: &[u8], bounds: &Bounds) -> Result<(Read, Vec<u8>), String> {
    let score = score_in(bytes, bounds.bytes)?;
    let read = read_xml(&score, bounds)?;
    match read.kind {
        Kind::MusicXml => Ok((read, score)),
        _ => Err("is a zip archive whose score is not MusicXML".into()),
    }
}

/// The score in a compressed MusicXML, of `most` bytes at most: it is a zip, whose
/// `META-INF/container.xml` names the score inside.
fn score_in(bytes: &[u8], most: u64) -> Result<Vec<u8>, String> {
    if bytes.len() as u64 > MAX_ARCHIVE {
        return Err("is too large to be a compressed score".into());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| {
        format!("is not a compressed MusicXML file: it is not a zip archive ({error})")
    })?;
    let named = match inflate(&mut archive, "META-INF/container.xml", MAX_CONTAINER)? {
        Some(container) => root_file(&container),
        None => None,
    };
    // Some exporters leave the container out: the first XML file that is not metadata will do.
    let path = named.or_else(|| {
        archive
            .file_names()
            .filter_map(Result::ok)
            .filter(|name| !name.starts_with("META-INF/"))
            .find(|name| {
                let name = name.to_ascii_lowercase();
                name.ends_with(".xml") || name.ends_with(".musicxml")
            })
            .map(std::borrow::Cow::into_owned)
    });
    let Some(path) = path else {
        return Err("is a zip archive with no MusicXML score in it".into());
    };
    inflate(&mut archive, &path, most)?.ok_or_else(|| {
        format!("is a compressed MusicXML file whose score, {path}, is missing from the archive")
    })
}

/// The file `META-INF/container.xml` names as the score.
fn root_file(container: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(container).ok()?;
    let document = Document::parse(text).ok()?;
    document
        .descendants()
        .find(|node| is(node, "rootfile"))?
        .attribute("full-path")
        .map(str::to_owned)
}

/// One file of the archive, whole; `None` when it is not there. What inflates past the limit is
/// refused rather than read.
fn inflate(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    most: u64,
) -> Result<Option<Vec<u8>>, String> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => {
            return Err(format!(
                "is a compressed MusicXML file that cannot be unpacked ({error})"
            ));
        }
    };
    let mut content = Vec::new();
    entry
        .take(most + 1)
        .read_to_end(&mut content)
        .map_err(|error| {
            format!("is a compressed MusicXML file that cannot be unpacked ({error})")
        })?;
    if content.len() as u64 > most {
        return Err("is too large once unpacked to be a score".into());
    }
    Ok(Some(content))
}

/// An XML file: its root says whether it is MusicXML or MEI, whatever its extension.
/// One past the `bounds`, or nested too deep, is refused.
fn read_xml(bytes: &[u8], bounds: &Bounds) -> Result<Read, String> {
    const TOO_MANY: &str = "holds too many elements to be a score";
    if bytes.len() as u64 > bounds.bytes {
        return Err("is too large to be a score".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "is not a UTF-8 text file: Gamme reads XML scores in UTF-8".to_owned())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // No score declares an entity; one that is long and named a million times would fill the
    // memory, which the parser does not guard against.
    if text.contains("<!ENTITY") {
        return Err("declares XML entities, which no score needs".into());
    }
    // Counted before the parser, which makes room for as many elements as there are “<” and as
    // many attributes as there are “=” before it looks at any limit.
    let (mut elements, mut attributes, mut of_one, mut most_of_one) = (0, 0, 0, 0);
    for byte in bytes {
        match byte {
            b'<' => (elements, of_one) = (elements + 1, 0),
            b'=' => {
                (attributes, of_one) = (attributes + 1, of_one + 1);
                most_of_one = most_of_one.max(of_one);
            }
            _ => {}
        }
    }
    if elements.max(attributes) > bounds.nodes as usize
        || most_of_one.max(text.matches("xmlns").count()) > MAX_ALIKE
    {
        return Err(TOO_MANY.into());
    }
    // A MusicXML file opens with a DOCTYPE; the parser does not fetch what it names.
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: bounds.nodes,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options).map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => TOO_MANY.to_owned(),
        error => format!("is not well-formed XML ({error})"),
    })?;
    if is_deeper(&document, MAX_DEPTH) {
        return Err("is nested too deep to be a score".into());
    }
    if let Some(why) = too_much(&document) {
        return Err(why.into());
    }
    let root = document.root_element();
    match root.tag_name().name() {
        "score-partwise" | "score-timewise" => musicxml(&document),
        "mei" => mei(&document),
        other => Err(format!(
            "is XML, but not a score: its root element is <{other}>, not MusicXML's <score-partwise> or MEI's <mei>"
        )),
    }
}

fn musicxml(document: &Document) -> Result<Read, String> {
    let sounding = document
        .descendants()
        .any(|node| is(&node, "note") && !node.children().any(|child| is(&child, "rest")));
    if !sounding {
        return Err("is MusicXML with no notes in it".into());
    }
    // Verovio puts the parts together measure by measure, whatever each lasts.
    let root = document.root_element();
    let parts = || root.children().filter(|node| is(node, "part"));
    let apart = |measure: Node| measure.attribute("non-controlling") == Some("yes");
    if parts().count() > 1 && parts().any(|part| part.children().any(apart)) {
        return Err(
            "has instruments whose measures do not start together: Gamme cannot read such a score"
                .into(),
        );
    }
    let title = first_text(document, "work-title")
        .or_else(|| first_text(document, "movement-title"))
        .or_else(|| credit_title(document));
    let composer = document
        .descendants()
        .filter(|node| is(node, "creator") && node.attribute("type") == Some("composer"))
        .find_map(|node| text(&node));
    Ok(Read {
        kind: Kind::MusicXml,
        title,
        composer,
        extension: "musicxml",
    })
}

/// The words of the first credit typed as the title, for a score with no title element.
fn credit_title(document: &Document) -> Option<String> {
    document
        .descendants()
        .filter(|node| is(node, "credit"))
        .find(|credit| {
            credit
                .children()
                .any(|child| is(&child, "credit-type") && text(&child).as_deref() == Some("title"))
        })
        .and_then(|credit| {
            credit
                .children()
                .find(|child| is(child, "credit-words"))
                .and_then(|words| text(&words))
        })
}

fn mei(document: &Document) -> Result<Read, String> {
    if !document.descendants().any(|node| is(&node, "music")) {
        return Err("is MEI with no <music> in it: only its header is there".into());
    }
    if !document.descendants().any(|node| is(&node, "note")) {
        return Err("is MEI with no notes in it".into());
    }
    let title = document
        .descendants()
        .find(|node| is(node, "titleStmt"))
        .and_then(|statement| {
            statement
                .descendants()
                .filter(|node| is(node, "title"))
                .find_map(|node| text(&node))
        })
        .or_else(|| first_text(document, "title"));
    let composer = document
        .descendants()
        .filter(|node| {
            is(node, "composer")
                || (is(node, "persName") && node.attribute("role") == Some("composer"))
        })
        .find_map(|node| text(&node));
    Ok(Read {
        kind: Kind::Mei,
        title,
        composer,
        extension: "mei",
    })
}

/// Whether the node is an element of this name, whatever its namespace.
fn is(node: &Node, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

fn first_text(document: &Document, name: &str) -> Option<String> {
    document
        .descendants()
        .filter(|node| is(node, name))
        .find_map(|node| text(&node))
}

/// The text under a node, its whitespace gathered, or `None` when there is none.
fn text(node: &Node) -> Option<String> {
    let all: String = node
        .descendants()
        .filter(|descendant| descendant.is_text())
        .filter_map(|descendant| descendant.text())
        .collect::<Vec<_>>()
        .join(" ");
    clean(&all)
}

/// A name a file gave itself, as it can be shown ([`shown`]) and cut at [`MAX_NAME`]; `None` when
/// nothing of it is left.
fn clean(name: &str) -> Option<String> {
    let name: String = shown(name).chars().take(MAX_NAME).collect();
    (!name.is_empty()).then_some(name)
}

/// A text from outside as the window can show it: on one line, its spaces gathered, without what
/// hides in it or reorders it ([`is_unseen`]). What a script needs of that stays, after a letter it
/// acts on: one variation selector, then one joiner; so do the style of a keycap and the layout of
/// hieroglyphs.
pub fn shown(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    // The letter the next of them would act on.
    let mut letter = None;
    let mut selected = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c.is_control() || c.is_whitespace() || is_blank(c) {
            letter = None;
            if !shown.is_empty() && !shown.ends_with(' ') {
                shown.push(' ');
            }
        } else if is_unseen(c) {
            let selects = CodePointSetData::new::<VariationSelector>().contains(c);
            let acts = (selects && !selected) || joins_letters(c);
            if acts && letter.is_some_and(is_shaped) {
                shown.push(c);
                selected = true;
                // Nothing acts on it after a joiner.
                letter = letter.filter(|_| selects);
            } else if is_keycap(letter, c, &chars) || lays_out(&shown, letter, c, &chars) {
                shown.push(c);
            }
        } else {
            // A mark goes on the letter before it, which stays the last.
            if !is_combining_mark(c) {
                letter = Some(c);
                selected = false;
            }
            shown.push(c);
        }
    }
    if shown.ends_with(' ') {
        shown.pop();
    }
    shown
}

/// Whether `c`, after `letter`, asks for a keycap in colours: between its key and its frame.
fn is_keycap(letter: Option<char>, c: char, after: &Chars) -> bool {
    c == '\u{fe0f}'
        && letter.is_some_and(|key| matches!(key, '0'..='9' | '#' | '*'))
        && after.clone().next() == Some('\u{20e3}')
}

/// Whether `c` places the hieroglyphs around it: one that opens a group has some after it, one that
/// ends a group some before, and the others both. `letter` is the last of `before`, unless a space
/// follows it.
fn lays_out(before: &str, letter: Option<char>, c: char, after: &Chars) -> bool {
    let is_layout = |c: &char| matches!(c, '\u{13430}'..='\u{1343f}');
    let is_hieroglyph = |c: char| matches!(c, '\u{13000}'..='\u{1342f}' | '\u{13443}'..='\u{13446}' | '\u{13460}'..='\u{143fa}');
    if !is_layout(&c) {
        return false;
    }
    let opens = matches!(c, '\u{13437}' | '\u{1343c}' | '\u{1343e}');
    let ends = matches!(c, '\u{13438}' | '\u{1343d}' | '\u{1343f}');
    // A few may follow each other, not a whole text of them.
    let next = after.clone().take(8).find(|c| !is_layout(c));
    let near = before.chars().rev().take(8).any(|c| !is_layout(&c));
    (opens || (near && letter.is_some_and(is_hieroglyph)))
        && (ends || next.is_some_and(is_hieroglyph))
}

/// Whether `c` does not show: what Unicode says is ignored when it is not known, and its characters
/// of format (the marks of direction among them), but for those that are drawn around a number.
pub fn is_unseen(c: char) -> bool {
    CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(c)
        || (CodePointMapData::<GeneralCategory>::new().get(c) == GeneralCategory::Format
            && !CodePointSetData::new::<PrependedConcatenationMark>().contains(c))
}

/// The characters drawn as nothing, which no property tells from the others: the empty Braille
/// pattern, the note head that is none, and the blank hieroglyphs.
fn is_blank(c: char) -> bool {
    matches!(c, '\u{2800}' | '\u{1d159}' | '\u{13441}' | '\u{13442}')
}

/// Whether `c`, which does not show, joins the letters around it or keeps them apart: the joiners,
/// and what sets the last vowel of a Mongolian word apart.
fn joins_letters(c: char) -> bool {
    CodePointSetData::new::<JoinControl>().contains(c) || c == '\u{180e}'
}

/// Whether the letter `c` is of a script written with those or with variation selectors: letters
/// that join (Arabic, Mongolian...), the scripts of India and what comes from them, ideographs, and
/// the pictures made of several.
fn is_shaped(c: char) -> bool {
    let joins = CodePointMapData::<JoiningType>::new().get(c);
    let syllable = CodePointMapData::<IndicSyllabicCategory>::new().get(c);
    [
        JoiningType::DualJoining,
        JoiningType::RightJoining,
        JoiningType::LeftJoining,
    ]
    .contains(&joins)
        || (c.is_alphabetic() && syllable != IndicSyllabicCategory::Other)
        || CodePointSetData::new::<Ideographic>().contains(c)
        || CodePointSetData::new::<ExtendedPictographic>().contains(c)
        || CodePointSetData::new::<EmojiModifier>().contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A MIDI file with one note, a title and a tempo, written by hand: the header, then one track.
    fn midi(title: Option<&str>, note: bool) -> Vec<u8> {
        let mut track = Vec::new();
        if let Some(title) = title {
            track.extend([0x00, 0xFF, 0x03, title.len() as u8]);
            track.extend(title.as_bytes());
        }
        if note {
            track.extend([0x00, 0x90, 60, 64, 0x60, 0x80, 60, 0]);
        }
        track.extend([0x00, 0xFF, 0x2F, 0x00]);
        let mut file = b"MThd".to_vec();
        file.extend([0, 0, 0, 6, 0, 0, 0, 1, 0x01, 0xE0]);
        file.extend(b"MTrk");
        file.extend((track.len() as u32).to_be_bytes());
        file.extend(track);
        file
    }

    /// A MIDI file of these tracks, each its events.
    fn midi_of(tracks: &[Vec<u8>]) -> Vec<u8> {
        let mut file = b"MThd\0\0\0\x06\0\x01".to_vec();
        file.extend((tracks.len() as u16).to_be_bytes());
        file.extend([0x01, 0xE0]);
        for track in tracks {
            file.extend(b"MTrk");
            file.extend((track.len() as u32 + 4).to_be_bytes());
            file.extend(track);
            file.extend([0x00, 0xFF, 0x2F, 0x00]);
        }
        file
    }

    #[test]
    fn midi_of_too_many_tracks_is_refused() {
        let of = |count: usize| midi_of(&vec![vec![0, 0x90, 60, 64, 0x60, 0x80, 60, 0]; count]);
        assert!(read("tune.mid", &of(200)).is_ok());
        let why = read("tune.mid", &of(1_000)).unwrap_err();
        assert!(why.contains("too many tracks"), "{why}");
    }

    #[test]
    fn midi_of_too_many_notes_or_held_at_once_is_refused() {
        let held = |count: usize| {
            let mut track = [0, 0x90, 60, 64].repeat(count);
            track.extend([1, 0x80, 60, 0].repeat(count));
            read("tune.mid", &midi_of(&[track]))
        };
        assert!(held(2_000).is_ok());
        let why = held(10_000).unwrap_err();
        assert!(why.contains("notes at once"), "{why}");
        let long = |count: usize| {
            let track = [0, 0x90, 60, 64, 1, 0x80, 60, 0].repeat(count);
            read("tune.mid", &midi_of(&[track]))
        };
        assert!(long(150_000).is_ok());
        let why = long(500_000).unwrap_err();
        assert!(why.contains("too many notes"), "{why}");
    }

    #[test]
    fn a_score_of_too_many_octave_lines_is_refused() {
        let mei = |count: usize| {
            let lines =
                "<octave dis=\"8\" dis.place=\"above\" staff=\"1\" tstamp=\"1\"/>".repeat(count);
            let mei = format!(
                "<mei><music><measure><staff n=\"1\"><layer><note/></layer></staff>{lines}</measure></music></mei>"
            );
            read("a.mei", mei.as_bytes())
        };
        let musicxml = |count: usize| {
            let lines = "<direction><direction-type><octave-shift type=\"up\"/></direction-type></direction>";
            let score = MUSICXML.replace("<note>", &format!("{}<note>", lines.repeat(count)));
            read("a.musicxml", score.as_bytes())
        };
        assert!(mei(900).is_ok() && musicxml(900).is_ok());
        for why in [mei(10_000).unwrap_err(), musicxml(10_000).unwrap_err()] {
            assert!(why.contains("too many octave lines"), "{why}");
        }
    }

    /// Each measure is its number and its beats.
    #[test]
    fn parts_of_other_measures_are_read_when_their_numbers_say_which() {
        type Part = &'static [(&'static str, u8)];
        let part = |id: &str, measures: Part| {
            let measures: String = measures
                .iter()
                .map(|(number, beats)| {
                    format!(
                        "<measure number=\"{number}\"><note><pitch><step>C</step><octave>4</octave></pitch><duration>{beats}</duration></note></measure>"
                    )
                })
                .collect();
            format!("<part id=\"{id}\">{measures}</part>")
        };
        let read = |first: Part, second: Part| {
            let score = format!(
                "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part><score-part id=\"P2\"><part-name>Flute</part-name></score-part></part-list>{}{}</score-partwise>",
                part("P1", first),
                part("P2", second)
            );
            read("a.musicxml", score.as_bytes()).map(|_| ())
        };
        let mut wrong = Vec::new();
        let together: [(&str, Part, Part); 7] = [
            ("the same", &[("1", 4), ("2", 4)], &[("1", 4), ("2", 4)]),
            ("as many", &[("1", 4), ("2", 4)], &[("7", 4), ("8", 4)]),
            (
                "an upbeat in both",
                &[("0", 1), ("1", 4)],
                &[("0", 1), ("1", 4)],
            ),
            (
                "an upbeat in both, counted apart",
                &[("0", 1), ("1", 4)],
                &[("1", 1), ("2", 4)],
            ),
            (
                "no upbeat in the second",
                &[("0", 1), ("1", 4), ("2", 4)],
                &[("1", 4), ("2", 4)],
            ),
            (
                "one left out",
                &[("1", 4), ("2", 4), ("3", 4)],
                &[("1", 4), ("3", 4)],
            ),
            (
                "the second ends later",
                &[("1", 4), ("2", 4)],
                &[("1", 4), ("2", 4), ("3", 4)],
            ),
        ];
        for (name, first, second) in together {
            if let Err(why) = read(first, second) {
                wrong.push(format!("{name}: refused, {why}"));
            }
        }
        let apart: [(&str, Part, Part); 5] = [
            (
                "an upbeat in the second only",
                &[("1", 4), ("2", 4)],
                &[("0", 1), ("1", 4), ("2", 4)],
            ),
            (
                "an upbeat of the first, its number 1",
                &[("1", 1), ("2", 4), ("3", 4)],
                &[("1", 4), ("2", 4)],
            ),
            (
                "an upbeat of the second, its number 1",
                &[("1", 4), ("2", 4)],
                &[("1", 1), ("2", 4), ("3", 4)],
            ),
            (
                "other numbers",
                &[("1", 4), ("2", 4), ("3", 4)],
                &[("4", 4), ("5", 4)],
            ),
            (
                "a number twice",
                &[("1", 4), ("1", 4), ("2", 4)],
                &[("1", 4), ("2", 4)],
            ),
        ];
        for (name, first, second) in apart {
            match read(first, second) {
                // What is wrong, and what the player can do about it.
                Err(why) if why.contains("the same measures") && why.contains("export") => {}
                read => wrong.push(format!("{name}: {read:?}")),
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A first part that says nothing of itself, clef or beats, is left out by Verovio: the others are
    /// put with the next one.
    #[test]
    fn parts_are_put_with_the_first_one_that_is_read() {
        const NOTE: &str =
            "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note>";
        const REST: &str = "<note><rest/><duration>4</duration></note>";
        let part = |number: usize, says: &str, held: &str, measures: &[&str]| {
            let measures: String = measures
                .iter()
                .enumerate()
                .map(|(at, number)| {
                    let says = if at == 0 { says } else { "" };
                    format!("<measure number=\"{number}\">{says}{held}</measure>")
                })
                .collect();
            format!("<part id=\"P{number}\">{measures}</part>")
        };
        let read = |held: &str, [first, second, third]: [&[&str]; 3]| {
            let says = "<attributes><divisions>1</divisions></attributes>";
            let list: String = (1..=3)
                .map(|n| {
                    format!("<score-part id=\"P{n}\"><part-name>Piano</part-name></score-part>")
                })
                .collect();
            let score = format!(
                "<score-partwise version=\"4.0\"><part-list>{list}</part-list>{}{}{}</score-partwise>",
                part(1, "", held, first),
                part(2, says, NOTE, second),
                part(3, says, NOTE, third),
            );
            read("a.musicxml", score.as_bytes()).map(|_| ())
        };
        let mut wrong = Vec::new();
        // The third part goes with the second one, not with the first.
        let with_second = read(REST, [&["1", "2"], &["7", "8"], &["7"]]);
        if with_second.is_err() {
            wrong.push(format!("with the second: {with_second:?}"));
        }
        let with_first = read(REST, [&["1", "2", "3"], &["7", "8", "9"], &["2", "3"]]);
        if !matches!(&with_first, Err(why) if why.contains("the same measures")) {
            wrong.push(format!("with the first: {with_first:?}"));
        }
        // Its notes would be lost.
        let sounds = read(NOTE, [&["1", "2"], &["1", "2"], &["1", "2"]]);
        if !matches!(&sounds, Err(why) if why.contains("left out") && why.contains("export")) {
            wrong.push(format!("a first part of notes: {sounds:?}"));
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What programs write, and people: none of it leaves a doubt.
    #[test]
    fn ordinary_parts_go_together() {
        const NOTE: &str = "<note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>";
        let rest = |beats: u8| format!("<note><rest/><duration>{beats}</duration></note>");
        let whole_rest = "<note><rest measure=\"yes\"/><duration>4</duration></note>";
        let bar = NOTE.repeat(4);
        let measures = |held: &[(&str, &str)]| -> String {
            held.iter()
                .map(|(number, held)| format!("<measure number=\"{number}\">{held}</measure>"))
                .collect()
        };
        let bars: [(&str, &str); 3] = [("1", &bar), ("2", &bar), ("3", &bar)];
        let with = |upbeat: &str| {
            format!(
                "<measure number=\"0\" implicit=\"yes\">{upbeat}</measure>{}",
                measures(&bars)
            )
        };
        let split = measures(&[
            ("1", &bar),
            ("2", &NOTE.repeat(3)),
            ("X1", NOTE),
            ("3", &bar),
        ]);
        let scores = [
            ("an upbeat, a rest under it", with(NOTE), with(&rest(1))),
            ("a rest over an upbeat", with(&rest(1)), with(NOTE)),
            (
                "an upbeat, a whole rest under it",
                with(NOTE),
                with(whole_rest),
            ),
            ("an upbeat, nothing under it", with(NOTE), with("")),
            ("nothing over an upbeat", with(""), with(NOTE)),
            (
                "an upbeat, no measure under it",
                with(NOTE),
                measures(&bars),
            ),
            ("a measure cut at a repeat", split.clone(), split),
            ("a part that ends early", with(NOTE), {
                let short = measures(&bars[..2]);
                format!("<measure number=\"0\">{NOTE}</measure>{short}")
            }),
            ("a part that is silent", measures(&bars), {
                measures(&[("1", whole_rest), ("2", whole_rest), ("3", whole_rest)])
            }),
        ];
        let mut refused = Vec::new();
        for (name, first, second) in scores {
            let score = format!(
                "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Violin</part-name></score-part><score-part id=\"P2\"><part-name>Piano</part-name></score-part></part-list><part id=\"P1\">{first}</part><part id=\"P2\">{second}</part></score-partwise>"
            );
            if let Err(why) = read("a.musicxml", score.as_bytes()) {
                refused.push(format!("{name}: {why}"));
            }
        }
        assert!(refused.is_empty(), "{refused:#?}");
    }

    /// One more of them than a measure may hold, and nothing else.
    #[test]
    fn a_measure_that_holds_too_much_is_refused() {
        let measure = |held: String| {
            let measure = format!("<measure number=\"2\">{held}</measure></part>");
            read(
                "a.musicxml",
                MUSICXML.replace("</part>", &measure).as_bytes(),
            )
        };
        let tied = |count: usize| {
            let ties = "<tied type=\"start\"/>".repeat(count);
            format!(
                "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><notations>{ties}</notations></note>"
            )
        };
        let beams = |count: usize, begin: &str| {
            let beams = format!("<beam number=\"1\">{begin}</beam>").repeat(count);
            format!(
                "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration>{beams}</note>"
            )
        };
        // Verovio sees each piece of a text apart.
        let (noted, quoted) = ("<!-- a beam -->begin", "a <![CDATA[begin]]>");
        let mut wrong = Vec::new();
        for (name, most, more) in [
            (
                "beams",
                beams(1_000, "begin"),
                measure(beams(1_001, "begin")),
            ),
            (
                "beams after a comment",
                beams(1_000, noted),
                measure(beams(1_001, noted)),
            ),
            (
                "beams after a text",
                beams(1_000, quoted),
                measure(beams(1_001, quoted)),
            ),
            (
                "elements",
                "<grouping type=\"single\"/>".repeat(10_000),
                measure("<grouping type=\"single\"/>".repeat(10_001)),
            ),
            (
                "changes",
                "<attributes/>".repeat(2_000),
                measure("<attributes/>".repeat(2_001)),
            ),
            ("ties", tied(4_000), measure(tied(4_001))),
        ] {
            if let Err(why) = measure(most) {
                wrong.push(format!("{name}: refused, {why}"));
            }
            if more.is_ok() {
                wrong.push(format!("{name}: read"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_number_that_never_ends_is_refused() {
        let long = "1".repeat(100_000);
        let lyric = MUSICXML.replace(
            "</duration>",
            &format!("</duration><lyric><text>{long}</text></lyric>"),
        );
        let mei = format!("<mei><music><note ho=\"{long}\"/></music></mei>");
        for (name, score) in [("a.musicxml", lyric), ("a.mei", mei)] {
            let why = read(name, score.as_bytes()).unwrap_err();
            assert!(why.contains("too long"), "{why}");
        }
    }

    #[test]
    fn parts_with_barlines_of_their_own_are_refused_and_a_part_alone_is_not() {
        let alone = MUSICXML.replace("<measure ", "<measure non-controlling=\"yes\" ");
        assert!(read("a.musicxml", alone.as_bytes()).is_ok());
        let two = alone.replace("</score-partwise>", "<part id=\"P2\"/></score-partwise>");
        let why = read("a.musicxml", two.as_bytes()).unwrap_err();
        assert!(why.contains("do not start together"), "{why}");
    }

    #[test]
    fn the_pieces_of_gamme_are_within_the_bounds_of_a_download() {
        let scores = concat!(env!("CARGO_MANIFEST_DIR"), "/pieces/scores");
        let mut count = 0;
        for entry in std::fs::read_dir(scores).unwrap() {
            let file = entry.unwrap().path();
            let bytes = std::fs::read(&file).unwrap();
            let found = read_untrusted(file.file_name().unwrap().to_str().unwrap(), &bytes);
            assert!(found.is_ok(), "{}: {found:?}", file.display());
            count += 1;
        }
        assert!(count > 0);
    }

    const MUSICXML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
  <work><work-title>Little   Song</work-title></work>
  <identification><creator type="composer">A. Writer</creator><creator type="lyricist">B. Poet</creator></identification>
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1"><measure number="1"><note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration></note></measure></part>
</score-partwise>"#;

    #[test]
    fn musicxml_gives_its_title_and_composer() {
        let read = read("song.musicxml", MUSICXML.as_bytes()).unwrap();
        assert_eq!(read.kind, Kind::MusicXml);
        assert_eq!(read.title.as_deref(), Some("Little Song"));
        assert_eq!(read.composer.as_deref(), Some("A. Writer"));
        assert_eq!(read.extension, "musicxml");
    }

    #[test]
    fn the_content_decides_the_kind_not_the_extension() {
        let read = read("song.xml", MUSICXML.as_bytes()).unwrap();
        assert_eq!(read.kind, Kind::MusicXml);
    }

    #[test]
    fn a_title_falls_back_to_the_movement_then_the_credit() {
        let movement = MUSICXML.replace("work-title", "movement-title");
        let found = read("a.musicxml", movement.as_bytes()).unwrap();
        assert_eq!(found.title.as_deref(), Some("Little Song"));
        let credit = MUSICXML.replace(
            "<work><work-title>Little   Song</work-title></work>",
            "<credit><credit-type>title</credit-type><credit-words>From a credit</credit-words></credit>",
        );
        let found = read("a.musicxml", credit.as_bytes()).unwrap();
        assert_eq!(found.title.as_deref(), Some("From a credit"));
    }

    #[test]
    fn what_hides_or_reorders_leaves_the_texts_of_a_piece() {
        let unseen = [
            '\u{202e}',
            '\u{200b}',
            '\u{ad}',
            '\u{200c}',
            '\u{200d}',
            '\u{200e}',
            '\u{200f}',
            '\u{61c}',
            '\u{202a}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{feff}',
            '\u{fff9}',
            '\u{1d173}',
            '\u{e0041}',
        ];
        let kept: Vec<_> = unseen
            .into_iter()
            .filter(|c| {
                let score = MUSICXML
                    .replace("Little   Song", &format!("{c}Lit{c}tle {c} Song{c}"))
                    .replace("A. Writer", &format!("A. Wri{c}ter"));
                let found = read("a.musicxml", score.as_bytes()).unwrap();
                let tune = midi(Some(&format!("A {c}tune")), true);
                found.title.as_deref() != Some("Little Song")
                    || found.composer.as_deref() != Some("A. Writer")
                    || read("a.mid", &tune).unwrap().title.as_deref() != Some("A tune")
            })
            .collect();
        assert!(kept.is_empty(), "still in a piece's texts: {kept:?}");
        let nothing = MUSICXML.replace("Little   Song", "\u{202e}\u{2800}\u{200b}");
        assert_eq!(read("a.musicxml", nothing.as_bytes()).unwrap().title, None);
    }

    #[test]
    fn a_piece_keeps_the_texts_of_its_script() {
        for title in [
            "Für Élise",
            "Прелюдия № 1",
            "エリーゼのために",
            "\u{622}\u{647}\u{646}\u{6af}\u{200c}\u{647}\u{627}",
            "\u{915}\u{94d}\u{200d}\u{937}",
        ] {
            let score = MUSICXML.replace("Little   Song", title);
            let found = read("a.musicxml", score.as_bytes()).unwrap();
            assert_eq!(found.title.as_deref(), Some(title));
        }
    }

    #[test]
    fn pictures_and_a_vowel_set_apart_stay_whole_in_a_title() {
        let titles = [
            // One picture of several, with a colour of skin; a red heart; both at once.
            "\u{1f469}\u{200d}\u{1f3a4}",
            "\u{1f469}\u{1f3fd}\u{200d}\u{1f3a4}",
            "\u{2764}\u{fe0f}",
            "\u{2764}\u{fe0f}\u{200d}\u{1f525}",
            // Mongolian: the form of a letter, then its last vowel apart.
            "\u{182c}\u{180b}\u{180e}\u{1820}",
        ];
        let broken: Vec<_> = titles
            .into_iter()
            .filter(|title| clean(title).as_deref() != Some(*title))
            .collect();
        assert!(broken.is_empty(), "changed: {broken:?}");
    }

    #[test]
    fn a_keycap_keeps_its_style_in_a_title() {
        let titles = [
            "Study 1\u{fe0f}\u{20e3}",
            "#\u{fe0f}\u{20e3} *\u{fe0f}\u{20e3}",
        ];
        let broken: Vec<_> = titles
            .into_iter()
            .filter(|title| clean(title).as_deref() != Some(*title))
            .collect();
        assert!(broken.is_empty(), "changed: {broken:?}");
        // Nowhere else: a digit alone, a letter, one selector too many.
        for (title, shown) in [
            ("Study 1\u{fe0f}", "Study 1"),
            ("Study 1\u{fe0f}2", "Study 12"),
            ("a\u{fe0f}\u{20e3}", "a\u{20e3}"),
            ("1\u{fe0f}\u{fe0f}\u{20e3}", "1\u{fe0f}\u{20e3}"),
        ] {
            assert_eq!(clean(title).as_deref(), Some(shown));
        }
    }

    #[test]
    fn hieroglyphs_keep_their_layout_in_a_title() {
        let titles = [
            // One over the other, side by side, one in a corner of another.
            "\u{13000}\u{13430}\u{13001}",
            "\u{13000}\u{13431}\u{13001} \u{13000}\u{13432}\u{13001}",
            // A group in a group, and a name in its ring.
            "\u{13000}\u{13430}\u{13437}\u{13001}\u{13431}\u{13002}\u{13438}",
            "\u{1343c}\u{13000}\u{13430}\u{13001}\u{1343d}",
            "\u{1343c}\u{13437}\u{13000}\u{13431}\u{13001}\u{13438}\u{1343d}",
            // Over a sign that is lost.
            "\u{13000}\u{13430}\u{13443}",
        ];
        let broken: Vec<_> = titles
            .into_iter()
            .filter(|title| clean(title).as_deref() != Some(*title))
            .collect();
        assert!(broken.is_empty(), "changed: {broken:?}");
        // Nowhere else.
        for (title, shown) in [
            ("Lit\u{13430}tle\u{13437} Song\u{13438}", "Little Song"),
            ("\u{13430}\u{13000}\u{13431}", "\u{13000}"),
        ] {
            assert_eq!(clean(title).as_deref(), Some(shown));
        }
    }

    #[test]
    fn hieroglyphs_keep_no_endless_run_of_their_layout() {
        for layout in ['\u{13430}', '\u{13437}', '\u{13438}', '\u{1343d}'] {
            let run = String::from(layout).repeat(100);
            let kept = clean(&format!("\u{13000}{run}\u{13001}")).unwrap();
            assert!(kept.chars().count() < 20, "{layout:?}: {kept:?}");
        }
    }

    /// As the file has them, not as `repository.rs` reads them.
    #[test]
    fn the_texts_of_gammes_own_list_stay_as_they_are() {
        let list = concat!(env!("CARGO_MANIFEST_DIR"), "/pieces/pieces-1.json");
        let list: serde_json::Value =
            serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
        let pieces = list["pieces"].as_array().unwrap();
        assert!(!pieces.is_empty());
        for piece in pieces {
            for text in ["title", "composer"] {
                let text = piece[text].as_str();
                assert_eq!(text.and_then(clean).as_deref(), text);
            }
        }
    }

    #[test]
    fn a_title_that_never_ends_is_cut() {
        let long = MUSICXML.replace("Little   Song", &"a".repeat(1_000_000));
        let found = read("a.musicxml", long.as_bytes()).unwrap();
        assert_eq!(found.title, Some("a".repeat(200)));
    }

    #[test]
    fn musicxml_of_rests_only_is_refused() {
        let rests = MUSICXML.replace("<pitch><step>C</step><octave>4</octave></pitch>", "<rest/>");
        let why = read("a.musicxml", rests.as_bytes()).unwrap_err();
        assert!(why.contains("no notes"), "{why}");
    }

    #[test]
    fn xml_that_is_not_a_score_says_what_its_root_is() {
        let why = read("page.xml", b"<html><body/></html>").unwrap_err();
        assert!(why.contains("<html>"), "{why}");
    }

    #[test]
    fn xml_that_is_cut_short_is_refused_with_where() {
        let cut = &MUSICXML[..MUSICXML.len() - 30];
        let why = read("a.musicxml", cut.as_bytes()).unwrap_err();
        assert!(why.starts_with("is not well-formed XML"), "{why}");
    }

    #[test]
    fn a_text_that_is_not_utf8_is_refused() {
        let why = read("a.musicxml", &[0xFF, 0xFE, b'<', 0, b'a', 0]).unwrap_err();
        assert!(why.contains("UTF-8"), "{why}");
    }

    #[test]
    fn mei_gives_its_title_and_composer() {
        let mei = r#"<?xml version="1.0" encoding="UTF-8"?>
<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0">
  <meiHead><fileDesc><titleStmt><title>Short  Dance</title>
    <respStmt><persName role="composer">C. Maker</persName></respStmt></titleStmt>
    <pubStmt/></fileDesc></meiHead>
  <music><body><mdiv><score><section><measure><staff n="1"><layer><note pname="c" oct="4" dur="4"/></layer></staff></measure></section></score></mdiv></body></music>
</mei>"#;
        let found = read("dance.mei", mei.as_bytes()).unwrap();
        assert_eq!(found.kind, Kind::Mei);
        assert_eq!(found.title.as_deref(), Some("Short Dance"));
        assert_eq!(found.composer.as_deref(), Some("C. Maker"));
        assert_eq!(found.extension, "mei");
        let headless = mei.replace("<note pname=\"c\" oct=\"4\" dur=\"4\"/>", "");
        assert!(
            read("dance.mei", headless.as_bytes())
                .unwrap_err()
                .contains("no notes")
        );
    }

    #[test]
    fn midi_gives_the_name_of_its_track() {
        let found = read("tune.MID", &midi(Some("A tune"), true)).unwrap();
        assert_eq!(found.kind, Kind::Midi);
        assert!(!found.kind.engraved());
        assert_eq!(found.title.as_deref(), Some("A tune"));
        assert_eq!(found.composer, None);
        assert_eq!(found.extension, "mid");
        assert_eq!(read("tune.mid", &midi(None, true)).unwrap().title, None);
    }

    #[test]
    fn midi_with_no_notes_or_no_header_is_refused() {
        let why = read("tune.mid", &midi(Some("x"), false)).unwrap_err();
        assert!(why.contains("no notes"), "{why}");
        let why = read("tune.mid", b"not midi at all").unwrap_err();
        assert!(why.contains("MIDI header"), "{why}");
        let mut large = midi(None, true);
        large.resize(MAX_MIDI + 1, 0);
        let why = read("tune.mid", &large).unwrap_err();
        assert!(why.contains("too large"), "{why}");
    }

    #[test]
    fn a_compressed_musicxml_is_read_through_its_container() {
        use std::io::Write as _;
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        archive
            .start_file("META-INF/container.xml", options)
            .unwrap();
        archive
            .write_all(
                br#"<container><rootfiles><rootfile full-path="inner/score.xml"/></rootfiles></container>"#,
            )
            .unwrap();
        archive.start_file("inner/score.xml", options).unwrap();
        archive.write_all(MUSICXML.as_bytes()).unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        let read = read("song.mxl", &bytes).unwrap();
        assert_eq!(read.kind, Kind::MusicXml);
        assert_eq!(read.title.as_deref(), Some("Little Song"));
        assert_eq!(read.extension, "musicxml");
    }

    /// A compressed MusicXML of this score, with its container.
    fn mxl(score: &[u8]) -> Vec<u8> {
        let container =
            br#"<container><rootfiles><rootfile full-path="score.xml"/></rootfiles></container>"#;
        mxl_of(container, score)
    }

    fn mxl_of(container: &[u8], score: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, content) in [("META-INF/container.xml", container), ("score.xml", score)] {
            archive.start_file(name, options).unwrap();
            archive.write_all(content).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn an_untrusted_score_is_kept_out_of_its_archive() {
        let (read, kept) = read_untrusted("a.mxl", &mxl(MUSICXML.as_bytes())).unwrap();
        assert_eq!(read.extension, "musicxml");
        assert_eq!(kept, MUSICXML.as_bytes());
        let (read, kept) = read_untrusted("a.mid", &midi(None, true)).unwrap();
        assert_eq!((read.extension, kept), ("mid", midi(None, true)));
    }

    #[test]
    fn an_untrusted_score_is_bounded_once_unpacked() {
        // Blanks, which weigh next to nothing packed.
        let blanks = " ".repeat(DOWNLOADED.bytes as usize);
        let bomb = mxl(MUSICXML
            .replace("<part-list>", &format!("{blanks}<part-list>"))
            .as_bytes());
        assert!(bomb.len() < 1024 * 1024);
        let why = read_untrusted("a.mxl", &bomb).unwrap_err();
        assert!(why.contains("too large once unpacked"), "{why}");
        assert!(read_untrusted("a.mxl", b"plain text").is_err());
    }

    #[test]
    fn an_untrusted_score_with_entities_too_many_nodes_or_too_deep_is_refused() {
        let entity = MUSICXML.replace("partwise.dtd\">", "partwise.dtd\" [<!ENTITY a \"aaaa\">]>");
        assert!(entity.contains("ENTITY"));
        for (name, bytes) in [
            ("a.musicxml", entity.clone().into_bytes()),
            ("a.mxl", mxl(entity.as_bytes())),
        ] {
            let why = read_untrusted(name, &bytes).unwrap_err();
            assert!(why.contains("entities"), "{why}");
        }
        let with = |inside: String| {
            let text = MUSICXML.replace("<part-list>", &format!("{inside}<part-list>"));
            read_untrusted("a.musicxml", text.as_bytes())
        };
        assert!(with("<a/>".repeat(1_000)).is_ok());
        assert!(with("<a/>".repeat(DOWNLOADED.nodes as usize)).is_err());
        let deep = |depth: usize| with("<a>".repeat(depth) + &"</a>".repeat(depth));
        assert!(deep(90).is_ok());
        let why = deep(200).unwrap_err();
        assert!(why.contains("too deep"), "{why}");
    }

    #[test]
    fn an_imported_archive_that_unpacks_to_too_much_leaves_the_library_as_it_was() {
        let home = tempfile::tempdir().unwrap();
        let library = crate::library::Library::at(home.path().join("library"));
        let import = |name: &str, bytes: &[u8]| {
            let file = home.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            library.import(&file).map_err(|error| error.to_string())
        };
        let piece = import("ordinary.mxl", &mxl(MUSICXML.as_bytes())).unwrap();
        let kept = std::fs::read(library.file(&piece)).unwrap();
        assert_eq!(kept, MUSICXML.as_bytes(), "out of its archive");
        let again = import("again.mxl", &mxl(MUSICXML.as_bytes())).unwrap_err();
        assert!(again.contains("already in the library"), "{again}");
        let before = library.list();
        assert_eq!(before.len(), 1);

        let with = |inside: String| {
            let score = MUSICXML.replace("<part-list>", &format!("{inside}<part-list>"));
            mxl(score.as_bytes())
        };
        let ten: String = (0..10).map(|n| format!(" a{n}=''")).collect();
        let entity = MUSICXML.replace("partwise.dtd\">", "partwise.dtd\" [<!ENTITY a \"aaaa\">]>");
        let many: String = (0..1_001).map(|n| format!(" a{n}=''")).collect();
        let container = format!(
            "<container><rootfiles>{}<rootfile full-path=\"score.xml\"/></rootfiles></container>",
            "<a/>".repeat(100_000)
        );
        let refused = [
            ("blanks", with(" ".repeat(MAX_BYTES as usize)), "too large"),
            ("elements", with("<a/>".repeat(4_000_000)), "too many"),
            (
                "attributes",
                with(format!("<a{ten}/>").repeat(400_000)),
                "too many",
            ),
            ("one element", with(format!("<a{many}/>")), "too many"),
            (
                "namespaces",
                with("<a xmlns:z=''/>".repeat(1_001)),
                "too many",
            ),
            (
                "depth",
                with("<a>".repeat(200) + &"</a>".repeat(200)),
                "too deep",
            ),
            ("entity", mxl(entity.as_bytes()), "entities"),
            (
                "container",
                mxl_of(container.as_bytes(), MUSICXML.as_bytes()),
                "too large",
            ),
        ];
        let mut wrong = Vec::new();
        for (name, bytes, why) in refused {
            assert!(bytes.len() < 1024 * 1024, "{name}: {}", bytes.len());
            match import(&format!("{name}.mxl"), &bytes) {
                Err(said) if said.contains(why) => {}
                other => wrong.push((name, other)),
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(library.list(), before);
    }

    #[test]
    fn an_mxl_that_is_no_archive_or_holds_no_score_is_refused() {
        let why = read("a.mxl", b"plain text").unwrap_err();
        assert!(why.contains("not a zip archive"), "{why}");
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("notes.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        let why = read("a.mxl", &bytes).unwrap_err();
        assert!(why.contains("no MusicXML score"), "{why}");
    }

    #[test]
    fn other_extensions_are_refused_with_what_is_read() {
        let why = read("scan.pdf", b"%PDF").unwrap_err();
        assert!(why.contains(".pdf") && why.contains(".mxl"), "{why}");
        let why = read("README", b"x").unwrap_err();
        assert!(why.contains("no extension"), "{why}");
    }
}
