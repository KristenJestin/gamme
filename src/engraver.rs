//! The engraver: what Verovio makes of a score, each score in a process of its own
//! (`score_process.rs`), Verovio's resources unpacked once into the cache folder.
//!
//! [`Engraver`] is what the window asks; [`engrave_here`] is what that process does. Its toolkit is
//! made on Verovio's own bridge (`crates/verovio-sys`), pointed at
//! `$XDG_CACHE_HOME/gamme/verovio-<version>`.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use base64::Engine as _;
use midly::num::{u24, u28};
use midly::{MetaMessage, Smf, Timing, TrackEvent, TrackEventKind};
use resvg::usvg::roxmltree;
use serde::{Deserialize, Serialize};
use verovio_sys::ffi;

use crate::piece_file::Kind;
use crate::score_process::{self, Fault, Left, Limits};
use crate::timeline::Written;

/// Verovio's layout: pages 2200 units wide drawn at half size, systems broken to fit, each page
/// as tall as what it holds, and no footer of Verovio's own.
const LAYOUT: &str = r#"{"pageWidth": 2200, "adjustPageHeight": true, "scale": 50, "breaks": "auto", "footer": "none"}"#;

/// How a few bars are read: with no layout of the whole piece, which nothing would show, and without
/// its title.
const BARS_READ: &str = r#"{"breaks": "none", "header": "none"}"#;

/// How they are laid out, over [`LAYOUT`]: from one side of the page to the other, unless they would be
/// drawn more than six times as wide as they need (a bar alone), and without the number of their first
/// one, which only a 64th bar keeps: the page says it in words.
const BARS_LAYOUT: &str = r#"{"breaks": "auto", "minLastJustification": 0.15, "mnumInterval": 64}"#;

/// The most bars engraved apart: more than a line of the page holds.
const MOST_BARS: usize = 12;

/// What of a score is engraved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// All its pages, as the play screen shows them.
    #[default]
    Pages,
    /// These bars alone, in the order of play: a page whose first line has as many of the first ones as
    /// it holds, evenly wide. A bar that is not written after the one before it, and those that follow,
    /// are left out.
    Bars(Range<usize>),
    /// The same on a page this wide, in Verovio's units (twice those of the page drawn).
    Wide { bars: Range<usize>, width: u32 },
}

/// The text a score was engraved from, and what it is.
pub type Source = Arc<(Kind, String)>;

/// Written last in a resource folder: a folder without it was never finished.
const UNPACKED: &str = ".unpacked";

pub type Result<T> = std::result::Result<T, String>;

/// A piece as Verovio engraved it: its pages, and when each of its notes and measures sounds.
#[derive(Serialize, Deserialize)]
pub struct Engraved {
    /// Each page as SVG, in order.
    pub pages: Vec<String>,
    /// The timemap, its ids those of the engraved elements: a repeat played through names the
    /// notes and measures it plays again by their copies' ids, mapped back here.
    #[serde(with = "exact")]
    pub events: Vec<Event>,
    /// Each measure's number as the score prints it (its `@n`), by the measure's id.
    pub numbers: HashMap<String, String>,
    /// The piece as Verovio plays it, a Standard MIDI File: one track per staff (track n for
    /// staff n), ties joined, repeats played through. Its tempi, and the times of `events`, are
    /// Verovio's but for a piece whose tempo changes inside a measure ([`follow_tempi`]).
    pub midi: Vec<u8>,
    /// What each engraved note is written as, by its id: what the timeline finds the notes of
    /// the MIDI by (`timeline.rs`). Read from Verovio's MEI of the piece: its SVG would say it
    /// with `svgAdditionalAttribute`, but Verovio's names of elements are kept per thread, and
    /// only the main thread's are filled.
    pub written: HashMap<String, Written>,
    /// The finger the score writes on each engraved note, 1 (the thumb) to 5, by the note's id; a
    /// note without one is not there.
    pub fingers: HashMap<String, u8>,
    /// How each engraved note is spelled, by its id: what `warm_up.rs` reads.
    pub spelled: HashMap<String, Spelled>,
    /// The slurs and the phrases (MEI's own mark) of the score, in its order: the ids of the notes
    /// each starts and ends on. Which of them mark a phrase is said by `passages.rs`.
    pub slurs: Vec<(String, String)>,
    /// What it was engraved from, for a few bars of it to be engraved again: put there by who asked,
    /// not by the process.
    #[serde(skip)]
    pub source: Option<Source>,
}

/// A note's letter and accidental, as its score writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spelled {
    /// 0 (C) to 6 (B).
    pub letter: u8,
    /// How many keys its accidental moves it, -2 to 2.
    pub alter: i8,
    /// Whether the accidental is written on the note itself.
    pub written: bool,
    /// Whether it is drawn on another staff than its own.
    pub crossed: bool,
}

/// A moment of the timemap.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Event {
    /// Milliseconds from the start, at the piece's own tempo.
    pub tstamp: f64,
    /// Quarter notes from the start, whatever the tempo.
    #[serde(default)]
    pub qstamp: f64,
    /// The notes that start here.
    #[serde(default)]
    pub on: Vec<String>,
    /// The notes that stop here.
    #[serde(default)]
    pub off: Vec<String>,
    /// The measure that starts here.
    #[serde(rename = "measureOn")]
    pub measure_on: Option<String>,
}

/// The events as they go from a process to another: their times bit for bit, as a decimal number may
/// come back a hair away.
mod exact {
    use serde::{Deserialize as _, Deserializer, Serializer};

    use super::Event;

    type Sent = (u64, u64, Vec<String>, Vec<String>, Option<String>);

    pub fn serialize<S: Serializer>(events: &[Event], to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(events.iter().map(|event| {
            let times = (event.tstamp.to_bits(), event.qstamp.to_bits());
            (times.0, times.1, &event.on, &event.off, &event.measure_on)
        }))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Event>, D::Error> {
        let sent = Vec::<Sent>::deserialize(from)?.into_iter();
        Ok(sent
            .map(|(tstamp, qstamp, on, off, measure_on)| Event {
                tstamp: f64::from_bits(tstamp),
                qstamp: f64::from_bits(qstamp),
                on,
                off,
                measure_on,
            })
            .collect())
    }
}

/// Engraves scores, each in a process of its own.
pub struct Engraver {
    cache: Option<PathBuf>,
}

impl Engraver {
    /// Verovio's resources are in `cache`, unpacked there at the first piece: no piece, no process
    /// and nothing written.
    pub fn start(cache: Option<PathBuf>) -> Self {
        Self { cache }
    }

    /// Engraves a score that was read and checked already as `kind` (`library.rs`): its
    /// text and not its file, for Verovio to open nothing by itself, an archive least of all. Blocks
    /// until it is done: call it off the main thread.
    #[cfg(test)]
    pub fn engrave_score(&self, kind: Kind, score: String) -> Result<Engraved> {
        self.engrave_until(kind, score, &Left::default())
    }

    /// The same, given up once the piece is `left`.
    pub fn engrave_until(&self, kind: Kind, score: String, left: &Left) -> Result<Engraved> {
        let mut engraved = self
            .draw(kind, &score, left)
            .unwrap_or_else(|fault| Err(fault.to_string()))?;
        engraved.source = Some(Arc::new((kind, score)));
        Ok(engraved)
    }

    /// The same, a fault of the process told from the refusal of the score.
    pub fn draw(
        &self,
        kind: Kind,
        score: &str,
        left: &Left,
    ) -> std::result::Result<Result<Engraved>, Fault> {
        self.draw_as(kind, score, Layout::Pages, left)
    }

    /// The same, laid out otherwise than the play screen's pages.
    pub fn draw_as(
        &self,
        kind: Kind,
        score: &str,
        layout: Layout,
        left: &Left,
    ) -> std::result::Result<Result<Engraved>, Fault> {
        score_process::engrave(
            score_process::again(),
            Limits::default(),
            self.cache.as_deref(),
            (kind, score, layout),
            left,
        )
    }

    /// The same for a file of the tests' own.
    #[cfg(test)]
    pub fn engrave(&self, piece: &Path) -> Result<Engraved> {
        let kind = match piece.extension().is_some_and(|it| it == "mei") {
            true => Kind::Mei,
            false => Kind::MusicXml,
        };
        self.engrave_score(kind, std::fs::read_to_string(piece).unwrap())
    }
}

/// The window's engraver.
pub fn shared() -> &'static Engraver {
    static SHARED: OnceLock<Engraver> = OnceLock::new();
    SHARED.get_or_init(|| Engraver::start(crate::paths::cache()))
}

/// Engraves a score in this very process, which a fault of Verovio's ends: that of the score alone.
pub fn engrave_here(
    cache: Option<&Path>,
    kind: Kind,
    score: &str,
    layout: &Layout,
) -> Result<Engraved> {
    let mut toolkit = Toolkit::new(cache)?;
    match layout {
        Layout::Pages => toolkit.engrave(kind, score),
        Layout::Bars(bars) => toolkit.engrave_bars(kind, score, bars.clone(), BARS_LAYOUT),
        Layout::Wide { bars, width } => {
            // Even a bar alone goes from one side to the other.
            let layout = serde_json::json!({
                "breaks": "auto", "minLastJustification": 0.0, "mnumInterval": 64, "pageWidth": width,
            });
            toolkit.engrave_bars(kind, score, bars.clone(), &layout.to_string())
        }
    }
}

struct Toolkit(cxx::UniquePtr<ffi::Toolkit>);

impl Toolkit {
    fn new(cache: Option<&Path>) -> Result<Self> {
        let cache = cache.ok_or("no cache folder: HOME is not set")?;
        // Without its fonts: they are read from the resources, once they are in place.
        let mut inner = ffi::new_toolkit(false);
        if inner.is_null() {
            return Err("Verovio did not start".into());
        }
        let resources = unpack(cache, &ffi::get_version(&inner))
            .map_err(|error| format!("cannot unpack Verovio's resources: {error}"))?;
        let path = resources
            .to_str()
            .ok_or("the cache folder's path is not UTF-8")?;
        if !ffi::set_resource_path(inner.pin_mut(), path) {
            return Err(format!("Verovio cannot read its resources in {path}"));
        }
        if !ffi::set_options(inner.pin_mut(), LAYOUT) {
            return Err("Verovio refused its layout".into());
        }
        Ok(Self(inner))
    }

    /// Has Verovio read the score, and says how many pages it has.
    fn read(&mut self, kind: Kind, score: &str) -> Result<i32> {
        let format = match kind {
            Kind::MusicXml => "musicxml",
            Kind::Mei => "mei",
            Kind::Midi => return Err("A MIDI file has no score to engrave".into()),
        };
        // Verovio does not know a text that starts with a byte order mark.
        let mut score = score.strip_prefix('\u{feff}').unwrap_or(score);
        if kind == Kind::Mei {
            // Verovio takes what comes first in an MEI file, a comment even, for its root element.
            score = &score[document(score)?.root_element().range().start..];
        }
        let tk = &mut self.0;
        // Said each time, never left to Verovio to guess by how the text starts: it could take it
        // for a format nothing here checked it as.
        if !ffi::set_input_from(tk.pin_mut(), format)
            || !ffi::load_data(tk.pin_mut(), score).map_err(unread)?
        {
            return Err("Verovio cannot read this score".into());
        }
        // Verovio aborts the process when it is asked to draw a piece with no page.
        let count = ffi::page_count(tk.pin_mut()).map_err(unread)?;
        if count <= 0 {
            return Err("This score has nothing to engrave".into());
        }
        Ok(count)
    }

    /// The timemap of the score read, its ids those of the engraved elements.
    fn events(&mut self) -> Result<Vec<Event>> {
        let tk = &mut self.0;
        let timemap =
            ffi::render_to_timemap(tk.pin_mut(), r#"{"includeMeasures": true}"#).map_err(unread)?;
        let mut events: Vec<Event> = serde_json::from_str(&timemap)
            .map_err(|error| format!("Verovio's timemap cannot be read: {error}"))?;
        let mut notated: HashMap<String, String> = HashMap::new();
        for event in &mut events {
            let ids = event.on.iter_mut().chain(&mut event.off);
            for id in ids.chain(&mut event.measure_on) {
                let original = match notated.get(id.as_str()) {
                    Some(original) => original.clone(),
                    None => {
                        let original =
                            ffi::get_notated_id_for_element(tk.pin_mut(), id).map_err(unread)?;
                        notated.insert(id.clone(), original.clone());
                        original
                    }
                };
                if !original.is_empty() {
                    *id = original;
                }
            }
        }
        Ok(events)
    }

    /// [`Engraved::numbers`], for the measures of `events`.
    fn numbers(&mut self, events: &[Event]) -> Result<HashMap<String, String>> {
        let tk = &mut self.0;
        let mut numbers = HashMap::new();
        for id in events.iter().filter_map(|event| event.measure_on.as_ref()) {
            if numbers.contains_key(id) {
                continue;
            }
            let attributes = ffi::get_element_attr(tk.pin_mut(), id).map_err(unread)?;
            let number = serde_json::from_str::<HashMap<String, serde_json::Value>>(&attributes)
                .ok()
                .and_then(|mut attributes| match attributes.remove("n")? {
                    serde_json::Value::String(n) => Some(n),
                    other => Some(other.to_string()),
                });
            if let Some(number) = number {
                numbers.insert(id.clone(), number);
            }
        }
        Ok(numbers)
    }

    /// [`Layout::Bars`], or [`Layout::Wide`], as `layout` lays it out: a page, and an event for each
    /// bar asked that may be on it, with nothing of its notes.
    fn engrave_bars(
        &mut self,
        kind: Kind,
        score: &str,
        bars: Range<usize>,
        layout: &str,
    ) -> Result<Engraved> {
        const NO_BARS: &str = "These bars cannot be drawn apart";
        if !ffi::set_options(self.0.pin_mut(), BARS_READ) {
            return Err("Verovio refused its layout".into());
        }
        self.read(kind, score)?;
        let played: Vec<Event> = self
            .events()?
            .into_iter()
            .filter(|event| event.measure_on.is_some())
            .map(|event| Event {
                on: Vec::new(),
                off: Vec::new(),
                ..event
            })
            .collect();
        let asked = played.get(bars).ok_or(NO_BARS)?;
        let mei = ffi::get_mei(self.0.pin_mut(), "{}").map_err(unread)?;
        let mei = document(&mei)?;
        let written: HashMap<&str, usize> = mei
            .descendants()
            .filter(|node| node.tag_name().name() == "measure")
            .filter_map(|node| node.attribute((XML, "id")))
            .enumerate()
            .map(|(at, id)| (id, at))
            .collect();
        let place = |event: &Event| written.get(event.measure_on.as_deref()?).copied();
        let follows = |pair: &&[Event]| {
            place(&pair[0]).is_some_and(|before| place(&pair[1]) == Some(before + 1))
        };
        let count = 1 + asked.windows(2).take_while(follows).count();
        let events = asked.get(..count.min(MOST_BARS)).ok_or(NO_BARS)?.to_vec();
        let id = |event: Option<&Event>| event.and_then(|event| event.measure_on.clone());
        let (first, last) = id(events.first()).zip(id(events.last())).ok_or(NO_BARS)?;
        let numbers = self.numbers(&events)?;

        let tk = &mut self.0;
        let selection = serde_json::json!({"start": &first, "end": last}).to_string();
        if !ffi::set_options(tk.pin_mut(), layout) || !ffi::select(tk.pin_mut(), &selection) {
            return Err(NO_BARS.into());
        }
        ffi::redo_layout(tk.pin_mut(), "{}");
        if ffi::page_count(tk.pin_mut()).map_err(unread)? <= 0 {
            return Err(NO_BARS.into());
        }
        let page = ffi::render_to_svg(tk.pin_mut(), 1, false).map_err(unread)?;
        // A selection Verovio does not find leaves the whole piece.
        if !page.contains(&first) {
            return Err(NO_BARS.into());
        }
        Ok(Engraved {
            pages: vec![page],
            events,
            numbers,
            midi: Vec::new(),
            written: HashMap::new(),
            fingers: HashMap::new(),
            spelled: HashMap::new(),
            slurs: Vec::new(),
            source: None,
        })
    }

    fn engrave(&mut self, kind: Kind, score: &str) -> Result<Engraved> {
        let count = self.read(kind, score)?;
        let tk = &mut self.0;
        let pages = (1..=count)
            .map(|page| ffi::render_to_svg(tk.pin_mut(), page, false).map_err(unread))
            .collect::<Result<_>>()?;
        let mut events = self.events()?;
        let numbers = self.numbers(&events)?;
        let tk = &mut self.0;
        let midi = base64::engine::general_purpose::STANDARD
            .decode(ffi::render_to_midi(tk.pin_mut()).map_err(unread)?.trim())
            .map_err(|error| format!("Verovio's MIDI cannot be read: {error}"))?;
        let mei = ffi::get_mei(tk.pin_mut(), "{}").map_err(unread)?;
        let mei = document(&mei)?;
        let mut tempi = tempi(&mei);
        for of_measure in tempi.of_measure.values_mut() {
            of_measure.retain_mut(|said| {
                let Some(id) = said.id else {
                    return true;
                };
                let mut after = ffi::get_place_of_tempo(id);
                if after.is_nan() {
                    // Of a section played by its copies alone, those have it, each under its name.
                    let copies = ffi::get_expansion_ids_for_element(tk.pin_mut(), id);
                    let copies: Vec<String> = serde_json::from_str(&copies).unwrap_or_default();
                    let mut places = copies.iter().map(|copy| ffi::get_place_of_tempo(copy));
                    after = places.find(|place| !place.is_nan()).unwrap_or(after);
                }
                if matches!(said.place, Place::On) {
                    said.place = Place::After(after);
                }
                // One of a reading left aside is not played.
                !after.is_nan()
            });
        }
        let midi = follow_tempi(&mut events, midi, &tempi)?;
        let (written, spelled) = (written(&mei), spelled(&mei));
        let (fingers, slurs) = (fingers(&mei, &events, &written), slurs(&mei));
        Ok(Engraved {
            pages,
            events,
            numbers,
            midi,
            written,
            fingers,
            spelled,
            slurs,
            source: None,
        })
    }
}

/// What is said of a score Verovio threw an exception on.
fn unread(error: cxx::Exception) -> String {
    format!("Verovio cannot read this score ({error})")
}

/// The namespace of an MEI element's `xml:id`.
const XML: &str = "http://www.w3.org/XML/1998/namespace";

fn document(mei: &str) -> Result<roxmltree::Document<'_>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(mei, options)
        .map_err(|error| format!("Verovio's MEI cannot be read: {error}"))
}

/// The `@n` of the staff something of an MEI document is written on.
fn staff_of(node: roxmltree::Node) -> Option<u16> {
    let mut above = node.ancestors();
    let staff = above.find(|above| above.tag_name().name() == "staff")?;
    staff.attribute("n")?.parse().ok()
}

/// The name [`Engraved::written`] has a note by on a staff it is not written on, but played on: with a
/// blank, which no id has.
pub fn on_staff(id: &str, staff: usize) -> String {
    format!("{id} {staff}")
}

/// Each note of an MEI document, by its id: the `@n` of its staff, and the key it is played on, as
/// Verovio's MIDI has it. Those of a beam that is stood for on another staff are there too
/// ([`on_staff`]).
fn written(document: &roxmltree::Document) -> HashMap<String, Written> {
    let octaves = octaves(document);
    let mut written = HashMap::new();
    for note in document
        .descendants()
        .filter(|node| node.tag_name().name() == "note")
    {
        let Some(id) = note.attribute((XML, "id")) else {
            continue;
        };
        let Some(staff) = staff_of(note) else {
            continue;
        };
        let key = note
            .attribute("pname")
            .zip(note.attribute("oct.ges").or(note.attribute("oct")))
            .and_then(|(pname, oct)| Written::key(pname, oct))
            .and_then(|key| key.checked_add_signed(alteration(&note)));
        let octave = octaves.get(id).copied().unwrap_or(0);
        written.insert(id.to_owned(), Written { staff, key, octave });
    }
    stood_for(document, &mut written);
    written
}

/// Adds to `written` the notes of the beams and the tuplets that others stand for (`@sameas`) on another
/// staff: they are played there, by its hand.
fn stood_for(document: &roxmltree::Document, written: &mut HashMap<String, Written>) {
    let groups = document
        .descendants()
        .filter(|node| matches!(node.tag_name().name(), "beam" | "fTrem" | "tuplet"));
    let standing: Vec<_> = groups
        .clone()
        .filter(|group| group.has_attribute("sameas"))
        .collect();
    if standing.is_empty() {
        return;
    }
    let mut named = HashMap::new();
    for group in groups {
        if let Some(id) = group.attribute((XML, "id")) {
            named.entry(id).or_insert(group);
        }
    }
    let what = |node: roxmltree::Node| {
        let link = node.attribute("sameas")?;
        named.get(link.rsplit('#').next()?).copied()
    };
    // Each is looked into once for a staff, whatever leads to it.
    let mut seen = HashSet::new();
    for one in standing {
        let Some(staff) = staff_of(one) else {
            continue;
        };
        let mut left = Vec::from_iter(what(one));
        while let Some(group) = left.pop() {
            if !seen.insert((staff, group.id())) {
                continue;
            }
            for below in group.descendants() {
                left.extend(what(below));
                let id = below.attribute((XML, "id"));
                let of = id.and_then(|id| Some((id, *written.get(id)?)));
                if let Some((id, of)) = of.filter(|(_, of)| of.staff != staff) {
                    let there = Written { staff, ..of };
                    written.insert(on_staff(id, usize::from(staff)), there);
                }
            }
        }
    }
}

/// How each note of an MEI document is spelled, by its id.
fn spelled(document: &roxmltree::Document) -> HashMap<String, Spelled> {
    let notes = document
        .descendants()
        .filter(|node| node.tag_name().name() == "note");
    notes
        .filter_map(|note| {
            let letter = "cdefgab".find(note.attribute("pname")?)? as u8;
            // The staff a note is moved to is said on it, its chord or its beam.
            let crossed = note
                .ancestors()
                .take_while(|above| above.tag_name().name() != "staff")
                .any(|above| above.has_attribute("staff"));
            let spelled = Spelled {
                letter,
                alter: alteration(&note),
                written: accidental(&note, "accid").is_some(),
                crossed,
            };
            Some((note.attribute((XML, "id"))?.to_owned(), spelled))
        })
        .collect()
}

/// How many keys an 8va (8vb, 15ma) may move each note that does not say it itself (`@oct.ges`), by
/// the note's id. Verovio plays such a line, but writes it on the notes of a MusicXML file only.
///
/// As Verovio, it moves one layer of its staff, throughout: in the measure it starts in, the first
/// when it is above, the last when below. Of a chord it moves all the notes. One placed on beats (`@tstamp`) rather than on notes may move any note of its measures:
/// `timeline.rs` tells which it does by what is played.
fn octaves<'a>(document: &'a roxmltree::Document) -> HashMap<&'a str, i8> {
    fn named(name: &'static str) -> impl Fn(&roxmltree::Node) -> bool {
        move |node| node.tag_name().name() == name
    }
    fn id<'a>(node: roxmltree::Node<'a, '_>) -> Option<&'a str> {
        node.attribute((XML, "id"))
    }
    /// Its place in the document's order.
    fn place(node: roxmltree::Node) -> usize {
        node.id().get_usize()
    }
    /// The chord of a note in one, or itself.
    fn whole<'a, 'input>(node: roxmltree::Node<'a, 'input>) -> roxmltree::Node<'a, 'input> {
        node.ancestors().find(named("chord")).unwrap_or(node)
    }
    struct Layer<'a> {
        place: usize,
        staff: Option<&'a str>,
        n: Option<&'a str>,
        /// The place and the id of those of its notes a line may move.
        notes: Vec<(usize, &'a str)>,
    }
    let mut moved = HashMap::new();
    let lines: Vec<_> = document.descendants().filter(named("octave")).collect();
    if lines.is_empty() {
        return moved;
    }
    // Read once for all the lines: a score may have a thousand of them (`piece_file.rs`).
    let mut nodes = HashMap::new();
    let mut measures = HashMap::new();
    let mut layers: Vec<Vec<Layer>> = Vec::new();
    for node in document.descendants() {
        if let Some(id) = id(node) {
            nodes.entry(id).or_insert(node);
        }
        if named("measure")(&node) {
            measures.insert(place(node), layers.len());
            let of_measure = node.descendants().filter(named("layer"));
            let read = of_measure.map(|layer| Layer {
                place: place(layer),
                staff: layer
                    .ancestors()
                    .find(named("staff"))
                    .and_then(|above| above.attribute("n")),
                n: layer.attribute("n"),
                notes: layer
                    .descendants()
                    .filter(named("note"))
                    .filter(|note| note.attribute("oct.ges").is_none())
                    .filter_map(|note| Some((place(note), id(note)?)))
                    .collect(),
            });
            layers.push(read.collect());
        }
    }
    let measure_of = |node: roxmltree::Node| {
        let measure = node.ancestors().find(named("measure"))?;
        measures.get(&place(measure)).copied()
    };
    for line in lines {
        let end_on = |name: &str| {
            let wanted = line.attribute(name)?.strip_prefix('#')?;
            nodes.get(wanted).copied()
        };
        let (start, end) = (end_on("startid").map(whole), end_on("endid").map(whole));
        let staff = line.attribute("staff").or_else(|| {
            let staff = start?.ancestors().find(named("staff"))?;
            staff.attribute("n")
        });
        let below = line.attribute("dis.place") == Some("below");
        let keys = match line.attribute("dis") {
            Some("8") => 12,
            Some("15") => 24,
            Some("22") => 36,
            _ => continue,
        };
        let (Some(staff), Some(first)) = (staff, measure_of(line)) else {
            continue;
        };
        // "1m+3": the third beat of the next measure.
        let after = || {
            let (measures, _) = line.attribute("tstamp2")?.split_once('m')?;
            measures.trim().parse::<usize>().ok()
        };
        let last = end
            .and_then(measure_of)
            .unwrap_or_else(|| first.saturating_add(after().unwrap_or(0)));
        // The `@n` of its layer, once found.
        let mut voice: Option<Option<&str>> = None;
        for measure in layers.iter().take(last.saturating_add(1)).skip(first) {
            let mut of_staff = measure.iter().filter(|layer| layer.staff == Some(staff));
            let layer = match voice {
                None if below => of_staff.next_back(),
                None => of_staff.next(),
                Some(n) => of_staff.find(|layer| layer.n == n),
            };
            let Some(layer) = layer else {
                continue;
            };
            voice = Some(layer.n);
            // A line that starts or ends on a note of another layer is held to its measures.
            let here =
                |node: &roxmltree::Node| node.ancestors().any(|above| place(above) == layer.place);
            let from = start.filter(here).map_or(0, place);
            let to = end
                .filter(here)
                .and_then(|end| end.descendants().next_back())
                .map_or(usize::MAX, place);
            for &(at, id) in &layer.notes {
                if (from..=to).contains(&at) {
                    moved.insert(id, if below { -keys } else { keys });
                }
            }
        }
    }
    moved
}

/// How many keys the accidental of an MEI note moves it, by its sound (`@accid.ges`: a key
/// signature's, or one before it in the measure) or else as written on it.
fn alteration(note: &roxmltree::Node) -> i8 {
    match accidental(note, "accid.ges").or(accidental(note, "accid")) {
        Some("s") => 1,
        Some("ss" | "x") => 2,
        Some("f") => -1,
        Some("ff") => -2,
        _ => 0,
    }
}

/// What a note, or the accidental in it, says as `name`.
fn accidental<'a>(note: &roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    note.descendants()
        .filter(|node| matches!(node.tag_name().name(), "note" | "accid"))
        .find_map(|node| node.attribute(name))
}

/// The finger written on each note of an MEI document, by the note's id. Verovio puts each
/// `<fingering>` of a MusicXML file on its own note, a chord's too.
///
/// The only text of a chord, on one of its notes or on it as a whole, is all its notes' when it has
/// as many lines ([`by_line`]). Any other several fingerings on a note, or one of several lines, are
/// a change of finger, as "3-2" is: the first is the one that strikes it.
///
/// Nothing is guessed: any other fingering put on a chord as a whole, or on a beat, is on no note in
/// particular, and is left out. So are several fingerings, or one of several lines, when a note of
/// the chord has none, or one that another voice of the staff strikes at the same moment: one of them
/// may be that note's. Verovio gives both alike, without MusicXML's `@substitution`.
fn fingers(
    document: &roxmltree::Document,
    events: &[Event],
    written: &HashMap<String, Written>,
) -> HashMap<String, u8> {
    let named = |name: &'static str| {
        document
            .descendants()
            .filter(move |node| node.tag_name().name() == name)
    };
    let notes: HashSet<&str> = named("note")
        .filter_map(|note| note.attribute((XML, "id")))
        .collect();
    // How many fingers each note has too.
    let mut found: HashMap<&str, (u8, usize)> = HashMap::new();
    // The texts on each note, or on a chord as a whole.
    let mut texts: HashMap<&str, Vec<String>> = HashMap::new();
    for fing in named("fing") {
        let on = fing
            .attribute("startid")
            .and_then(|id| id.strip_prefix('#'));
        let note = on.filter(|id| notes.contains(id));
        let text: String = fing
            .descendants()
            .filter_map(|node| match node.tag_name().name() {
                // Two fingers, each on its line, are not one number.
                "lb" => Some("\n"),
                _ => node.text().filter(|_| node.is_text()),
            })
            .collect();
        if let Some((note, finger)) = note.zip(finger(&text)) {
            let several = text.lines().filter(|line| !line.trim().is_empty()).count();
            found.entry(note).or_insert((finger, 0)).1 += several;
        }
        if let Some(on) = on {
            texts.entry(on).or_default().push(text);
        }
    }
    // The notes that fingers written together are given to: a chord's, or one that has several.
    let mut stacked: Vec<Vec<&str>> = Vec::new();
    for chord in named("chord") {
        let notes: Vec<&str> = chord
            .descendants()
            .filter(|node| node.tag_name().name() == "note")
            .filter_map(|note| note.attribute((XML, "id")))
            .collect();
        let mut own = notes
            .iter()
            .copied()
            .chain(chord.attribute((XML, "id")))
            .filter_map(|id| texts.get(id))
            .flatten();
        if let (Some(text), None) = (own.next(), own.next())
            && let Some(fingers) = by_line(text, &notes, written)
        {
            found.extend(fingers.map(|(note, finger)| (note, (finger, 1))));
            stacked.push(notes);
            continue;
        }
        if notes.iter().any(|note| !found.contains_key(note)) {
            for note in &notes {
                if found.get(note).is_some_and(|&(_, several)| several > 1) {
                    found.remove(note);
                }
            }
        }
    }
    let changes = found.iter().filter(|(_, (_, several))| *several > 1);
    stacked.extend(changes.map(|(&note, _)| vec![note]));
    if !stacked.is_empty() {
        let mut struck: HashMap<&str, &Event> = HashMap::new();
        for event in events {
            for note in &event.on {
                struck.entry(note).or_insert(event);
            }
        }
        let staff = |note: &str| written.get(note).map(|it| it.staff);
        // All are looked at before any is taken away: two may be beside each other.
        stacked.retain(|notes| {
            let together = notes.iter().filter_map(|note| struck.get(note));
            together
                .flat_map(|event| &event.on)
                .any(|other| !found.contains_key(other.as_str()) && staff(other) == staff(notes[0]))
        });
        for note in stacked.iter().flatten() {
            found.remove(note);
        }
    }
    found
        .into_iter()
        .map(|(note, (finger, _))| (note.to_owned(), finger))
        .collect()
}

/// The fingers of a chord written as one text of several lines, each with its note: the top line is
/// the highest note's, and so on down. None when there are not as many fingers as notes, or when they
/// are in no order a hand has, from its thumb or to it.
fn by_line<'a>(
    text: &str,
    notes: &[&'a str],
    written: &HashMap<String, Written>,
) -> Option<impl Iterator<Item = (&'a str, u8)> + use<'a>> {
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    // One finger a line: "3-2" would be two.
    let alone = |line: &str| {
        let line = line.trim_matches(|c: char| c.is_whitespace() || "()[]".contains(c));
        finger(line).filter(|_| line.len() == 1)
    };
    let fingers: Vec<u8> = lines.map(alone).collect::<Option<_>>()?;
    let keys = notes
        .iter()
        .map(|&note| Some((written.get(note)?.key?, note)));
    let mut from_the_top: Vec<(u8, &'a str)> = keys.collect::<Option<_>>()?;
    from_the_top.sort_unstable_by(|a, b| b.cmp(a));
    let in_order = fingers.is_sorted() || fingers.is_sorted_by(|a, b| a >= b);
    // Two notes on one key have no order.
    let apart = from_the_top.is_sorted_by(|a, b| a.0 > b.0);
    let whole = fingers.len() > 1 && fingers.len() == notes.len();
    (whole && in_order && apart)
        .then(|| from_the_top.into_iter().map(|(_, note)| note).zip(fingers))
}

/// The finger a fingering starts with, 1 to 5, in brackets or not ("(3)"); none for anything else
/// ("0", "12", "p").
fn finger(text: &str) -> Option<u8> {
    let mut chars = text
        .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '(' | '['))
        .chars();
    let finger = chars.next()?.to_digit(10)?;
    let whole = !chars.next().is_some_and(|next| next.is_ascii_digit());
    (whole && (1..=5).contains(&finger)).then_some(finger as u8)
}

/// The notes each slur and phrase of an MEI document starts and ends on; a chord is its first
/// note. One placed by beats (`@tstamp`) rather than on notes is left out.
fn slurs(document: &roxmltree::Document) -> Vec<(String, String)> {
    let note_of: HashMap<&str, &str> = document
        .descendants()
        .filter(|node| matches!(node.tag_name().name(), "note" | "chord"))
        .filter_map(|node| {
            let note = node
                .descendants()
                .find(|below| below.tag_name().name() == "note")?;
            Some((node.attribute((XML, "id"))?, note.attribute((XML, "id"))?))
        })
        .collect();
    document
        .descendants()
        .filter(|node| matches!(node.tag_name().name(), "slur" | "phrase"))
        .filter_map(|slur| {
            let note = |end: &str| {
                let id = slur.attribute(end)?.strip_prefix('#')?;
                note_of.get(id).map(|&note| note.to_owned())
            };
            Some((note("startid")?, note("endid")?))
        })
        .collect()
}

/// The tempi an MEI document says, in quarter notes a minute.
struct Tempi<'a> {
    /// The one said before any measure.
    first: Option<f64>,
    /// Those of each measure, by its id, in the document's order.
    of_measure: HashMap<&'a str, Vec<Said<'a>>>,
}

/// A tempo of a measure.
struct Said<'a> {
    place: Place,
    bpm: f64,
    /// The id of its element, by which Verovio knows whether it is played, and where.
    id: Option<&'a str>,
}

/// Where a tempo of a measure is.
enum Place {
    /// That many quarter notes after the measure's start.
    After(f64),
    /// Where what it is written on is: a note, a rest, a space, a beam. Verovio knows it, a grace note
    /// being at the beat it leads to (#219).
    On,
}

fn tempi<'a>(document: &'a roxmltree::Document) -> Tempi<'a> {
    let number = |node: roxmltree::Node, name: &str| {
        let number: f64 = node.attribute(name)?.trim().parse().ok()?;
        number.is_finite().then_some(number)
    };
    // As Verovio reads one: what is played, or else what is printed ("a dotted quarter = 60").
    let said = |node: roxmltree::Node| {
        let bpm = number(node, "midi.bpm").or_else(|| {
            let dots = number(node, "mm.dots").unwrap_or(0.);
            let unit = number(node, "mm.unit").unwrap_or(4.) / (2. - (-dots).exp2());
            Some(number(node, "mm")? * 4. / unit)
        });
        bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.)
    };
    let mut tempi = Tempi {
        first: None,
        of_measure: HashMap::new(),
    };
    let mut measure = None;
    // One said between two measures: the next one's.
    let mut between = None;
    // The note a beat of the meter is: what `@tstamp` counts, from 1.
    let mut unit = 4.;
    for node in document.descendants() {
        match node.tag_name().name() {
            name @ ("scoreDef" | "staffDef") => {
                unit = number(node, "meter.unit").unwrap_or(unit);
                match (name, measure) {
                    ("scoreDef", None) => tempi.first = said(node).or(tempi.first),
                    ("scoreDef", _) => between = said(node).or(between),
                    _ => {}
                }
            }
            "meterSig" => {
                let within = |name: &str| node.ancestors().find(|it| it.tag_name().name() == name);
                // Not one that a voice alone changes to.
                if within("layer").is_some() {
                    continue;
                }
                let its = match (number(node, "unit"), node.attribute("sym")) {
                    (Some(unit), _) => unit,
                    (None, Some("cut")) => 2.,
                    (None, Some("common")) => 4.,
                    // As Verovio puts a group together (`build.rs` of verovio-sys).
                    (None, _) if within("meterSigGrp").is_some() => 4.,
                    (None, _) => unit,
                };
                // Of several meters, the beats are the shortest ones (3/8 + 2/4), but the first
                // meter's when one may stand for the other (3/4 or 6/8).
                let first = node.prev_sibling_element().is_none();
                unit = match within("meterSigGrp") {
                    Some(_) if first => its,
                    Some(group) if group.attribute("func") == Some("interchanging") => unit,
                    Some(_) => its.max(unit),
                    None => its,
                };
            }
            "measure" => {
                measure = node.attribute((XML, "id"));
                if let Some((measure, bpm)) = measure.zip(between.take()) {
                    let of_measure = tempi.of_measure.entry(measure).or_default();
                    of_measure.push(Said {
                        place: Place::After(0.),
                        bpm,
                        id: None,
                    });
                }
            }
            "tempo" => {
                let (Some(measure), Some(bpm)) = (measure, said(node)) else {
                    continue;
                };
                let id = node.attribute((XML, "id"));
                let place = match (node.attribute("startid").and(id), number(node, "tstamp")) {
                    (Some(_), _) => Place::On,
                    (_, Some(beat)) if unit > 0. => Place::After((beat - 1.) * 4. / unit),
                    _ => Place::After(0.),
                };
                let of_measure = tempi.of_measure.entry(measure).or_default();
                of_measure.push(Said { place, bpm, id });
            }
            _ => {}
        }
    }
    tempi
}

/// Verovio keeps one tempo for a measure, the last one of it, and plays all of the measure at it
/// (#138). A piece with a tempo that changes inside a measure is timed again here, each tempo
/// from where it is written: the times of `events`, and the tempi of the MIDI returned. The place of
/// each note in quarter notes, which both have too, does not depend on the tempo. Any other piece is
/// left exactly as Verovio timed it.
fn follow_tempi(events: &mut [Event], midi: Vec<u8>, tempi: &Tempi) -> Result<Vec<u8>> {
    // Each measure played: its start and its tempi, by their place in it, in quarter notes.
    let mut measures: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    let end = events.last().map_or(0., |event| event.qstamp);
    let starts: Vec<usize> = (0..events.len())
        .filter(|&at| events[at].measure_on.is_some())
        .collect();
    for (index, &at) in starts.iter().enumerate() {
        let next = starts.get(index + 1).copied();
        let of_measure = &events[at..next.unwrap_or(events.len())];
        let start = of_measure[0].qstamp;
        let length = next.map_or(end, |next| events[next].qstamp) - start;
        let id = of_measure[0].measure_on.as_deref().unwrap_or_default();
        let mut marks: Vec<(f64, f64)> = Vec::new();
        for said in tempi.of_measure.get(id).into_iter().flatten() {
            let after = match said.place {
                Place::After(quarters) => quarters,
                // Not asked of Verovio.
                Place::On => 0.,
            };
            // One past the end is the next measure's.
            marks.push((after.min(length).max(0.), said.bpm));
        }
        marks.sort_by(|a, b| a.0.total_cmp(&b.0));
        measures.push((start, marks));
    }
    // Less than half a tick is the rounding of a place.
    let inside = |after: f64| after > 1. / 240.;
    let mut marks = measures.iter().flat_map(|(_, marks)| marks);
    if !marks.any(|&(after, _)| inside(after)) {
        return Ok(midi);
    }

    let mut smf =
        Smf::parse(&midi).map_err(|error| format!("Verovio's MIDI cannot be read: {error}"))?;
    let Timing::Metrical(ticks) = smf.header.timing else {
        return Err("Verovio's MIDI is not timed in beats".into());
    };
    let ticks = f64::from(ticks.as_int());
    // As Verovio, which cuts a place to its tick.
    let tick = |quarters: f64| (quarters * ticks + 0.05).max(0.) as u64;
    let longest = f64::from(u24::max_value().as_int());
    let micros = |bpm: f64| (60e6 / bpm).round().clamp(1., longest) as u32;

    // Verovio's own tempi: right for a measure that says none.
    let mut verovio: Vec<(u64, u32)> = Vec::new();
    for track in &smf.tracks {
        let mut at = 0;
        for event in track {
            at += u64::from(event.delta.as_int());
            if let TrackEventKind::Meta(MetaMessage::Tempo(tempo)) = event.kind {
                verovio.push((at, tempo.as_int()));
            }
        }
    }
    verovio.sort_by_key(|&(at, _)| at);
    let mut changes: Vec<(u64, u32)> = Vec::new();
    let mut change = |at: u64, tempo: u32| match changes.last_mut() {
        Some(last) if last.0 == at => last.1 = tempo,
        _ => changes.push((at, tempo)),
    };
    let mut before = None;
    for (start, marks) in &measures {
        let at = tick(*start);
        let read = verovio.partition_point(|&(from, _)| from <= at);
        let of_verovio = read.checked_sub(1).map_or(500_000, |last| verovio[last].1);
        match marks.first() {
            // It may change between two measures.
            None if before != Some(of_verovio) => change(at, of_verovio),
            // The first tempo of a piece may be given after its first beat, a rest say.
            Some(&(after, bpm)) if inside(after) && before.is_none() => {
                change(at, micros(tempi.first.unwrap_or(bpm)));
            }
            _ => {}
        }
        for &(after, bpm) in marks {
            change(tick(start + after), micros(bpm));
        }
        before = Some(of_verovio);
    }

    // From each change on: its tick, its time and how long a tick is.
    let mut times: Vec<(f64, f64, f64)> = Vec::new();
    for &(at, tempo) in &changes {
        let at = at as f64;
        let ms = times
            .last()
            .map_or(0., |&(from, ms, a_tick)| ms + (at - from) * a_tick);
        times.push((at, ms, f64::from(tempo) / 1e3 / ticks));
    }
    for event in events {
        let at = event.qstamp * ticks;
        let after = times.partition_point(|&(from, _, _)| from <= at).max(1);
        let (from, ms, a_tick) = times[after - 1];
        event.tstamp = ms + (at - from) * a_tick;
    }

    for (index, track) in smf.tracks.iter_mut().enumerate() {
        let mut at = 0;
        let mut timed: Vec<(u64, TrackEventKind)> = Vec::new();
        for event in track.drain(..) {
            at += u64::from(event.delta.as_int());
            let timing = matches!(
                event.kind,
                TrackEventKind::Meta(MetaMessage::Tempo(_) | MetaMessage::EndOfTrack)
            );
            if !timing {
                timed.push((at, event.kind));
            }
        }
        if index == 0 {
            let tempo = |tempo| TrackEventKind::Meta(MetaMessage::Tempo(u24::new(tempo)));
            timed.extend(changes.iter().map(|&(at, micros)| (at, tempo(micros))));
            timed.sort_by_key(|&(at, _)| at);
        }
        let last = timed.last().map_or(at, |&(last, _)| at.max(last));
        timed.push((last, TrackEventKind::Meta(MetaMessage::EndOfTrack)));
        let mut before = 0;
        for (at, kind) in timed {
            let delta = u28::new((at - before) as u32);
            track.push(TrackEvent { delta, kind });
            before = at;
        }
    }
    let mut timed = Vec::new();
    smf.write_std(&mut timed)
        .map_err(|error| format!("the piece's MIDI cannot be written: {error}"))?;
    Ok(timed)
}

/// `version` as a file's name has it.
fn plain(version: &str) -> String {
    version
        .chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' => c,
            _ => '_',
        })
        .collect()
}

/// Whether a score can be engraved with nothing written in `cache` nor removed from it: the resources
/// are there, and [`unpack`] would find nothing left half made. For who only reads (`learning.rs`).
pub fn is_unpacked(cache: &Path) -> bool {
    let toolkit = ffi::new_toolkit(false);
    if toolkit.is_null() {
        return false;
    }
    let folder = cache.join(format!("verovio-{}", plain(&ffi::get_version(&toolkit))));
    let Ok(mut entries) = std::fs::read_dir(cache) else {
        return false;
    };
    // One too recent to be removed may not be by the time the score is engraved.
    let is_clear = entries.all(|entry| entry.is_ok_and(|entry| !is_unfinished(&entry)));
    is_clear && folder.join(UNPACKED).is_file()
}

fn is_unfinished(entry: &std::fs::DirEntry) -> bool {
    let name = entry.file_name();
    name.to_str()
        .is_some_and(|name| name.starts_with(".verovio-"))
}

/// The folder of Verovio's resources for `version`, unpacked into `cache` the first time and
/// found there after. Unpacked beside it first, then renamed: another Gamme starting at the
/// same time never reads half a folder.
fn unpack(cache: &Path, version: &str) -> std::io::Result<PathBuf> {
    let name = plain(version);
    let folder = cache.join(format!("verovio-{name}"));
    clear_unfinished(cache);
    if folder.join(UNPACKED).is_file() {
        return Ok(folder);
    }
    std::fs::create_dir_all(cache)?;
    let work = cache.join(format!(".verovio-{name}.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir(&work)?;
    let unpacked = verovio_sys::DATA
        .extract(&work)
        .and_then(|()| std::fs::write(work.join(UNPACKED), version))
        .and_then(|()| {
            // A folder left half-made by a run that stopped is made again.
            if folder.exists() && !folder.join(UNPACKED).is_file() {
                std::fs::remove_dir_all(&folder)?;
            }
            std::fs::rename(&work, &folder)
        });
    match unpacked {
        Ok(()) => Ok(folder),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&work);
            // Another Gamme unpacked it first.
            if folder.join(UNPACKED).is_file() {
                return Ok(folder);
            }
            Err(error)
        }
    }
}

/// Removes what a process that was ended as it unpacked left in `cache`. A process has two
/// minutes (`score_process.rs`): what is older than five is nobody's work.
fn clear_unfinished(cache: &Path) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.filter_map(std::result::Result::ok) {
        let made = entry.metadata().and_then(|it| it.modified()).ok();
        let age = made.and_then(|made| made.elapsed().ok());
        if is_unfinished(&entry) && age.is_some_and(|age| age.as_secs() > 300) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt as _;

    use super::*;
    use crate::timeline::{Hand, Timeline};

    /// The folder [`engraved_apart`] gives its score in, and takes the answer from.
    const APART: &str = "GAMME_TEST_ENGRAVED_APART";

    /// What the checks of a score may take, and its engraving as much, in seconds of the processor's
    /// work: the time that passes also counts the other tests, and a busy machine ended a score that
    /// was only waiting for its turn (#359). Measured in CI, the longest that is let through takes 5 s
    /// of it alone and 8 s beside as many others as there may be, when 41 s pass.
    const MOST_WORK: u64 = 20;

    /// How long a score may take when it does nothing: no measure of its work.
    const MOST_WAIT: std::time::Duration = std::time::Duration::from_secs(900);

    /// The processor's work for this thread (`RUSAGE_THREAD`), or for the processes this one started
    /// and that ended (`RUSAGE_CHILDREN`).
    fn work(of: libc::c_int) -> std::time::Duration {
        // SAFETY: all zeros is a `rusage`.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: `usage` is only written, and lives through the call.
        assert_eq!(unsafe { libc::getrusage(of, &mut usage) }, 0);
        let time = |it: libc::timeval| {
            std::time::Duration::new(it.tv_sec as u64, it.tv_usec as u32 * 1_000)
        };
        time(usage.ru_utime) + time(usage.ru_stime)
    }

    /// What becomes of a score that is opened, checked then engraved, in a process of its own: what
    /// ends that one, or the one it is engraved in, is an error here, and not the end of the tests.
    fn engraved_apart(name: &str, score: &str) -> std::result::Result<Result<String>, String> {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(name), score).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "engraver::tests::the_score_engraved_apart"])
            .env(APART, folder.path().join(name))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        let said = |answer: &str| std::fs::read_to_string(folder.path().join(answer)).ok();
        match (said("keys"), said("refused"), said("fault")) {
            (Some(keys), _, _) => Ok(Ok(keys)),
            (_, Some(why), _) => Ok(Err(why)),
            (_, _, Some(fault)) => Err(fault),
            _ if status.signal() == Some(libc::SIGXCPU) => Err("its checks never ended".into()),
            _ => Err(format!("the process ended with {status}")),
        }
    }

    /// Not a test: the process [`engraved_apart`] starts.
    #[test]
    fn the_score_engraved_apart() {
        let Some(file) = std::env::var_os(APART).map(PathBuf::from) else {
            return;
        };
        let folder = file.parent().unwrap();
        // What fills the memory fills that much of it only.
        let most = libc::rlimit {
            rlim_cur: 4 << 30,
            rlim_max: 4 << 30,
        };
        // SAFETY: `most` is only read, and lives through the call.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_AS, &most) }, 0);
        // The system ends the process that works for longer; the one it starts has as much of its own.
        let most = libc::rlimit {
            rlim_cur: MOST_WORK,
            rlim_max: MOST_WORK + 5,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_CPU, &most) }, 0);
        let limits = Limits {
            time: MOST_WAIT,
            ..Limits::default()
        };
        let cache = folder.join("cache");
        let engraved = crate::library::open_score(&file)
            .map_err(|why| why.to_string())
            .and_then(|(kind, score)| {
                let score = String::from_utf8(score).unwrap();
                let engraved = score_process::engrave(
                    score_process::again(),
                    limits,
                    Some(&cache),
                    (kind, &score, Layout::Pages),
                    &Left::default(),
                );
                match engraved {
                    Ok(engraved) => engraved,
                    // Not a refusal: it is said as what ended this process.
                    Err(fault) => {
                        let how = match work(libc::RUSAGE_CHILDREN).as_secs() >= MOST_WORK {
                            true => "its engraving never ended".to_owned(),
                            false => format!("{fault:?}"),
                        };
                        std::fs::write(folder.join("fault"), &how).unwrap();
                        panic!("{how}");
                    }
                }
            });
        let (answer, text) = match engraved {
            Ok(engraved) => {
                let mut keys: Vec<_> = engraved.written.values().filter_map(|it| it.key).collect();
                keys.sort_unstable();
                ("keys", format!("{keys:?}"))
            }
            Err(why) => ("refused", why),
        };
        std::fs::write(folder.join(answer), text).unwrap();
    }

    fn fixture(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// The song of the fixtures with `new` in the place of `old`.
    fn song(old: &str, new: &str) -> String {
        let song = std::fs::read_to_string(fixture("little-song.musicxml")).unwrap();
        assert!(song.contains(old), "{old}");
        song.replacen(old, new, 1)
    }

    #[test]
    fn a_measure_whose_barline_is_its_part_s_own_closes_nothing() {
        let free =
            |song: &str| song.replace("<measure number", "<measure non-controlling=\"yes\" number");
        // The only part of its score: there is no other barline to be apart from.
        let alone = free(&song("", ""));
        assert_eq!(
            engraved_apart("a.musicxml", &alone),
            Ok(Ok("[60, 60, 62, 64]".into()))
        );
        let part = alone.find("<part id").unwrap()..alone.find("</score-partwise>").unwrap();
        let second = alone[part.clone()].replace("P1", "P2");
        let two = format!("{}{second}</score-partwise>", &alone[..part.end]).replace(
            "</part-list>",
            "<score-part id=\"P2\"><part-name>Flute</part-name></score-part></part-list>",
        );
        assert!(matches!(engraved_apart("a.musicxml", &two), Ok(Err(_))));
    }

    #[test]
    fn what_verovio_cannot_read_closes_nothing() {
        let first = "<note><pitch>";
        let measure = "<measure n=\"1\">";
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let dance = |new: &str| dance.replacen(measure, new, 1);
        let long = "1".repeat(1_000);
        let scores = [
            (
                "a tempo past every number",
                "a.musicxml",
                song(
                    first,
                    "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>1e999</per-minute></metronome></direction-type></direction><note><pitch>",
                ),
            ),
            (
                "a rest whose octave is a word",
                "a.musicxml",
                song(
                    first,
                    "<note><rest><display-step>B</display-step><display-octave>four</display-octave></rest><duration>1</duration><type>quarter</type></note><note><pitch>",
                ),
            ),
            (
                "a chord whose degree is a word",
                "a.musicxml",
                song(
                    first,
                    "<harmony><root><root-step>C</root-step></root><kind>major</kind><degree><degree-value>x</degree-value><degree-alter>0</degree-alter><degree-type>add</degree-type></degree></harmony><note><pitch>",
                ),
            ),
            (
                "a score written measure by measure",
                "a.musicxml",
                song("", "")
                    .replace("score-partwise", "score-timewise")
                    .replace("<part id=\"P1\">", "")
                    .replace("</part>", "")
                    .replace(
                        "<measure number=\"1\">",
                        "<measure number=\"1\"><part id=\"P1\">",
                    )
                    .replace("</measure>", "</part></measure>"),
            ),
            (
                "a group that ends before it starts",
                "a.musicxml",
                song(
                    "<part-list>",
                    "<part-list><part-group type=\"stop\" number=\"1\"/>",
                ),
            ),
            (
                "a duration that is no number",
                "a.mei",
                // As MEI was written before its version 4.
                dance(measure)
                    .replacen("meiversion=\"5.0\"", "meiversion=\"3.0.0\"", 1)
                    .replacen("dur=\"4\"", "dur=\"4\" dur.ges=\"xp\"", 1),
            ),
            (
                "the longest number an import lets through",
                "a.mei",
                dance(&format!(
                    "{measure}<dynam staff=\"1\" tstamp=\"1\" ho=\"{long}\">p</dynam>"
                )),
            ),
        ];
        let mut ended = Vec::new();
        for (name, file, score) in scores {
            if let Err(how) = engraved_apart(file, &score) {
                ended.push(format!("{name}: {how}"));
            }
        }
        assert!(ended.is_empty(), "{ended:#?}");
    }

    const WHOLE: &str = "<note><pitch><step>C</step><octave>4</octave></pitch><duration>4</duration><type>whole</type></note>";

    /// The song with a second measure that starts with `start`.
    fn longer(start: &str) -> String {
        let second = format!("</measure><measure number=\"2\">{start}{WHOLE}</measure>");
        song("</measure>", &second)
    }

    /// The song as a tablature, its first note on this string and fret.
    fn tablature(string: &str, fret: &str) -> String {
        let clef = "<sign>G</sign><line>2</line>";
        let place = format!(
            "</type><notations><technical><string>{string}</string><fret>{fret}</fret></technical></notations>"
        );
        song(clef, "<sign>TAB</sign><line>5</line>").replacen("</type>", &place, 1)
    }

    /// What some programs write, and Verovio ended on.
    #[test]
    fn a_real_score_that_ended_verovio_is_drawn() {
        let clef =
            r#"<attributes><clef number="2"><sign>F</sign><line>4</line></clef></attributes>"#;
        let voice = r#"<direction><direction-type><principal-voice type="stop" symbol="none"/></direction-type></direction>"#;
        // The last part ends without a meter, and a clef of it changes with a measure.
        let free = "<attributes><time><senza-misura/></time></attributes>";
        let bass = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>";
        let last = longer(free);
        let last = last.replacen(
            "</part>",
            &format!("<measure number=\"3\">{bass}{WHOLE}</measure></part>"),
            1,
        );
        let part = last.find("<part id").unwrap()..last.find("</score-partwise>").unwrap();
        let first = last[part.clone()].replace(free, "");
        let second = last[part.clone()].replace("P1", "P2");
        let two = format!("{}{first}{second}</score-partwise>", &last[..part.start]).replace(
            "</part-list>",
            r#"<score-part id="P2"><part-name>Flute</part-name></score-part></part-list>"#,
        );
        // It goes back to before the measure, and its clef comes when it starts.
        let first = "<note><pitch>";
        let early = format!(
            "<backup><duration>8</duration></backup>{WHOLE}<forward><duration>4</duration></forward>{bass}</measure><measure number=\"2\">{first}"
        );
        let crossed = tablature("1", "0")
            .replacen("<key>", "<staves>2</staves><key>", 1)
            .replacen("</notations>", "</notations><staff>2</staff>", 1);
        // Verovio counts by the first, and time that passes by them.
        let twice = longer(
            "<attributes><divisions>1</divisions><divisions>1000000</divisions></attributes><forward><duration>900000000</duration></forward>",
        );
        let tuned = format!(
            "<sound><play><other-play type=\"tuning-ableton\">! a.scl\n!\nflat\n2\n!\n0.0\n0.0\n! @ABL REFERENCE_PITCH 3 0 440\n</other-play></play></sound>{first}"
        );
        let mut wrong = Vec::new();
        for (name, score) in [
            ("the clef of no staff", longer(clef)),
            ("the end of no voice", longer(voice)),
            ("no meter", two),
            (
                "a clef where a voice went back too far",
                song(first, &early),
            ),
            ("a fret past the lowest note", tablature("1", "100")),
            ("a tablature written on the other staff", crossed),
            ("divisions given twice", twice),
            ("a tuning that never rises", song(first, &tuned)),
        ] {
            let engraved = engraved_apart("a.musicxml", &score);
            if !matches!(engraved, Ok(Ok(_))) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// An MEI score with these meters.
    fn metered(mei: &str, meters: &str) -> String {
        let plain = r#"<scoreDef meter.count="4" meter.unit="4">"#;
        assert!(mei.contains(plain));
        mei.replacen(plain, &format!("<scoreDef>{meters}"), 1)
    }

    #[test]
    fn meters_by_turns_are_drawn_with_a_sign_for_one() {
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let meters = r#"<meterSigGrp func="alternating"><meterSig sym="common"/><meterSig count="4" unit="4"/></meterSigGrp>"#;
        let engraved = engraved_apart("a.mei", &metered(&dance, meters));
        assert!(matches!(engraved, Ok(Ok(_))), "{engraved:?}");
    }

    /// Small files that end Verovio, or that it never ends with: refused before it.
    #[test]
    fn a_score_that_makes_no_sense_is_refused_before_verovio() {
        let forward = "<forward><duration>4</duration></forward>";
        let shift = |staff: &str| {
            format!(
                r#"<direction><direction-type><octave-shift type="down"/></direction-type><staff>{staff}</staff></direction>"#
            )
        };
        let divisions = |new: &str| {
            let song = longer(forward);
            song.replace("<divisions>1<", &format!("<divisions>{new}<"))
        };
        let meter = "<beats>4</beats><beat-type>4</beat-type>";
        let repeat = r#"<barline location="right"><repeat direction="backward" times="2000000000"/></barline></measure>"#;
        let groups = r#"<part-group type="start" number="1"/>"#.repeat(200_000);
        let blank = format!(
            "<lyric><text><![CDATA[{}]]></text></lyric></note>",
            " ".repeat(200_000)
        );
        // It is read again from its second attributes, which say nothing of its staves.
        let part = "</score-part>";
        let again = format!("{part}<score-part id=\"P1\"><part-name>Piano</part-name>{part}");
        let twice = song("<key>", "<staves>2</staves><key>")
            .replacen(part, &again, 1)
            .replacen("</note>", &format!("</note><attributes/>{}", shift("2")), 1);
        let back = format!(
            "{}{}<note>",
            "<backup><duration>1000</duration></backup>".repeat(5),
            "<forward><duration>1000</duration></forward>".repeat(5)
        );
        // Verovio counts the time of each, past what it can hold.
        let rests = format!(
            "<attributes><divisions>1000000</divisions></attributes>{}<note>",
            "<note print-object=\"no\"><chord/><rest/><duration>1000000000</duration></note>"
                .repeat(4)
        );
        let musicxml = [
            ("divisions of zero", divisions("0")),
            ("divisions in two texts", divisions("<!-- 1 -->0")),
            (
                "a time that never ends",
                longer("<forward><duration>2000000000</duration></forward>"),
            ),
            ("a staff far away", longer(&shift("30000"))),
            ("a staff in hexadecimal", longer(&shift("0x7530"))),
            (
                "a note on a staff far away",
                song(
                    "<duration>1</duration>",
                    "<duration>1</duration><staff>500000000</staff>",
                ),
            ),
            ("no staff", song("<key>", "<staves>0</staves><key>")),
            // Verovio's parser skips XML's own blanks only, and finds no number there.
            (
                "no staff that it can read",
                song("<key>", "<staves>\u{a0}2</staves><key>"),
            ),
            ("a part listed twice", twice),
            (
                "a second meter of no beats",
                song(
                    meter,
                    "<interchangeable><beat-type>4</beat-type></interchangeable>",
                ),
            ),
            ("rests of a chord that never end", song("<note>", &rests)),
            (
                "a note far above",
                song("<octave>4<", "<octave>2000000000<"),
            ),
            (
                "a tremolo of no end",
                song(
                    "</type>",
                    "</type><notations><ornaments><tremolo type=\"start\">2000000000</tremolo></ornaments></notations>",
                ),
            ),
            (
                "a staff of too many lines",
                song(
                    "</clef>",
                    "</clef><staff-details><staff-lines>32767</staff-lines></staff-details>",
                ),
            ),
            ("a string far away", tablature("2000000000", "0")),
            ("a fret no neck has", tablature("1", "101")),
            (
                "a measure gone back from, then on for ever",
                song("<note>", &back),
            ),
            (
                "too many staves",
                song("<key>", "<staves>32767</staves><key>"),
            ),
            (
                "a meter of zero",
                song(
                    meter,
                    "<beats>3</beats><beat-type>4</beat-type><beats>2</beats><beat-type>0</beat-type>",
                ),
            ),
            (
                "a meter of too many beats",
                song(meter, "<beats>1000+1000</beats><beat-type>4</beat-type>"),
            ),
            ("a repeat without end", song("</measure>", repeat)),
            (
                "groups in groups",
                song("<part-list>", &format!("<part-list>{groups}")),
            ),
            ("a lyric of blanks", song("</note>", &blank)),
        ];
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let section = "<section>";
        let expansion = |plist: &str| {
            let itself = format!("<section><expansion xml:id=\"e\" plist=\"{plist}\"/>");
            dance.replacen(section, &itself, 1)
        };
        let note = r#"<note pname="c" oct="4" dur="4"/>"#;
        let mei = [
            ("an expansion in itself", expansion("#e")),
            (
                "meters by turns, and none",
                metered(&dance, r#"<meterSigGrp func="alternating"/>"#),
            ),
            (
                "a tuplet that stands for the beam it is in",
                dance.replacen(
                    note,
                    &format!("<beam xml:id=\"b\">{note}<tuplet num=\"3\" numbase=\"2\" sameas=\"#b\"/></beam>"),
                    1,
                ),
            ),
        ];
        let musicxml = musicxml.map(|(name, score)| (name, "a.musicxml", score));
        let mei = mei.map(|(name, score)| (name, "a.mei", score));
        let mut wrong = Vec::new();
        for (name, file, score) in musicxml.into_iter().chain(mei) {
            let engraved = engraved_apart(file, &score);
            if !matches!(&engraved, Ok(Err(why)) if why.contains("no score has")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The dance of the fixtures with `new` in the place of `old`.
    fn dance(old: &str, new: &str) -> String {
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        assert!(dance.contains(old), "{old}");
        dance.replacen(old, new, 1)
    }

    /// An MEI score of numbers no score has: refused before Verovio.
    #[test]
    fn an_mei_of_numbers_no_score_has_is_refused_before_verovio() {
        let defined = r#"<staffDef n="1" lines="5" clef.shape="G" clef.line="2"/>"#;
        let staff = |more: &str| dance("<staffDef n=\"1\"", &format!("<staffDef n=\"1\" {more}"));
        let track = |number: &str| {
            let inside = format!("<instrDef midi.track=\"{number}\"/></staffDef>");
            dance(defined, &defined.replace("/>", &format!(">{inside}")))
        };
        let numbered = |number: &str| {
            dance("<staffDef n=\"1\"", &format!("<staffDef n=\"{number}\""))
                .replace("<staff n=\"1\"", &format!("<staff n=\"{number}\""))
        };
        let first = r#"<note pname="c" oct="4" dur="4"/>"#;
        let meters = |meters: &str| metered(&dance("", ""), meters);
        let tremolo = |beams: &str| {
            let second = r#"<note pname="e" oct="4" dur="4"/>"#;
            dance(first, &format!("<fTrem {beams}>{first}{second}</fTrem>"))
        };
        let sized = |scale: &str| {
            let beam = r#"<beam><note pname="c" oct="4" dur="8"><artic artic="stacc"/></note><note pname="a" oct="6" dur="16"/><note pname="d" oct="4" dur="16"/></beam><rest dur="4"/>"#;
            staff(&format!("scale=\"{scale}\""))
                .replacen(first, beam, 1)
                .replace("<measure n=\"1\"", "<measure n=\"1\" right=\"rptend\"")
        };
        let scores = [
            ("a track before the first", track("-3")),
            ("a track far away", track("2000000000")),
            ("a staff before the first", numbered("-3")),
            ("a staff far away", numbered("2000000000")),
            (
                "a meter in another element",
                meters(
                    r#"<meterSigGrp func="alternating"><app><rdg><meterSig count="4" unit="4"/></rdg></app></meterSigGrp>"#,
                ),
            ),
            (
                "a meter in hexadecimal",
                meters(
                    r#"<meterSigGrp func="mixed"><meterSig count="4" unit="0x4"/><meterSig count="4" unit="4"/></meterSigGrp>"#,
                ),
            ),
            ("a staff of no size", sized("0%")),
            ("a staff too small", sized("1%")),
            // Verovio reads what is not in hundredths as nothing.
            ("a size with no sign", sized("75")),
            ("a size left empty", sized("")),
            ("a size after a tab", sized("&#9;75%")),
            ("a size of two points", sized("75.5.5%")),
            (
                "a barline without end",
                dance(
                    "<measure n=\"1\"",
                    "<measure n=\"1\" right=\"dotted\" bar.len=\"20000000\"",
                ),
            ),
            (
                "a meter below zero",
                dance("meter.unit=\"4\"", "meter.unit=\"-4\""),
            ),
            (
                "a staff of too many lines",
                dance("lines=\"5\"", "lines=\"2000000000\""),
            ),
            ("beams without end", tremolo("beams=\"2000000000\"")),
            (
                "floating beams without end",
                tremolo("beams=\"3\" beams.float=\"2000000000\""),
            ),
            (
                "a note far above",
                dance(first, r#"<note loc="2000000000" dur="4"/>"#),
            ),
            (
                "a string far away",
                staff("notationtype=\"tab.guitar\"").replacen(
                    first,
                    r#"<tabGrp dur="4"><note tab.course="2000000000" tab.fret="1"/></tabGrp>"#,
                    1,
                ),
            ),
            (
                "an image as the score",
                dance(
                    "<body>",
                    "<facsimile type=\"transcription\"><surface/></facsimile><body>",
                ),
            ),
        ];
        let mut wrong = Vec::new();
        for (name, score) in scores {
            let engraved = engraved_apart("a.mei", &score);
            if !matches!(&engraved, Ok(Err(why)) if why.contains("no score has")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The meter changes inside a measure: its beats are others than its staff's.
    #[test]
    fn an_mei_whose_beats_change_is_repeated_without_doubling() {
        let first = r#"<note pname="c" oct="4" dur="4"/>"#;
        let beats = format!(
            "{first}<meterSig count=\"4\" unit=\"64\"/>{}",
            "<beatRpt/>".repeat(200)
        );
        let engraved = engraved_apart("a.mei", &dance(first, &beats));
        assert!(matches!(&engraved, Ok(Ok(_))), "{engraved:?}");
    }

    /// Mensural notation and neumes are said so, whatever says them.
    #[test]
    fn an_mei_in_an_old_notation_is_refused() {
        let first = r#"<note pname="c" oct="4" dur="4"/>"#;
        let staff = |more: &str| dance("<staffDef n=\"1\"", &format!("<staffDef n=\"1\" {more}"));
        let whole = dance("", "");
        let scores = [
            ("mensural", staff("notationtype=\"mensural\"")),
            ("white mensural", staff("notationtype=\"mensural.white\"")),
            ("neumes", staff("notationtype=\"neume\"")),
            ("a tempus", staff("tempus=\"3\" prolatio=\"2\"")),
            (
                "a mensuration",
                dance(first, &format!("<mensur sign=\"O\"/>{first}")),
            ),
            (
                "a mensuration of the score",
                dance("<scoreDef ", "<scoreDef mensur.sign=\"C\" "),
            ),
            (
                "a ligature",
                dance(first, &format!("<ligature>{first}</ligature>")),
            ),
            (
                "a syllable",
                dance(
                    first,
                    &format!(
                        "<syllable><neume><nc pname=\"c\" oct=\"4\"/></neume></syllable>{first}"
                    ),
                ),
            ),
            (
                "a neume alone",
                dance(first, &format!("<nc pname=\"c\" oct=\"4\"/>{first}")),
            ),
            ("a duration", dance("dur=\"4\"", "dur=\"semibrevis\"")),
            (
                "no measures",
                whole
                    .replace("<measure n=\"1\">", "")
                    .replace("</measure>", ""),
            ),
        ];
        let mut wrong = Vec::new();
        for (name, score) in scores {
            let engraved = engraved_apart("a.mei", &score);
            if !matches!(&engraved, Ok(Err(why)) if why.contains("mensural notation or neumes")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What a score has of all that is bounded: read, and as it was.
    const RICH: &str = r##"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>All of It</title></titleStmt><pubStmt/></fileDesc></meiHead><music><facsimile><surface><zone xml:id="z" ulx="0" uly="0" lrx="100" lry="100"/></surface></facsimile><body><mdiv><score><scoreDef keysig="2s"><meterSigGrp func="mixed"><meterSig count="2" unit="4"/><meterSig count="4" unit="8"/></meterSigGrp><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2" scale="75%"><instrDef midi.channel="1" midi.track="1" midi.instrnum="0"/></staffDef><staffDef n="2" lines="5" clef.shape="F" clef.line="4" notationtype="cmn"/></staffGrp></scoreDef><section><measure n="1" facs="#z"><staff n="1"><layer n="1"><beam><note xml:id="a" pname="c" oct="5" dur="8" accid.ges="s"><artic artic="stacc"/><verse n="1"><syl con="d" wordpos="i">la</syl></verse></note><note xml:id="b" pname="d" oct="5" dur="8"><verse n="1"><syl wordpos="t">la</syl></verse></note></beam><tuplet num="3" numbase="2"><note pname="e" oct="5" dur="8"/><note pname="g" oct="5" dur="8"/><note pname="a" oct="5" dur="8"/></tuplet><graceGrp><note grace="acc" pname="b" oct="5" dur="16"/></graceGrp><chord xml:id="c" dur="4"><artic artic="acc"/><note pname="a" oct="4"/><note pname="d" oct="5"/></chord><rest xml:id="r" dur="4"/></layer></staff><staff n="2"><layer n="1"><fTrem beams="3"><note pname="d" oct="3" dur="2"/><note pname="a" oct="3" dur="2"/></fTrem></layer></staff><hairpin form="cres" niente="true" staff="1" startid="#a" endid="#c"/><slur startid="#a" endid="#b"/><dir tstamp="1" staff="1" extender="true" next="#d" xml:id="e">poco</dir><dir xml:id="d" tstamp="3" staff="1">a poco</dir><pedal dir="down" staff="2" tstamp="1"/><octave staff="2" tstamp="1" tstamp2="0m+2" dis="8" dis.place="below"/></measure><measure n="2" right="rptend"><staff n="1"><layer n="1"><note xml:id="f" pname="d" oct="5" dur="2"/><note sameas="#f"/></layer></staff><staff n="2"><layer n="1"><bTrem><note pname="d" oct="3" dur="2" stem.mod="2slash"/></bTrem><clef shape="G" line="2"/><note pname="d" oct="4" dur="2"/></layer></staff></measure></section></score></mdiv></body></music></mei>"##;

    #[test]
    fn an_mei_of_all_that_is_bounded_is_read() {
        let keys = "[50, 50, 57, 62, 69, 73, 74, 74, 74, 76, 79, 81, 83]";
        assert_eq!(engraved_apart("a.mei", RICH), Ok(Ok(keys.into())));
        // Verovio takes the blanks around a value away.
        let blank = RICH.replace("scale=\"75%\"", "scale=\" 75% \"");
        assert_ne!(blank, RICH);
        assert_eq!(engraved_apart("a.mei", &blank), Ok(Ok(keys.into())));
    }

    /// The notes of a measure in place of those of the dance, and what is written after its staff.
    fn danced(layer: &str, after: &str) -> String {
        let dance = dance("</staff>", &format!("</staff>{after}"));
        let start = dance.find("<layer n=\"1\">").unwrap() + "<layer n=\"1\">".len();
        let end = dance.find("</layer>").unwrap();
        format!("{}{layer}{}", &dance[..start], &dance[end..])
    }

    /// The score is drawn, not refused, for each of these.
    fn assert_drawn(scores: &[(&str, String)]) {
        let mut wrong = Vec::new();
        for (name, score) in scores {
            let engraved = engraved_apart("a.mei", score);
            if !matches!(engraved, Ok(Ok(_))) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_glissando_of_an_mei_to_a_note_with_a_sign_is_drawn() {
        let slide = |from: &str, count: usize, to: &str, sign: &str| {
            let layer = format!(
                r#"<note xml:id="a" pname="{from}" oct="4" dur="16"/>{}<note xml:id="b" pname="{to}" oct="4" dur="16"><accid accid="s" {sign}/></note>"#,
                r#"<note pname="c" oct="4" dur="16"/>"#.repeat(count)
            );
            danced(&layer, r##"<gliss staff="1" startid="#a" endid="#b"/>"##)
        };
        let edited = r#"func="edit""#;
        assert_drawn(&[
            ("up, beside it", slide("c", 1, "d", "")),
            ("down, beside it", slide("d", 1, "c", "")),
            ("up, over the staff", slide("c", 1, "d", edited)),
            ("up, from far away", slide("c", 80, "d", edited)),
            ("down, from far away", slide("d", 80, "c", edited)),
        ]);
    }

    /// Where the line of the only glissando of a page starts and ends, then the heads of its notes `a`
    /// and `b`.
    fn slid(page: &str) -> [(f64, f64); 4] {
        let point = |text: &str| {
            let mut numbers = text
                .split([' ', ','])
                .filter(|number| !number.is_empty())
                .map(|number| number.parse::<f64>().unwrap());
            (numbers.next().unwrap(), numbers.next().unwrap())
        };
        let page = roxmltree::Document::parse(page).unwrap();
        let below = |from: roxmltree::Node, name: &str| -> String {
            let node = from.descendants().find(|node| node.has_attribute(name));
            node.unwrap().attribute(name).unwrap().to_owned()
        };
        let is = |node: &roxmltree::Node, class: &str| {
            let classes = node.attribute("class").unwrap_or_default();
            classes.split(' ').any(|one| one == class)
        };
        let line = page.descendants().find(|node| is(node, "gliss")).unwrap();
        let line = below(line, "d");
        let (from, to) = line.strip_prefix('M').unwrap().split_once('L').unwrap();
        let head = |id: &str| {
            let mut nodes = page.descendants();
            let note = nodes.find(|node| node.attribute("id") == Some(id));
            let mut nodes = note.unwrap().descendants();
            let place = below(
                nodes.find(|node| is(node, "notehead")).unwrap(),
                "transform",
            );
            point(
                place
                    .strip_prefix("translate(")
                    .unwrap()
                    .split_once(')')
                    .unwrap()
                    .0,
            )
        };
        [point(from), point(to), head("a"), head("b")]
    }

    /// From beside its first note to beside its second, before the sign of that one or up to its head. A
    /// space of the staff is 180 of the page's units, and a head somewhat wider: one note is 270 above the
    /// other, and each end is nearer to its own.
    #[test]
    fn a_glissando_of_an_mei_goes_from_its_first_note_to_its_second() {
        let slide = |from: &str, to: &str, sign: &str| {
            let between = r#"<note pname="c" oct="4" dur="16"/>"#;
            let layer = format!(
                r#"<note xml:id="a" pname="{from}" oct="4" dur="16"/>{between}<note xml:id="b" pname="{to}" oct="5" dur="16">{sign}</note>"#
            );
            danced(&layer, r##"<gliss staff="1" startid="#a" endid="#b"/>"##)
        };
        let mut wrong = Vec::new();
        for (name, score, before) in [
            ("to a note", slide("g", "c", ""), 0.0..=200.0),
            (
                "to a note with a sign",
                slide("g", "c", r#"<accid accid="s"/>"#),
                200.0..=500.0,
            ),
            (
                "to a note with a sign over the staff",
                slide("g", "c", r#"<accid accid="s" func="edit"/>"#),
                0.0..=200.0,
            ),
        ] {
            let (engraved, _) = played_mei(score);
            let [from, to, a, b] = slid(&engraved.pages[0]);
            let starts = (200.0..=450.0).contains(&(from.0 - a.0)) && (from.1 - a.1).abs() <= 135.0;
            let ends = before.contains(&(b.0 - to.0)) && (to.1 - b.1).abs() <= 135.0;
            if !(starts && ends) {
                wrong.push((name, from, to, a, b));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Hairpins from or to nothing, of every short length: one of them starts and ends at the same place
    /// on the page.
    fn short_hairpins(form: &str) -> String {
        let lines: String = (1..1_000)
            .map(|n| {
                let end = 1.0 + 0.001 * f64::from(n);
                format!(
                    r#"<hairpin staff="1" form="{form}" niente="true" tstamp="1" tstamp2="0m+{end:.3}"/>"#
                )
            })
            .collect();
        danced(&r#"<note pname="c" oct="4" dur="4"/>"#.repeat(4), &lines)
    }

    #[test]
    fn hairpins_of_an_mei_as_short_as_can_be_are_drawn() {
        assert_drawn(&[
            ("opening", short_hairpins("cres")),
            ("closing", short_hairpins("dim")),
        ]);
    }

    /// No higher than the staff they are under, which is 720 of the page's units.
    #[test]
    fn hairpins_of_an_mei_as_short_as_can_be_are_no_higher_than_others() {
        for form in ["cres", "dim"] {
            let (engraved, _) = played_mei(short_hairpins(form));
            let mut heights = Vec::new();
            for page in &engraved.pages {
                for hairpin in page.split("class=\"hairpin").skip(1) {
                    let drawn = hairpin.split("</g>").next().unwrap();
                    let points = drawn.split("points=\"").skip(1);
                    let across: Vec<f64> = points
                        .flat_map(|points| points.split('"').next().unwrap().split_whitespace())
                        .map(|point| point.split_once(',').unwrap().1.parse().unwrap())
                        .collect();
                    let highest = across.iter().copied().fold(f64::MIN, f64::max);
                    let lowest = across.iter().copied().fold(f64::MAX, f64::min);
                    heights.push((highest - lowest) as i64);
                }
            }
            let most = heights.iter().copied().max().unwrap();
            assert!((1..=720).contains(&most), "{form}: {most}");
        }
    }

    #[test]
    fn a_duration_left_empty_in_an_old_mei_is_none() {
        let old = |version: &str| {
            dance("dur=\"4\"", "dur=\"4\" dur.ges=\"\"").replacen(
                "meiversion=\"5.0\"",
                &format!("meiversion=\"{version}\""),
                1,
            )
        };
        assert_drawn(&[("2013", old("2013")), ("3.0.0", old("3.0.0"))]);
    }

    /// A tremolo as long as its tuplet says: refused by the limit a MusicXML score has too.
    #[test]
    fn a_tremolo_of_an_mei_without_end_is_refused() {
        let note = r#"<note pname="c" oct="4" dur="2" stem.mod="3slash"/>"#;
        let tremolo = |num: u32| {
            format!("<tuplet num=\"{num}\" numbase=\"2\"><bTrem>{note}</bTrem></tuplet>")
        };
        assert_drawn(&[("as a score has", danced(&tremolo(3), ""))]);
        let engraved = engraved_apart("a.mei", &danced(&tremolo(2_000_000_000), ""));
        assert!(
            matches!(&engraved, Ok(Err(why)) if why.contains("its tremolos never end")),
            "{engraved:?}"
        );
    }

    /// The beat before is repeated, as long as the meter it is in says.
    #[test]
    fn beats_of_an_mei_are_repeated_by_the_meter_they_are_in() {
        let notes = r#"<note pname="c" oct="4" dur="8"/><note pname="e" oct="4" dur="8"/>"#;
        let layer = format!(
            "{notes}<meterSig count=\"4\" unit=\"8\"/>{}",
            "<beatRpt/>".repeat(6)
        );
        let found = struck(&played_mei(danced(&layer, "")));
        let wanted = [60, 64, 64, 64, 64, 64, 64, 64];
        let wanted: Vec<_> = (0..).step_by(250).zip(wanted).collect();
        assert_eq!(found, wanted);
    }

    /// Its name, its voices, what comes after their measure, and when each key is struck.
    type VoicesStruck<'a> = (&'a str, &'a [&'a str], &'a str, &'a [(i64, u8)]);

    fn assert_voices_struck(scores: &[VoicesStruck]) {
        let mut wrong = Vec::new();
        for (name, voices, after, wanted) in scores {
            let voices: Vec<String> = voices.iter().map(|voice| voice.to_string()).collect();
            let after = format!("</measure>{after}");
            let score = voiced(&voices).replacen("</measure>", &after, 1);
            let found = struck(&played_mei(score));
            if found != *wanted {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Not the beat of the voice written before it, but for what the two share.
    #[test]
    fn a_voice_of_an_mei_repeats_its_own_beat() {
        let first = r#"<note pname="c" oct="5" dur="4"/><note pname="d" oct="5" dur="4"/><note pname="e" oct="5" dur="2"/>"#;
        let second =
            r#"<note pname="c" oct="4" dur="4"/><beatRpt/><note pname="a" oct="4" dur="2"/>"#;
        let beam = format!("{BEAM}{LAST}");
        let same = format!("{SAME}<beatRpt/>");
        let note = format!(r#"<note xml:id="o" pname="c" oct="5" dur="4"/>{LAST}"#);
        let same_note = r##"<note sameas="#o"/><beatRpt/>"##;
        assert_voices_struck(&[
            (
                "its own",
                &[first, second],
                "",
                &[
                    (0, 60),
                    (0, 72),
                    (500, 60),
                    (500, 74),
                    (1000, 69),
                    (1000, 76),
                ],
            ),
            (
                "a beam it shares",
                &[&beam, &same],
                "",
                &[(0, 62), (250, 65), (500, 62), (500, 67), (750, 65)],
            ),
            (
                "a note it shares",
                &[&note, same_note],
                "",
                &[(0, 72), (500, 67), (500, 72)],
            ),
        ]);
    }

    /// Whatever they share it by.
    #[test]
    fn what_two_voices_of_an_mei_share_and_repeat_is_heard_once() {
        let chord = format!(
            r#"<chord xml:id="x" dur="4"><note xml:id="y" pname="c" oct="4"/><note xml:id="z" pname="e" oct="4"/></chord>{LAST}"#
        );
        let same_chord =
            r##"<chord sameas="#x"><note sameas="#y"/><note sameas="#z"/></chord><beatRpt/>"##;
        let twice = |beam: &str| format!("{beam}<beatRpt/><beatRpt/>");
        assert_voices_struck(&[
            (
                "a chord and its notes",
                &[&chord, same_chord],
                "",
                &[(0, 60), (0, 64), (500, 60), (500, 64), (500, 67)],
            ),
            (
                "a beam both repeat",
                &[&twice(BEAM), &twice(SAME)],
                "",
                &TWICE_REPEATED,
            ),
        ]);
    }

    /// The two eighths of `BEAM`, then twice again.
    const TWICE_REPEATED: [(i64, u8); 6] = [
        (0, 62),
        (250, 65),
        (500, 62),
        (750, 65),
        (1000, 62),
        (1250, 65),
    ];

    /// These two staves, both of one instrument that says so much of itself.
    fn on_staves(staves: [&str; 2], instrument: &str) -> Vec<(i64, u8)> {
        let defined = r#"<staffDef n="1" lines="5" clef.shape="G" clef.line="2"/>"#;
        let staff = |n: &str| {
            let staff = defined.replacen("n=\"1\"", &format!("n=\"{n}\""), 1);
            staff.replace("/>", &format!(">{instrument}</staffDef>"))
        };
        let second = format!(
            "</staff><staff n=\"2\"><layer n=\"1\">{}</layer></staff>",
            staves[1]
        );
        let score = voiced(&[staves[0].to_owned()])
            .replacen(defined, &format!("{}{}", staff("1"), staff("2")), 1)
            .replacen("</staff>", &second, 1);
        struck(&played_mei(score))
    }

    /// Each staff is played into its own track: the keys are the same.
    #[test]
    fn what_two_staves_of_an_mei_share_and_repeat_is_heard_once() {
        let twice = |beam: &str| format!("{beam}<beatRpt/><beatRpt/>");
        let found = on_staves([&twice(BEAM), &twice(SAME)], "");
        assert_eq!(found, TWICE_REPEATED);
    }

    #[test]
    fn a_staff_of_an_mei_repeats_its_own_beat_in_a_track_it_shares() {
        let second = r#"<note pname="c" oct="5" dur="4"/><beatRpt/>"#;
        let first = format!("{QUARTER}{}", QUARTER.replace("\"c\"", "\"d\""));
        let found = on_staves([&first, second], r#"<instrDef midi.track="1"/>"#);
        assert_eq!(found, [(0, 60), (0, 72), (500, 62), (500, 72)]);
    }

    /// The beat before is another voice's.
    #[test]
    fn a_voice_of_an_mei_that_starts_with_a_repeated_beat_repeats_nothing() {
        let four = QUARTER.repeat(4);
        let next = format!(
            r#"<measure n="2"><staff n="1"><layer n="1">{four}</layer><layer n="2"><beatRpt/></layer></staff></measure>"#
        );
        let wanted: Vec<_> = (0..8).map(|beat| (beat * 500, 60)).collect();
        assert_voices_struck(&[("in its second measure", &[&four], &next, &wanted)]);
    }

    /// The beat of the one it stands for, at its own time, and once for two voices.
    #[test]
    fn a_repeated_beat_of_an_mei_that_stands_for_another_plays_its_beat() {
        let c = r#"<note pname="c" oct="4" dur="4"/>"#;
        let d = r#"<note pname="d" oct="4" dur="4"/>"#;
        let named = r#"<beatRpt xml:id="r"/>"#;
        let same = r##"<beatRpt sameas="#r"/>"##;
        let next = format!(
            "<measure n=\"2\"><staff n=\"1\"><layer n=\"1\">{d}{same}</layer></staff></measure>"
        );
        let three: [(i64, u8); 3] = [(0, 60), (500, 60), (1000, 62)];
        assert_voices_struck(&[
            (
                "after it",
                &[&format!("{c}{named}{d}{same}")],
                "",
                &[&three[..], &[(1500, 60)]].concat(),
            ),
            // It is not known yet: as any other.
            (
                "before it",
                &[&format!("{c}{same}{d}{named}")],
                "",
                &[&three[..], &[(1500, 62)]].concat(),
            ),
            (
                "in the next measure",
                &[&format!("{c}{named}{d}{d}")],
                &next,
                &[&three[..], &[(1500, 62), (2000, 62), (2500, 60)]].concat(),
            ),
            (
                "in another voice, then repeated",
                &[
                    &format!("{c}{named}{LAST}"),
                    &format!("<space dur=\"4\"/>{same}<beatRpt/>"),
                ],
                "",
                &[(0, 60), (500, 60), (1000, 60), (1000, 67)],
            ),
            (
                "in another voice, at another beat",
                &[
                    &format!("{c}{named}{LAST}"),
                    &format!("<space dur=\"4\"/>{d}{d}{same}"),
                ],
                "",
                &[
                    (0, 60),
                    (500, 60),
                    (500, 62),
                    (1000, 62),
                    (1000, 67),
                    (1500, 60),
                ],
            ),
        ]);
    }

    #[test]
    fn many_beats_of_an_mei_are_repeated_without_doubling() {
        let notes = r#"<note pname="c" oct="4" dur="8"/><note pname="e" oct="4" dur="8"/>"#;
        let meter = "<meterSig count=\"4\" unit=\"8\"/>";
        let repeats = "<beatRpt/>".repeat(400);
        assert_drawn(&[
            (
                "after a meter",
                danced(&format!("{notes}{meter}{repeats}"), ""),
            ),
            ("after two", danced(&format!("{meter}{notes}{repeats}"), "")),
        ]);
    }

    #[test]
    fn more_repeated_beats_than_an_mei_has_are_refused() {
        let notes = r#"<note pname="c" oct="4" dur="8"/><note pname="e" oct="4" dur="8"/>"#;
        let engraved = engraved_apart(
            "a.mei",
            &danced(&format!("{notes}{}", "<beatRpt/>".repeat(60_000)), ""),
        );
        assert!(
            matches!(&engraved, Ok(Err(why)) if why.contains("no score has")),
            "{engraved:?}"
        );
    }

    /// Each repeats all that is before it, as long as its `@beatdef` says.
    #[test]
    fn repeats_of_an_mei_that_each_take_all_before_are_refused() {
        let chord = r#"<chord dur="4"><note pname="c" oct="4"/><note pname="e" oct="4"/><note pname="g" oct="4"/><note pname="b" oct="4"/></chord>"#;
        let repeats = |count: u32| -> String {
            (0..count)
                .map(|n| format!("<beatRpt beatdef=\"{}\"/>", 1 << n))
                .collect()
        };
        let score = |count| danced(&format!("{chord}{}", repeats(count)), "");
        assert_drawn(&[("a few", score(4))]);
        let engraved = engraved_apart("a.mei", &score(20));
        assert!(
            matches!(&engraved, Ok(Err(why)) if why.contains("its repeated beats never end")),
            "{engraved:?}"
        );
    }

    /// A score imported into a library, then opened from its file as `gamme <file>` and
    /// `gamme play <file>` open it: when each note starts, its key and its hand, and the pages.
    #[allow(clippy::type_complexity)]
    fn opened(
        name: &str,
        score: &str,
    ) -> std::result::Result<(Vec<(i64, u8, Hand)>, Vec<String>), String> {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(name);
        std::fs::write(&file, score).unwrap();
        crate::library::Library::at(folder.path().join("library"))
            .import(&file)
            .map_err(|why| why.to_string())?;
        let (kind, score) = crate::library::open_score(&file).map_err(|why| why.to_string())?;
        let engraver = Engraver::start(Some(folder.path().join("cache")));
        let engraved = engraver.engrave_score(kind, String::from_utf8(score).unwrap())?;
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?;
        let notes = timeline.notes().iter();
        let notes = notes.map(|note| (note.on_ms.round() as i64, note.key, note.hand));
        Ok((notes.collect(), engraved.pages))
    }

    /// What is drawn on pages, without the names Verovio makes anew each time.
    fn drawn(pages: &[String]) -> Vec<String> {
        let mut before = "";
        let mut shape = Vec::new();
        for (index, text) in pages.iter().flat_map(|page| page.split('"').enumerate()) {
            let name = index % 2 == 1 && before.ends_with("id=");
            let glyph = index % 2 == 1 && before.ends_with("href=");
            before = text;
            if name || glyph {
                // A glyph's own name comes before the one made for the page.
                let kept = text.split('-').next().filter(|_| glyph);
                shape.push(kept.unwrap_or_default().to_owned());
            } else if index % 2 == 1 && text.contains("MilestoneEnd ") {
                // Its class names its start.
                shape.extend(text.split(' ').next().map(str::to_owned));
            } else if !text.contains("</style>") {
                shape.push(text.to_owned());
            }
        }
        shape
    }

    #[test]
    fn staves_declared_after_the_start_of_a_part_are_read() {
        use Hand::{Left, Right};
        let staves = "<staves>2</staves>";
        let bass = "<clef number=\"2\"><sign>F</sign><line>4</line></clef>";
        let late = format!("<attributes>{staves}{bass}</attributes>");
        let low = |step: &str, octave: u8| {
            format!(
                "<note><pitch><step>{step}</step><octave>{octave}</octave></pitch><duration>2</duration><voice>5</voice><type>half</type><staff>2</staff></note>"
            )
        };
        let below = format!(
            "<backup><duration>4</duration></backup>{}{}",
            low("C", 3),
            low("G", 2)
        );
        let ends = format!("{below}</measure>");
        let second = format!("</measure><measure number=\"2\">{late}{WHOLE}{ends}");
        let first = song("</measure>", &ends);
        let one = vec![
            (0, 48, Left),
            (0, 60, Right),
            (500, 62, Right),
            (1000, 43, Left),
            (1000, 64, Right),
            (1500, 60, Right),
        ];
        let two = vec![
            (0, 60, Right),
            (500, 62, Right),
            (1000, 64, Right),
            (1500, 60, Right),
            (2000, 48, Left),
            (2000, 60, Right),
            (3000, 43, Left),
        ];
        for (name, score, wanted) in [
            (
                "before the first note",
                first.replacen("</attributes>", &format!("</attributes>{late}"), 1),
                &one,
            ),
            (
                "after the notes of the first staff",
                first.replacen("<backup>", &format!("{late}<backup>"), 1),
                &one,
            ),
            ("in the second measure", song("</measure>", &second), &two),
        ] {
            let (notes, pages) = opened("a.musicxml", &score).expect(name);
            assert_eq!(&notes, wanted, "{name}");
            // As the same score that says it at once, its clefs too.
            let at_once = score.replacen(&late, "", 1).replacen(
                "</attributes>",
                &format!("{staves}{bass}</attributes>"),
                1,
            );
            let (_, wanted) = opened("a.musicxml", &at_once).expect(name);
            let (drawn, wanted) = (drawn(&pages), drawn(&wanted));
            let same = drawn
                .iter()
                .zip(&wanted)
                .take_while(|(one, other)| one == other);
            let same = same.count();
            let near = |shape: &[String]| {
                shape[same.min(shape.len())..]
                    .iter()
                    .take(8)
                    .cloned()
                    .collect::<String>()
            };
            assert!(
                drawn == wanted,
                "{name}: {} in the place of {}",
                near(&drawn),
                near(&wanted)
            );
        }
    }

    /// Staves declared late are counted as those of the start: none, too many, or notes on one more.
    #[test]
    fn staves_declared_late_are_bounded() {
        let late = |staves: &str, staff: &str| {
            longer(&format!(
                "<attributes><staves>{staves}</staves></attributes>"
            ))
            .replace(
                WHOLE,
                &WHOLE.replace("</type>", &format!("</type><staff>{staff}</staff>")),
            )
        };
        for (staves, staff) in [("32767", "2"), ("2", "3"), ("0x2", "2"), ("0", "1")] {
            let engraved = engraved_apart("a.musicxml", &late(staves, staff));
            let refused = matches!(&engraved, Ok(Err(why)) if why.contains("no score has"));
            assert!(refused, "{staves}, {staff}: {engraved:?}");
        }
    }

    /// The dance with these voices in its measure.
    fn voiced(voices: &[String]) -> String {
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let layer = dance.find("<layer").unwrap()..dance.find("</staff>").unwrap();
        let layers = voices.iter().enumerate();
        let layers = layers.map(|(n, voice)| format!("<layer n=\"{}\">{voice}</layer>", n + 1));
        format!(
            "{}{}{}",
            &dance[..layer.start],
            layers.collect::<String>(),
            &dance[layer.end..]
        )
    }

    #[test]
    fn what_stands_for_what_stands_for_another_is_read() {
        // The only staff is the right hand's.
        use Hand::Right;
        let note = |pname: &str, oct: u8, dur: u8, more: &str| {
            format!("<note pname=\"{pname}\" oct=\"{oct}\" dur=\"{dur}\" {more}/>")
        };
        // A beam, then a note, all three voices have.
        let score = |beam: &str, last: &str, turned: bool| {
            let mut voices = [
                format!(
                    "<beam xml:id=\"x\">{}{}</beam>{}{}",
                    note("c", 4, 8, ""),
                    note("e", 4, 8, ""),
                    note("g", 4, 4, ""),
                    note("c", 5, 2, "xml:id=\"p\"")
                ),
                format!(
                    "<beam xml:id=\"y\" sameas=\"#x\"/>{}{}",
                    note("g", 3, 4, ""),
                    note("c", 5, 2, "xml:id=\"q\" sameas=\"#p\"")
                ),
                format!(
                    "<beam sameas=\"#{beam}\"/>{}{}",
                    note("e", 3, 4, ""),
                    note("c", 5, 2, &format!("sameas=\"#{last}\""))
                ),
            ];
            if turned {
                voices.reverse();
            }
            voiced(&voices)
        };
        let wanted = [
            (0, 60, Right),
            (250, 64, Right),
            (500, 52, Right),
            (500, 55, Right),
            (500, 67, Right),
            (1000, 72, Right),
        ];
        let mut wrong = Vec::new();
        for turned in [false, true] {
            for (name, beam, last) in [("straight", "x", "p"), ("a chain", "y", "q")] {
                let notes = opened("a.mei", &score(beam, last, turned)).map(|(notes, _)| notes);
                if notes.as_deref() != Ok(&wanted) {
                    wrong.push((name, turned, notes));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");

        // In the next measure, for two voices: heard there again, once.
        let voice = |n: u8, of: &str, last: String| {
            format!("<layer n=\"{n}\"><beam sameas=\"#{of}\"/>{last}</layer>")
        };
        let next = format!(
            "</measure><measure n=\"2\"><staff n=\"1\">{}{}</staff></measure>",
            voice(1, "x", note("g", 4, 4, "")),
            voice(2, "y", note("e", 3, 4, ""))
        );
        let more = [
            (2000, 60, Right),
            (2250, 64, Right),
            (2500, 52, Right),
            (2500, 67, Right),
        ];
        let two = score("y", "q", false).replacen("</measure>", &next, 1);
        let notes = opened("a.mei", &two).map(|(notes, _)| notes);
        assert_eq!(notes, Ok([&wanted[..], &more[..]].concat()));

        // A long one, on its own.
        let links = (1..500).map(|n| format!("<beam xml:id=\"b{n}\" sameas=\"#b{}\"/>", n - 1));
        let first = format!(
            "<beam xml:id=\"b0\">{}{}</beam>",
            note("c", 4, 8, ""),
            note("e", 4, 8, "")
        );
        let long = voiced(&[first, links.collect()]);
        let engraved = engraved_apart("a.mei", &long);
        assert_eq!(engraved, Ok(Ok("[60, 64]".into())));
    }

    /// What leads back to itself, or stands for more and more: refused before Verovio.
    #[test]
    fn what_stands_for_itself_or_for_too_much_is_refused() {
        let first = r#"<note pname="c" oct="4" dur="4"/>"#;
        let beam = |id: usize, inside: String| format!("<beam xml:id=\"b{id}\">{inside}</beam>");
        let of = |id: usize| format!("<beam sameas=\"#b{id}\"/>");
        let eighths = r#"<note pname="c" oct="4" dur="8"/>"#.repeat(2);
        let many = |count: usize, each: usize| -> String {
            let more = (1..count).map(|id| beam(id, of(id - 1).repeat(each)));
            beam(0, eighths.clone()) + &more.collect::<String>()
        };
        let scores = [
            ("itself", "<beam xml:id=\"a\" sameas=\"#a\"/>".to_owned()),
            (
                "one another",
                "<beam xml:id=\"a\" sameas=\"#b\"/><beam xml:id=\"b\" sameas=\"#a\"/>".to_owned(),
            ),
            (
                "what holds what stands for it",
                beam(0, of(1)) + &beam(1, of(0)),
            ),
            (
                "the second of a name",
                format!("<beam xml:id=\"b0\">{eighths}</beam>{}", beam(0, of(0))),
            ),
            ("twice as much each time", many(40, 2)),
            // Few enough to be let through, but for how deep they go.
            ("one in another, far down", many(300, 1)),
            ("one in another, for ever", many(5_000, 1)),
            (
                "the same large one, again and again",
                beam(0, eighths.repeat(1_000)) + &of(0).repeat(2_000),
            ),
        ];
        // Almost as much as is let through ends.
        let most = beam(0, eighths.repeat(1_000)) + &of(0).repeat(95);
        let engraved = engraved_apart("a.mei", &dance(first, &(most + first)));
        assert!(matches!(&engraved, Ok(Ok(_))), "{engraved:?}");
        let mut wrong = Vec::new();
        for (name, what) in scores {
            let engraved = engraved_apart("a.mei", &dance(first, &(what + first)));
            if !matches!(&engraved, Ok(Err(why)) if why.contains("no score has")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Names that lead back for Verovio alone: one it reads whole, one it makes for what is played again.
    #[test]
    fn what_stands_for_itself_for_verovio_alone_ends() {
        let first = r#"<note pname="c" oct="4" dur="4"/>"#;
        let again = |link: &str| format!("<beam sameas=\"{link}\"/>").repeat(20_000);
        let whole = format!("<beam xml:id=\"a#\" sameas=\"a#\"/>{}{first}", again("a#"));
        let copied = format!(
            "<beam xml:id=\"x\" sameas=\"#x-rend2\"/>{}{first}",
            again("#x-rend2")
        );
        let twice = r##"<section><expansion plist="#s #s"/><section xml:id="s">"##;
        let copied = dance(first, &copied)
            .replacen("<section>", twice, 1)
            .replacen("</section>", "</section></section>", 1);
        for (name, score) in [
            ("read whole", dance(first, &whole)),
            ("played again", copied),
        ] {
            let engraved = engraved_apart("a.mei", &score);
            assert!(matches!(&engraved, Ok(Err(_))), "{name}: {engraved:?}");
        }
    }

    /// Links deep under elements of many attributes, none of which leads anywhere. As many as
    /// have their checks take a tenth of [`MOST_WORK`] at most, and twice it were the names above each
    /// of them looked for again.
    #[test]
    fn links_to_nothing_are_read_at_once() {
        let attributes: String = (0..900).map(|n| format!(" a{n}=\"\"")).collect();
        let deep = format!(
            "<meiHead><extMeta>{}{}{}</extMeta>",
            format!("<a{attributes}>").repeat(80),
            "<a sameas=\"\"/>".repeat(30_000),
            "</a>".repeat(80)
        );
        let engraved = engraved_apart("a.mei", &dance("<meiHead>", &deep));
        assert_eq!(engraved, Ok(Ok("[60, 64, 67, 72]".into())));
    }

    /// Verovio reads no link of a section, however much it holds.
    #[test]
    fn sections_that_stand_for_others_are_not_counted() {
        let last = r#"<note pname="c" oct="5" dur="4"/>"#;
        let large = format!("{last}{}", r#"<space dur="4"/>"#.repeat(2_000));
        let score = dance(last, &large)
            .replacen("<section>", "<section xml:id=\"s\">", 1)
            .replacen(
                "</section>",
                &format!("</section>{}", "<section sameas=\"#s\"/>".repeat(120)),
                1,
            );
        let engraved = engraved_apart("a.mei", &score);
        assert_eq!(engraved, Ok(Ok("[60, 64, 67, 72]".into())));
    }

    /// The keys heard, and when, of these voices on a staff and of this one written over it.
    fn heard_under_an_ossia(voices: &[&str], over: &str) -> Vec<(i64, u8)> {
        let score = voiced(&voices.iter().map(ToString::to_string).collect::<Vec<_>>())
            .replacen("<staff n=", "<ossia><staff n=", 1)
            .replacen(
                "</staff>",
                &format!("</staff><oStaff n=\"1\"><layer n=\"1\">{over}</layer></oStaff></ossia>"),
                1,
            );
        let (notes, _) = opened("a.mei", &score).unwrap();
        notes.into_iter().map(|(at, key, _)| (at, key)).collect()
    }

    const BEAM: &str = r#"<beam xml:id="o"><note pname="d" oct="4" dur="8"/><note pname="f" oct="4" dur="8"/></beam>"#;
    const SAME: &str = r##"<beam sameas="#o"/>"##;
    const LAST: &str = r#"<note pname="g" oct="4" dur="2"/>"#;

    /// An ossia is not played: what stands for a beam of one is what is heard of it.
    #[test]
    fn what_stands_for_a_beam_of_an_ossia_is_heard() {
        let notes = heard_under_an_ossia(&[&format!("{SAME}{LAST}")], &format!("{BEAM}{LAST}"));
        assert_eq!(notes, [(0, 62), (250, 65), (500, 67)]);
    }

    /// The staff an ossia is written over is played, and what its voices share is heard once.
    #[test]
    fn a_beam_shared_under_an_ossia_is_heard_once() {
        let notes = heard_under_an_ossia(&[&format!("{BEAM}{LAST}"), SAME], LAST);
        assert_eq!(notes, [(0, 62), (250, 65), (500, 67)]);
    }

    /// One part of two says its staves late: the other keeps its own notes, before it or after.
    #[test]
    fn staves_declared_late_leave_the_other_part_as_it_is() {
        let whole = |step: &str, octave: u8, staff: &str| {
            WHOLE
                .replace("<step>C<", &format!("<step>{step}<"))
                .replace("<octave>4<", &format!("<octave>{octave}<"))
                .replace("</type>", &format!("</type>{staff}"))
        };
        let late = format!(
            "<attributes><divisions>1</divisions><staves>2</staves><clef number=\"1\"><sign>G</sign><line>2</line></clef><clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>{}<backup><duration>4</duration></backup>{}",
            whole("E", 5, ""),
            whole("C", 3, "<staff>2</staff>")
        );
        let start = "<attributes><divisions>1</divisions><clef><sign>G</sign><line>2</line></clef></attributes>";
        let plain = longer("");
        let part = plain.find("<part id").unwrap();
        let other = &plain[part..plain.find("</score-partwise>").unwrap()];
        let listed = r#"</score-part><score-part id="P2"><part-name>Two</part-name></score-part>"#;
        let mut wrong = Vec::new();
        for (name, first) in [
            (
                "notes, then staves",
                format!("{start}{}", whole("G", 5, "")),
            ),
            ("staves without a start", String::new()),
        ] {
            let two = format!(
                "<part id=\"P2\"><measure number=\"1\">{first}</measure><measure number=\"2\">{late}</measure></part>"
            );
            let mut wanted = vec![
                (0, 60),
                (500, 62),
                (1000, 64),
                (1500, 60),
                (2000, 48),
                (2000, 60),
                (2000, 76),
            ];
            if !first.is_empty() {
                wanted.insert(1, (0, 79));
            }
            for (place, parts) in [("after", [other, &two]), ("before", [&two, other])] {
                let score = format!("{}{}</score-partwise>", &plain[..part], parts.concat())
                    .replacen("</score-part>", listed, 1);
                let score = match place {
                    "after" => score,
                    _ => score
                        .replace("\"P1\"", "\"P3\"")
                        .replace("\"P2\"", "\"P1\"")
                        .replace("\"P3\"", "\"P2\""),
                };
                let notes = opened("a.musicxml", &score).map(|(notes, _)| {
                    let notes = notes.into_iter().map(|(at, key, _)| (at, key));
                    notes.collect::<Vec<_>>()
                });
                if notes.as_ref() != Ok(&wanted) {
                    wrong.push((name, place, notes));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn meters_of_a_group_that_do_not_say_their_unit_are_read() {
        // A whole measure of rest, as long as its meter says, then a note.
        let rest = |func: &str, meters: &str| {
            let score = voiced(&["<mRest/>".to_owned()]);
            let after = r#"</measure><measure n="2"><staff n="1"><layer n="1"><note pname="c" oct="4" dur="4"/></layer></staff></measure>"#;
            let group = format!("<meterSigGrp func=\"{func}\">{meters}</meterSigGrp>");
            metered(&score.replacen("</measure>", after, 1), &group)
        };
        let common = r#"<meterSig sym="common"/>"#;
        let cut = r#"<meterSig sym="cut"/>"#;
        let three = r#"<meterSig count="3"/>"#;
        let of = |count: u8, unit: u8| format!(r#"<meterSig count="{count}" unit="{unit}"/>"#);
        let mut wrong = Vec::new();
        for (func, meters, start, glyph) in [
            ("mixed", format!("{}{common}", of(3, 4)), 3500, "E08A"),
            ("mixed", format!("{cut}{}", of(3, 8)), 2750, "E08B"),
            ("mixed", format!("{three}{}", of(3, 8)), 2250, "E083"),
            (
                "interchanging",
                format!("{}{common}", of(5, 4)),
                2500,
                "E08A",
            ),
            ("interchanging", format!("{}{cut}", of(2, 8)), 2000, "E08B"),
            ("interchanging", format!("{cut}{three}"), 2000, "E08B"),
            (
                "interchanging",
                format!("{three}{}", of(6, 8)),
                1500,
                "E083",
            ),
        ] {
            let read = opened("a.mei", &rest(func, &meters));
            let right = read.as_ref().is_ok_and(|(notes, pages)| {
                // No unit at all was drawn as a number of many figures, a 7 among them.
                *notes == [(start, 60, Hand::Right)]
                    && pages[0].contains(glyph)
                    && !pages[0].contains("E087")
            });
            if !right {
                wrong.push((func, meters, start, read.map(|(notes, _)| notes)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        for (func, meters) in [
            ("mixed", "<meterSig/>".to_owned()),
            ("mixed", r#"<meterSig count="3" unit="0"/>"#.to_owned()),
            (
                "interchanging",
                format!(r#"{common}<meterSig count="3" unit=""/>"#),
            ),
        ] {
            let engraved = engraved_apart("a.mei", &rest(func, &meters));
            let refused = matches!(&engraved, Ok(Err(why)) if why.contains("no score has"));
            assert!(refused, "{meters}: {engraved:?}");
        }
    }

    /// A voice of its own for each of `count` notes, all after a long silence.
    fn voices(count: usize) -> String {
        let voice = |n| {
            let note = WHOLE.replace("</duration>", &format!("</duration><voice>{n}</voice>"));
            format!("{note}<backup><duration>4</duration></backup>")
        };
        let all: String = (1..=count).map(voice).collect();
        longer(&format!("<forward><duration>900</duration></forward>{all}"))
    }

    /// Small files that ask for more than a score holds: refused before Verovio.
    #[test]
    fn a_score_that_asks_for_too_much_is_refused_before_verovio() {
        let rest = "<note><rest/><duration>4</duration></note>";
        let measures = |count: usize, of: &dyn Fn(usize) -> String| -> String {
            let measure = |n| format!("<measure number=\"{n}\">{}</measure>", of(n));
            let all: String = (2..count).map(measure).collect();
            song("</part>", &format!("{all}</part>"))
        };
        let own =
            |n: usize| WHOLE.replace("</duration>", &format!("</duration><voice>{n}</voice>"));
        let sung = |n: usize| {
            let lyric = format!("<lyric number=\"{n}\"><text>la</text></lyric></note>");
            WHOLE.replace("</note>", &lyric)
        };
        let scores = [
            ("too many voices", voices(100)),
            (
                "voices in hexadecimal",
                voices(1_500).replace("<voice>", "<voice>0x"),
            ),
            ("a voice for each measure", measures(10_000, &own)),
            ("a line of words for each measure", measures(10_000, &sung)),
            (
                "too many dots",
                song("</type>", &format!("</type>{}", "<dot/>".repeat(100_000))),
            ),
            (
                "too many staves in all",
                measures(19_000, &|_| rest.into()).replacen("<key>", "<staves>16</staves><key>", 1),
            ),
        ];
        let mut wrong = Vec::new();
        for (name, score) in scores {
            let engraved = engraved_apart("a.musicxml", &score);
            if !matches!(&engraved, Ok(Err(why)) if why.contains("no score has")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What only Verovio can count, as it reads: it gives up.
    #[test]
    fn a_score_that_makes_verovio_write_without_end_is_refused() {
        let time = |way: &str, lasts: u32| format!("<{way}><duration>{lasts}</duration></{way}>");
        let short = WHOLE.replace("<duration>4<", "<duration>0<");
        let again = format!(
            "{short}{}{short}{}",
            time("forward", 900),
            time("backup", 900)
        );
        let slashes = format!(
            "<attributes><time><beats>1000</beats><beat-type>4</beat-type></time><measure-style><slash type=\"start\"/></measure-style></attributes>{}",
            "<note><rest/><duration>0</duration></note>".repeat(1_900)
        );
        let repeated: String = (2..600)
            .map(|n| {
                format!("<measure number=\"{n}\">{WHOLE}<barline location=\"right\"><repeat direction=\"backward\" times=\"32\"/></barline></measure>")
            })
            .collect();
        let scores = [
            ("a voice back and forth", longer(&again.repeat(900))),
            ("beats without end", longer(&slashes)),
            (
                "repeats of repeats",
                song("</part>", &format!("{repeated}</part>")),
            ),
        ];
        let mut wrong = Vec::new();
        for (name, score) in scores {
            let engraved = engraved_apart("a.musicxml", &score);
            if !matches!(&engraved, Ok(Err(why)) if why.contains("cannot read this score")) {
                wrong.push((name, engraved));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What a measure gives more of than it seems: refused, or read to its end.
    #[test]
    fn a_score_that_multiplies_what_it_holds_ends() {
        let quick = WHOLE.replace("<duration>4<", "<duration>0<");
        let tied = |kind: &str, count: usize| {
            let ties = format!("<tied type=\"{kind}\"/>").repeat(count);
            quick.replace("</note>", &format!("<notations>{ties}</notations></note>"))
        };
        let ties = format!(
            "{}{}{}",
            tied("start", 20_000),
            tied("start", 1).replace("<step>C<", "<step>D<"),
            tied("stop", 20_000)
        );
        let trembling = WHOLE.replace("<duration>4<", "<duration>1<").replace(
            "</note>",
            "<time-modification><actual-notes>32767</actual-notes><normal-notes>1</normal-notes></time-modification><notations><tuplet type=\"start\"/><tuplet type=\"stop\"/><ornaments><tremolo>3</tremolo></ornaments></notations></note>",
        );
        let clef = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>";
        let clefs = voices(60).replace(
            "<forward><duration>900</duration></forward>",
            &clef.repeat(30_000),
        );
        let nowhere = format!(
            "<barline location=\"left\"><ending number=\"\" type=\"start\"/></barline><sound coda=\"c\"/><sound tocoda=\"c\" time-only=\"0\"/>{WHOLE}<barline location=\"right\"><ending number=\"\" type=\"stop\"/></barline></measure><measure number=\"3\">"
        );
        let named = "a".repeat(20_000);
        let notes: String = (0..200)
            .map(|n| quick.replace("<note", &format!("<note id=\"{named}{n}\"")))
            .collect();
        let named = longer(&notes).replace(
            "</measure>",
            "<barline location=\"right\"><repeat direction=\"backward\" times=\"32\"/></barline></measure>",
        );
        let mut ended = Vec::new();
        for (name, score) in [
            ("ties by the thousand", longer(&ties)),
            ("notes that tremble", longer(&trembling.repeat(900))),
            ("clefs for every voice", clefs),
            ("an ending that leads to itself", longer(&nowhere)),
            ("notes of long names", named),
        ] {
            match engraved_apart("a.musicxml", &score) {
                // It took all the memory there was, which only a test bounds.
                Ok(Err(why)) if why.contains("alloc") => ended.push(format!("{name}: {why}")),
                Ok(_) => {}
                Err(how) => ended.push(format!("{name}: {how}")),
            }
        }
        assert!(ended.is_empty(), "{ended:#?}");
    }

    /// Its number was read as a part of a question to the file.
    #[test]
    fn an_ending_whose_number_holds_a_quote_is_drawn() {
        let ending = |at: &str, kind: &str| {
            format!(
                "<barline location=\"{at}\"><ending number=\"one's\" type=\"{kind}\"/></barline>"
            )
        };
        let score = longer(&format!(
            "{}{WHOLE}{}",
            ending("left", "start"),
            ending("right", "stop")
        ));
        let engraved = engraved_apart("a.musicxml", &score);
        assert!(matches!(engraved, Ok(Ok(_))), "{engraved:?}");
    }

    /// Each beat repeats the one before it: the notes were those of a quarter, twice an eighth's, and
    /// doubled with each.
    #[test]
    fn beats_of_an_eighth_are_repeated_without_doubling() {
        let slashes = "<attributes><divisions>2</divisions><time><beats>40</beats><beat-type>8</beat-type></time></attributes><note><pitch><step>C</step><octave>4</octave></pitch><duration>1</duration><type>eighth</type></note><attributes><measure-style><slash type=\"start\"/></measure-style></attributes><note><rest/><duration>39</duration></note>";
        let engraved = engraved_apart("a.musicxml", &longer(slashes));
        assert!(matches!(engraved, Ok(Ok(_))), "{engraved:?}");
    }

    /// Numbers far from what they place: drawn or refused, and Gamme goes on.
    #[test]
    fn a_number_far_from_its_score_closes_nothing() {
        let direction = |offset: &str| {
            format!(
                "<direction><direction-type><words>slow</words></direction-type><offset>{offset}</offset><sound tempo=\"60\"/></direction>"
            )
        };
        let bare = |score: String| score.replace("<divisions>1</divisions>", "");
        let sound = |tempo: &str| format!("<sound tempo=\"{tempo}\"/>");
        let scores = [
            ("an offset far ahead", longer(&direction("2000000000"))),
            ("an offset far behind", longer(&direction("-2000000000"))),
            (
                "an offset past what is counted",
                longer(&format!("{WHOLE}{}", direction("2147483647"))),
            ),
            ("no divisions", bare(longer(&direction("3")))),
            (
                "no divisions, and a note too short for them",
                bare(longer(&direction("3"))).replace("<type>quarter", "<type>breve"),
            ),
            (
                "no divisions, and a time that passes",
                bare(song(
                    "<note>",
                    &format!(
                        "<forward><duration>9000</duration></forward>{}<note>",
                        direction("0")
                    ),
                )),
            ),
            ("a clef far below", song("<line>2<", "<line>32000<")),
            ("a clef far above", song("<line>2<", "<line>-32000<")),
            (
                "a rest far above",
                longer(
                    "<note><rest><display-step>C</display-step><display-octave>200000000</display-octave></rest><duration>1</duration><type>quarter</type></note>",
                ),
            ),
            (
                "a drum far above",
                longer(
                    "<note><unpitched><display-step>C</display-step><display-octave>200000000</display-octave></unpitched><duration>1</duration><type>quarter</type></note>",
                ),
            ),
            (
                "a tempo of nearly none",
                longer(&sound("0.00000000000000000000000000001")),
            ),
            (
                "a tempo without end",
                longer(&sound("100000000000000000000000000000")),
            ),
            (
                "a staff of no size",
                song(
                    "</clef>",
                    "</clef><staff-details><staff-size>0</staff-size></staff-details>",
                ),
            ),
            (
                "a repeat on a staff of no size",
                song(
                    "</clef>",
                    "</clef><staff-details><staff-size>1</staff-size></staff-details>",
                )
                .replace(
                    "</measure>",
                    "<barline location=\"right\"><repeat direction=\"backward\"/></barline></measure>",
                ),
            ),
            (
                "a staff far too large",
                song(
                    "</clef>",
                    "</clef><staff-details><staff-size>2000000000</staff-size></staff-details>",
                ),
            ),
            (
                "a part played far above",
                song(
                    "</clef>",
                    "</clef><transpose><chromatic>2000000000</chromatic></transpose>",
                ),
            ),
            (
                "a tuplet of too many",
                song(
                    "</type>",
                    "</type><time-modification><actual-notes>32749</actual-notes><normal-notes>32719</normal-notes></time-modification><notations><tuplet type=\"start\"/></notations>",
                ),
            ),
        ];
        let mut ended = Vec::new();
        for (name, score) in scores {
            if let Err(how) = engraved_apart("a.musicxml", &score) {
                ended.push(format!("{name}: {how}"));
            }
        }
        assert!(ended.is_empty(), "{ended:#?}");
    }

    /// What Verovio reads of a score, as the MEI it says it in.
    fn read_as_mei(score: &str) -> String {
        let cache = tempfile::tempdir().unwrap();
        let mut toolkit = Toolkit::new(Some(cache.path())).unwrap();
        assert!(ffi::set_input_from(toolkit.0.pin_mut(), "musicxml"));
        assert!(ffi::load_data(toolkit.0.pin_mut(), score).unwrap());
        ffi::get_mei(toolkit.0.pin_mut(), "{}").unwrap()
    }

    /// After a whole note, as far ahead as a number goes.
    #[test]
    fn what_is_placed_far_ahead_is_not_put_before_its_measure() {
        let offset = "<offset>2147483647</offset>";
        let mut wrong = Vec::new();
        for (name, placed) in [
            (
                "dir",
                format!(
                    "<direction><direction-type><words>slow</words></direction-type>{offset}</direction>"
                ),
            ),
            (
                "harm",
                format!(
                    "<harmony><root><root-step>C</root-step></root><kind>major</kind>{offset}</harmony>"
                ),
            ),
            ("tempo", format!("<sound tempo=\"60\">{offset}</sound>")),
        ] {
            let mei = read_as_mei(&longer(&format!("{WHOLE}{placed}")));
            let document = document(&mei).unwrap();
            let element = document
                .descendants()
                .find(|it| it.has_tag_name(("http://www.music-encoding.org/ns/mei", name)));
            let place = element.and_then(|it| it.attribute("tstamp"));
            let place = place.and_then(|place| place.parse::<f64>().ok());
            if place.is_none_or(|place| place < 5.0) {
                wrong.push((name, place));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// The length of a measure of many beats, each counted in millions, is not lost.
    #[test]
    fn a_clef_after_a_measure_of_many_beats_is_put_at_its_end() {
        let millions = |score: String| {
            score
                .replace("<divisions>1<", "<divisions>1000000<")
                .replace("<duration>1<", "<duration>1000000<")
                .replace("<duration>4<", "<duration>4000000<")
                .replace("<beats>4<", "<beats>600<")
                .replace("<beat-type>4<", "<beat-type>128<")
        };
        let bass = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>";
        let mei = read_as_mei(&millions(longer(bass)));
        let first = &mei[mei.find("<measure").unwrap()..mei.find("</measure>").unwrap()];
        let clef = first
            .find("<clef")
            .expect("the clef is in the first measure");
        let note = first.rfind("<note").unwrap();
        assert!(clef > note, "the clef comes before the last note");
    }

    /// 5,000 measures of silence, each of 4,000 quarter notes, then a note: past what times it.
    #[test]
    fn a_note_after_a_silence_of_years_is_refused() {
        let silent = "<attributes><time><beats>1000</beats><beat-type>1</beat-type></time><measure-style><multiple-rest>5000</multiple-rest></measure-style></attributes>";
        let measures = "</measure><measure number=\"3\">".repeat(5_000);
        let engraved = engraved_apart("a.musicxml", &longer(&format!("{silent}{measures}")));
        assert!(
            matches!(&engraved, Ok(Err(why)) if why.contains("measures never end")),
            "{engraved:?}"
        );
    }

    /// Figures under no note, in two measures: those of the second start with it.
    #[test]
    fn figures_are_placed_from_the_start_of_their_measure() {
        let figures = "<figured-bass><figure><figure-number>6</figure-number></figure><duration>4</duration></figured-bass>";
        let next = "</measure><measure number=\"3\">";
        let mei = read_as_mei(&longer(&format!("{figures}{next}{figures}")));
        let document = document(&mei).unwrap();
        let harms = document
            .descendants()
            .filter(|it| it.tag_name().name() == "harm");
        let places: Vec<f64> = harms
            .map(|it| it.attribute("tstamp").unwrap().parse().unwrap())
            .collect();
        assert_eq!(places, [1.0, 1.0]);
    }

    /// Two parts that are silent together for several measures, as long as each other or not: a dynamic
    /// of the first stays in the measure of its note.
    #[test]
    fn a_dynamic_after_measures_of_silence_stays_with_its_note() {
        let loud = format!(
            "<direction><direction-type><dynamics><ff/></dynamics></direction-type></direction>{}",
            WHOLE.replace("<step>C<", "<step>B<")
        );
        let start = format!("{COUNTED}{WHOLE}");
        let numbers: Vec<String> = (1..=20).map(|n: u8| n.to_string()).collect();
        let mut wrong = Vec::new();
        for other in [5, 2] {
            let silent = |count: u8| {
                format!(
                    "<attributes><measure-style><multiple-rest>{count}</multiple-rest></measure-style></attributes><note><rest/><duration>4</duration></note>"
                )
            };
            let (silent_first, silent_second) = (silent(5), silent(other));
            let of = |silent: &str, late: &str| -> String {
                let measure = |(place, number): (usize, &String)| {
                    let held = match place {
                        0 => start.as_str(),
                        3 => silent,
                        17 => late,
                        _ => WHOLE,
                    };
                    format!("<measure number=\"{number}\">{held}</measure>")
                };
                numbers.iter().enumerate().map(measure).collect()
            };
            let score = parts_of(&of(&silent_first, &loud), &of(&silent_second, WHOLE));
            let mei = read_as_mei(&score);
            let document = document(&mei).unwrap();
            let measure_of = |found: &dyn Fn(&roxmltree::Node) -> bool| {
                let one = document.descendants().find(found)?;
                one.ancestors().find(|it| it.tag_name().name() == "measure")
            };
            let note = measure_of(&|it| it.attribute("pname") == Some("b"));
            let dynamic = measure_of(&|it| it.tag_name().name() == "dynam");
            assert!(note.is_some() && dynamic.is_some(), "{other}: {mei}");
            if note != dynamic {
                wrong.push(other);
            }
        }
        assert!(wrong.is_empty(), "beside silences of {wrong:?} measures");
    }

    /// A score of two parts, each its measures.
    fn parts_of(first: &str, second: &str) -> String {
        format!(
            "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part><score-part id=\"P2\"><part-name>Flute</part-name></score-part></part-list><part id=\"P1\">{first}</part><part id=\"P2\">{second}</part></score-partwise>"
        )
    }

    /// Two parts of these measures, each its number and what it holds.
    fn parts(first: &[(&str, &str)], second: &[(&str, &str)]) -> Engraved {
        let part = |measures: &[(&str, &str)]| -> String {
            measures
                .iter()
                .map(|(n, held)| format!("<measure number=\"{n}\">{held}</measure>"))
                .collect()
        };
        let score = parts_of(&part(first), &part(second));
        let cache = tempfile::tempdir().unwrap();
        Engraver::start(Some(cache.path().into()))
            .engrave_score(Kind::MusicXml, score)
            .unwrap()
    }

    /// How many measures two parts play, and how many notes start with each.
    fn together(first: &[(&str, &str)], second: &[(&str, &str)]) -> Vec<usize> {
        let engraved = parts(first, second);
        let starts = engraved.events.iter().filter(|it| it.measure_on.is_some());
        starts.map(|it| it.on.len()).collect()
    }

    const COUNTED: &str = "<attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>";

    #[test]
    fn parts_are_put_together_whatever_the_numbers_of_their_measures() {
        let start = format!("{COUNTED}{WHOLE}");
        let first = [("1", start.as_str()), ("2", WHOLE)];
        for numbers in [["5", "6"], ["2", "1"], ["", ""]] {
            let second = [(numbers[0], start.as_str()), (numbers[1], WHOLE)];
            assert_eq!(together(&first, &second), [2, 2], "{numbers:?}");
        }
    }

    /// What two parts play: when, in milliseconds, and the key.
    fn heard(first: &[(&str, &str)], second: &[(&str, &str)]) -> Vec<(i64, u8)> {
        let engraved = parts(first, second);
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let mut heard: Vec<(i64, u8)> = timeline
            .notes()
            .iter()
            .map(|it| (it.on_ms.round() as i64, it.key))
            .collect();
        heard.sort_unstable();
        heard
    }

    /// An upbeat of a beat, then two whole notes, in both parts.
    #[test]
    fn an_upbeat_in_every_part_is_played_before_the_rest() {
        let upbeat = WHOLE
            .replace("<duration>4<", "<duration>1<")
            .replace("<type>whole<", "<type>quarter<");
        let upbeat = format!("{COUNTED}{upbeat}");
        let measures = |numbers: [&'static str; 3]| {
            let [first, second, third] = numbers;
            [(first, upbeat.as_str()), (second, WHOLE), (third, WHOLE)]
        };
        for (first, second) in [
            (["0", "1", "2"], ["0", "1", "2"]),
            (["1", "2", "3"], ["1", "2", "3"]),
            (["0", "1", "2"], ["1", "2", "3"]),
            (["1", "2", "3"], ["0", "1", "2"]),
        ] {
            assert_eq!(
                heard(&measures(first), &measures(second)),
                [
                    (0, 60),
                    (0, 60),
                    (500, 60),
                    (500, 60),
                    (2_500, 60),
                    (2_500, 60)
                ],
                "{first:?} {second:?}"
            );
        }
    }

    /// Each measure is a note of its own, the same in both parts: what is heard, and when, says which
    /// were put together.
    #[test]
    fn the_notes_of_two_parts_are_played_where_each_has_them() {
        const STEPS: [(&str, u8); 3] = [("C", 0), ("D", 2), ("E", 4)];
        // Of each part, the measures it has: the number, and which of the three it is.
        type Has = &'static [(&'static str, usize)];
        let cases: [(&str, Has, Has); 9] = [
            (
                "numbered alike",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("1", 0), ("2", 1), ("3", 2)],
            ),
            (
                "numbered apart",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("7", 0), ("8", 1), ("9", 2)],
            ),
            (
                "the first counts from 0",
                &[("0", 0), ("1", 1), ("2", 2)],
                &[("1", 0), ("2", 1), ("3", 2)],
            ),
            (
                "the second counts from 0",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("0", 0), ("1", 1), ("2", 2)],
            ),
            (
                "the first gives a number twice",
                &[("1", 0), ("1", 1), ("2", 2)],
                &[("1", 0), ("2", 1), ("3", 2)],
            ),
            (
                "the second gives a number twice",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("1", 0), ("1", 1), ("2", 2)],
            ),
            (
                "only the first has an upbeat",
                &[("0", 0), ("1", 1), ("2", 2)],
                &[("1", 1), ("2", 2)],
            ),
            (
                "the second has no second measure",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("1", 0), ("3", 2)],
            ),
            (
                "the second has no first measure",
                &[("1", 0), ("2", 1), ("3", 2)],
                &[("2", 1), ("3", 2)],
            ),
        ];
        let mut wrong = Vec::new();
        for (name, first, second) in cases {
            let held = |has: Has, octave: u8| -> Vec<(&str, String)> {
                let measure = |(index, &(number, which)): (usize, &(&'static str, usize))| {
                    let note = WHOLE
                        .replace("<step>C<", &format!("<step>{}<", STEPS[which].0))
                        .replace("<octave>4<", &format!("<octave>{octave}<"));
                    let start = if index == 0 { COUNTED } else { "" };
                    (number, format!("{start}{note}"))
                };
                has.iter().enumerate().map(measure).collect()
            };
            let (above, below) = (held(first, 5), held(second, 4));
            let above: Vec<_> = above.iter().map(|(n, it)| (*n, it.as_str())).collect();
            let below: Vec<_> = below.iter().map(|(n, it)| (*n, it.as_str())).collect();
            let heard = heard(&above, &below);
            // Four beats of half a second each.
            let of = |has: Has, key: u8| {
                has.iter()
                    .map(move |&(_, which)| (which as i64 * 2_000, key + STEPS[which].1))
            };
            let mut expected: Vec<(i64, u8)> = of(first, 72).chain(of(second, 60)).collect();
            expected.sort_unstable();
            if heard != expected {
                wrong.push(format!("{name}: {heard:?}, not {expected:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The measures of a part, numbered from `first`: a letter is a whole note of that name, `-` a
    /// measure of silence, and a figure one that says as many are silent from it on.
    fn silences(first: usize, octave: u8, measures: &str) -> String {
        let silent = "<note><rest measure=\"yes\"/><duration>4</duration></note>";
        let measure = |(index, what): (usize, char)| {
            let start = if index == 0 { COUNTED } else { "" };
            let held = match what {
                '-' => silent.to_owned(),
                '1'..='9' => format!(
                    "<attributes><measure-style><multiple-rest>{what}</multiple-rest></measure-style></attributes>{silent}"
                ),
                step => WHOLE
                    .replace("<step>C<", &format!("<step>{step}<"))
                    .replace("<octave>4<", &format!("<octave>{octave}<")),
            };
            format!(
                "<measure number=\"{}\">{start}{held}</measure>",
                first + index
            )
        };
        measures.chars().enumerate().map(measure).collect()
    }

    /// How many measures a score plays, and its notes: when, in milliseconds, and the key.
    fn played_or_why(score: String) -> Result<(usize, Vec<(i64, u8)>)> {
        let kind = match score.starts_with("<mei") {
            true => Kind::Mei,
            false => Kind::MusicXml,
        };
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().into()));
        let engraved = engraver.engrave_score(kind, score)?;
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)?;
        let measures = engraved.events.iter().filter(|it| it.measure_on.is_some());
        let notes = timeline.notes().iter();
        let mut notes: Vec<(i64, u8)> = notes.map(|it| (it.on_ms.round() as i64, it.key)).collect();
        notes.sort_unstable();
        Ok((measures.count(), notes))
    }

    /// Parts that say they are silent for other numbers of measures: each note is played in its own.
    /// A silence of several measures is drawn as one only where every part is silent through it.
    #[test]
    fn parts_silent_for_other_numbers_of_measures_keep_their_notes_in_place() {
        // The number of the first measure of each part, its measures, and how many are drawn.
        type Part = (usize, &'static str);
        let cases: [(&str, Part, Part, usize); 10] = [
            ("as long", (1, "C3--DE"), (1, "C3--DE"), 4),
            ("the second shorter", (1, "C4---DE"), (1, "C2-DEFG"), 7),
            ("the second longer", (1, "C2-DEFG"), (1, "C4---DE"), 7),
            ("only the first silent", (1, "C3--DE"), (1, "CDEFGA"), 6),
            ("only the second silent", (1, "CDEFGA"), (1, "C3--DE"), 6),
            ("only the first says so", (1, "C3--DE"), (1, "C---DE"), 4),
            ("only the second says so", (1, "C---DE"), (1, "C3--DE"), 4),
            ("cut in two", (1, "C5----D"), (1, "C2-3--D"), 5),
            ("no upbeat in the second", (0, "CD3--E"), (1, "D3--E"), 4),
            ("a note before its end", (1, "C3-DEF"), (1, "C3-DEF"), 6),
        ];
        let mut wrong = Vec::new();
        for (name, first, second, drawn) in cases {
            let of = |(number, measures): Part, octave: u8| {
                let measures = measures.chars().enumerate();
                measures.filter_map(move |(index, step)| {
                    let step = "C.D.EF.G.A.B".find(step).filter(|_| step.is_alphabetic())?;
                    let at = (number + index - first.0) as i64 * 2_000;
                    Some((at, 12 * (octave + 1) + step as u8))
                })
            };
            let mut expected: Vec<(i64, u8)> = of(first, 5).chain(of(second, 4)).collect();
            expected.sort_unstable();
            let score = parts_of(
                &silences(first.0, 5, first.1),
                &silences(second.0, 4, second.1),
            );
            let played = played_or_why(score);
            if played != Ok((drawn, expected.clone())) {
                wrong.push(format!("{name}: {played:?}, not {drawn} and {expected:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// These measures with `what` written in the one of this number, at its start or at its end.
    fn with(measures: &str, number: usize, at_start: bool, what: &str) -> String {
        let open = format!("<measure number=\"{number}\">");
        let start = measures.find(&open).unwrap() + open.len();
        let at = match at_start {
            true => start,
            false => start + measures[start..].find("</measure>").unwrap(),
        };
        format!("{}{what}{}", &measures[..at], &measures[at..])
    }

    /// What is written inside a silence of several measures is read: they are then drawn one by one.
    #[test]
    fn what_is_written_inside_a_silence_of_several_measures_is_kept() {
        let first = silences(1, 5, "C---D");
        let second = silences(1, 4, "C3--D");
        let mut wrong = Vec::new();
        for (name, what, read) in [
            (
                "a dynamic",
                "<direction><direction-type><dynamics><ff/></dynamics></direction-type></direction>",
                "<dynam ",
            ),
            (
                "a chord's name",
                "<harmony><root><root-step>C</root-step></root><kind>major</kind></harmony>",
                "<harm ",
            ),
            (
                "a clef",
                "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>",
                "shape=\"F\"",
            ),
            (
                "a key",
                "<attributes><key><fifths>2</fifths></key></attributes>",
                "sig=\"2s\"",
            ),
            (
                "a meter",
                "<attributes><time><beats>8</beats><beat-type>8</beat-type></time></attributes>",
                "count=\"8\"",
            ),
        ] {
            let mei = read_as_mei(&parts_of(&with(&first, 3, true, what), &second));
            if !mei.contains(read) {
                wrong.push(format!("{name} is lost"));
            }
        }
        let repeat = "<barline location=\"right\"><repeat direction=\"backward\"/></barline>";
        let repeated = |number: usize, first: &str, second: &str| {
            parts_of(
                &with(&silences(1, 5, first), number, false, repeat),
                &with(&silences(1, 4, second), number, false, repeat),
            )
        };
        let quicker = with(&first, 3, true, "<sound tempo=\"240\"/>");
        // How many measures are played, and when both parts have a note.
        for (name, score, measures, notes) in [
            (
                "a tempo",
                parts_of(&quicker, &second),
                5,
                vec![(0, 0), (6_000, 2)],
            ),
            (
                "a repeat at its end",
                repeated(4, "C---D", "C3--D"),
                9,
                vec![(0, 0), (8_000, 0), (16_000, 2)],
            ),
            (
                "a repeat inside",
                repeated(3, "C3--D", "C3--D"),
                8,
                vec![(0, 0), (6_000, 0), (14_000, 2)],
            ),
            (
                "a repeat after its first measure",
                repeated(2, "C3--D", "C3--D"),
                7,
                vec![(0, 0), (4_000, 0), (12_000, 2)],
            ),
            (
                "a repeat at the end of the piece",
                repeated(4, "C3--", "C3--"),
                8,
                vec![(0, 0), (8_000, 0)],
            ),
        ] {
            let both = |&(at, step): &(i64, u8)| [(at, 60 + step), (at, 72 + step)];
            let expected = Ok((measures, notes.iter().flat_map(both).collect()));
            let played = played_or_why(score);
            if played != expected {
                wrong.push(format!("{name}: {played:?}, not {expected:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A part on two staves is silent with the other and does not say so, its first silent measure
    /// holding a word too: the silence lasts as long as the other says.
    #[test]
    fn a_silence_lasts_as_long_whatever_the_measure_of_another_part_holds() {
        let word = "<direction><direction-type><words>slow</words></direction-type></direction>";
        let both = |note: &str| {
            format!(
                "{}<backup><duration>4</duration></backup>{}",
                note.replace("</note>", "<staff>1</staff></note>"),
                note.replace("</note>", "<voice>5</voice><staff>2</staff></note>")
            )
        };
        let silent = both("<note><rest measure=\"yes\"/><duration>4</duration></note>");
        let note = both(WHOLE);
        let start = COUNTED.replace("</attributes>", "<staves>2</staves></attributes>");
        let held = [
            format!("{start}{note}"),
            format!("{word}{silent}"),
            silent.clone(),
            silent,
            note,
        ];
        let second: String = (1..)
            .zip(&held)
            .map(|(number, held)| format!("<measure number=\"{number}\">{held}</measure>"))
            .collect();
        let played = played_or_why(parts_of(&silences(1, 5, "C3--C"), &second));
        let three = |at| [(at, 60), (at, 60), (at, 72)];
        assert_eq!(played, Ok((3, [three(0), three(8_000)].concat())));
    }

    /// The second part has no measure for the upbeat of the first: what it writes in its measure 2
    /// stays there, the clef it changes to at the end of it too.
    #[test]
    fn a_part_without_the_upbeat_keeps_its_dynamics_and_its_clefs_in_place() {
        let loud =
            "<direction><direction-type><dynamics><ff/></dynamics></direction-type></direction>";
        let bass = "<attributes><clef><sign>F</sign><line>4</line></clef></attributes>";
        let first = silences(0, 5, "CDEF");
        let second = silences(1, 4, "DEF").replace(
            "<measure number=\"2\">",
            &format!("<measure number=\"2\">{loud}"),
        );
        let second = second.replace(
            "<measure number=\"3\">",
            &format!("<measure number=\"3\">{bass}"),
        );
        let mei = read_as_mei(&parts_of(&first, &second));
        let document = document(&mei).unwrap();
        let measure_of = |found: &dyn Fn(&roxmltree::Node) -> bool| {
            let one = document.descendants().find(found)?;
            let measure = one.ancestors().find(|it| it.tag_name().name() == "measure");
            measure?.attribute("n")
        };
        let dynamic = measure_of(&|it| it.tag_name().name() == "dynam");
        let clef =
            measure_of(&|it| it.tag_name().name() == "clef" && it.attribute("shape") == Some("F"));
        assert_eq!((dynamic, clef), (Some("2"), Some("2")), "{mei}");
    }

    /// A tempo no MIDI file can say was played at another one. It is refused, wherever it is written.
    #[test]
    fn a_tempo_that_cannot_be_played_is_refused() {
        let half = WHOLE
            .replace("<duration>4<", "<duration>2<")
            .replace("<type>whole<", "<type>half<");
        let sound = |tempo: &str| format!("<sound tempo=\"{tempo}\"/>");
        let score = |start: &str, middle: &str| {
            // The last tempo of the measure is an ordinary one.
            let last = match middle {
                "" => String::new(),
                _ => sound("60"),
            };
            format!(
                "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list><part id=\"P1\"><measure number=\"1\">{COUNTED}{start}{half}{middle}{half}{last}</measure></part></score-partwise>"
            )
        };
        // An MEI may say it before any measure.
        let mei = |tempo: &str| {
            format!(
                r#"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><meiHead><fileDesc><titleStmt><title>Dance</title></titleStmt><pubStmt/></fileDesc></meiHead><music><body><mdiv><score><scoreDef meter.count="4" meter.unit="4" midi.bpm="{tempo}"><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2"/></staffGrp></scoreDef><section><measure n="1"><staff n="1"><layer n="1"><note pname="c" oct="4" dur="2"/><note pname="c" oct="4" dur="2"/></layer></staff></measure></section></score></mdiv></body></music></mei>"#
            )
        };
        let mut wrong = Vec::new();
        for tempo in ["0.01", "3", "1000000000", "100000000000000000000"] {
            for (place, score) in [
                ("first", score(&sound(tempo), "")),
                ("inside", score("", &sound(tempo))),
                ("before the measures", mei(tempo)),
            ] {
                let played = played_or_why(score);
                if !matches!(&played, Err(why) if why.contains("tempo")) {
                    wrong.push(format!("{tempo}, {place}: {played:?}"));
                }
            }
        }
        // As slow and as fast as no one plays, and right.
        for (tempo, second) in [("3.6", 33_333), ("60", 2_000), ("12000", 10)] {
            let played = played_or_why(score(&sound(tempo), ""));
            if played != Ok((1, vec![(0, 60), (second, 60)])) {
                wrong.push(format!("{tempo}: {played:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A score of silences of two measures is read as fast as one of as many measures, each silent by
    /// itself, and in half its work: the start of each silence was looked for among all the measures.
    #[test]
    fn many_silences_of_several_measures_are_read_as_fast_as_single_ones() {
        // It stops at its last measure, which cannot be read: nothing is drawn.
        let stop = "<direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>1e999</per-minute></metronome></direction-type></direction>";
        let cache = tempfile::tempdir().unwrap();
        let read = |measures: &str| {
            let part = silences(1, 4, measures);
            let score = format!(
                "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list><part id=\"P1\">{part}<measure number=\"last\">{stop}</measure></part></score-partwise>"
            );
            let mut toolkit = Toolkit::new(Some(cache.path())).unwrap();
            assert!(ffi::set_input_from(toolkit.0.pin_mut(), "musicxml"));
            // Not the time that passes, which another test may take more of from one than the other.
            let before = work(libc::RUSAGE_THREAD);
            assert!(ffi::load_data(toolkit.0.pin_mut(), &score).is_err());
            work(libc::RUSAGE_THREAD) - before
        };
        let single = read(&format!("{}C", "-".repeat(18_000)));
        let several = read(&format!("{}C", "2-".repeat(9_000)));
        assert!(
            several < single,
            "{several:?}, and {single:?} for single ones"
        );
    }

    /// The song, then `count` measures of slashes, `beats` in each.
    fn slashes(count: usize, beats: usize) -> String {
        let start = format!(
            "<attributes><time><beats>{beats}</beats><beat-type>4</beat-type></time><measure-style><slash type=\"start\"/></measure-style></attributes>"
        );
        let rest = format!("<note><rest/><duration>{beats}</duration></note>");
        let measures: String = (0..count)
            .map(|n| {
                let start = if n == 0 { start.as_str() } else { "" };
                format!("<measure number=\"{}\">{start}{rest}</measure>", n + 2)
            })
            .collect();
        song("</part>", &format!("{measures}</part>"))
    }

    /// Just under 10,000 slashes are played, and just over are stopped.
    #[test]
    fn slashes_are_played_up_to_their_bound() {
        let played = |count: usize| match engraved_apart("a.musicxml", &slashes(count, 40)) {
            Ok(Ok(_)) => "played".to_owned(),
            Ok(Err(how)) | Err(how) => how,
        };
        assert_eq!(played(249), "played");
        let over = played(251);
        assert!(over.contains("silences never end"), "{over}");
    }

    #[test]
    fn a_rest_of_no_measure_moves_no_other() {
        let none = format!(
            "{COUNTED}<attributes><measure-style><multiple-rest>0</multiple-rest></measure-style></attributes><note><rest/><duration>4</duration></note>"
        );
        let measures = [("1", none.as_str()), ("2", WHOLE), ("3", WHOLE)];
        assert_eq!(together(&measures, &measures), [0, 2, 2]);
    }

    /// Its reader runs the tools a text names, which open files.
    #[test]
    fn verovio_has_no_reader_of_humdrum() {
        let cache = tempfile::tempdir().unwrap();
        let mut toolkit = Toolkit::new(Some(cache.path())).unwrap();
        ffi::set_input_from(toolkit.0.pin_mut(), "humdrum");
        let read = ffi::load_data(toolkit.0.pin_mut(), "**kern\n*M4/4\n4c\n4d\n4e\n4f\n*-\n");
        assert!(!read.unwrap());
    }

    #[test]
    fn the_resources_are_unpacked_once_into_the_cache() {
        let cache = tempfile::tempdir().unwrap();
        let cache = cache.path().join("gamme");
        let folder = unpack(&cache, "5.0.0-dev+abc").unwrap();
        assert_eq!(folder, cache.join("verovio-5.0.0-dev_abc"));
        let font = folder.join("fonts/Leipzig.woff2");
        assert!(font.is_file(), "the default font");

        // Found, not unpacked again: a file taken away stays away.
        std::fs::remove_file(&font).unwrap();
        assert_eq!(unpack(&cache, "5.0.0-dev+abc").unwrap(), folder);
        assert!(!font.exists());

        // Nothing else is left in the cache.
        let entries: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries, ["verovio-5.0.0-dev_abc"]);
    }

    #[test]
    fn the_notes_of_an_mei_say_their_staff_and_key() {
        let mei = r#"<mei xmlns="http://www.music-encoding.org/ns/mei"><music><body><mdiv><score><section>
            <measure xml:id="m1"><staff n="1"><layer n="1">
              <chord><note xml:id="n1" pname="e" oct="5"/><note xml:id="n2" pname="g" oct="5"><accid accid="s"/></note></chord>
            </layer></staff><staff n="2"><layer n="1"><note xml:id="n3" pname="c" oct="3"/><note pname="d" oct="3"/></layer></staff></measure>
            </section></score></mdiv></body></music></mei>"#;
        let found = written(&document(mei).unwrap());
        assert_eq!(found.len(), 3);
        assert_eq!(
            found["n1"],
            Written {
                staff: 1,
                key: Some(76),
                octave: 0
            }
        );
        assert_eq!(
            found["n2"].key,
            Some(80),
            "the key played, its sharp counted"
        );
        assert_eq!(
            found["n3"],
            Written {
                staff: 2,
                key: Some(48),
                octave: 0
            }
        );
        assert!(document("<mei").is_err());
    }

    #[test]
    fn the_notes_of_an_mei_say_how_they_are_spelled() {
        let mei = r#"<mei xmlns="http://www.music-encoding.org/ns/mei"><music><body><mdiv><score><section>
            <measure><staff n="1"><layer n="1">
              <note xml:id="n1" pname="f" oct="5" accid.ges="s"/><note xml:id="n2" pname="b" oct="4"><accid accid="f"/></note>
              <chord staff="2"><note xml:id="n3" pname="c" oct="4"/></chord><note xml:id="n4"/>
            </layer></staff></measure>
            </section></score></mdiv></body></music></mei>"#;
        let found = spelled(&document(mei).unwrap());
        let is = |letter, alter, written, crossed| Spelled {
            letter,
            alter,
            written,
            crossed,
        };
        let wanted = [
            ("n1", is(3, 1, false, false)),
            ("n2", is(6, -1, true, false)),
            ("n3", is(0, 0, false, true)),
        ];
        let wanted = HashMap::from(wanted.map(|(id, spelled)| (id.to_owned(), spelled)));
        assert_eq!(found, wanted);
    }

    #[test]
    fn the_fingers_of_an_mei_are_those_written_on_its_notes() {
        let mei = r##"<mei xmlns="http://www.music-encoding.org/ns/mei"><music><body><mdiv><score><section>
            <measure><staff n="1"><layer n="1">
              <chord xml:id="c1"><note xml:id="n1"/><note xml:id="n2"/></chord><note xml:id="n3"/><note xml:id="n4"/><note xml:id="n5"/>
            </layer></staff>
            <fing startid="#n1">1</fing><fing startid="#n2"><rend>5</rend></fing>
            <fing startid="#n3"> 3-2 </fing><fing startid="#n4">4</fing><fing startid="#n4">5</fing>
            <fing startid="#c1">2</fing><fing tstamp="1">2</fing><fing startid="#n5">x</fing></measure>
            </section></score></mdiv></body></music></mei>"##;
        let found = fingers(&document(mei).unwrap(), &[], &HashMap::new());
        let wanted = [("n1", 1), ("n2", 5), ("n3", 3), ("n4", 4)];
        let wanted = HashMap::from(wanted.map(|(id, finger)| (id.to_owned(), finger)));
        assert_eq!(found, wanted);
        for text in ["", "0", "6", "12", "p", "()", "(12)"] {
            assert_eq!(finger(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_slurs_and_phrases_of_an_mei_say_the_notes_they_start_and_end_on() {
        let mei = r##"<mei xmlns="http://www.music-encoding.org/ns/mei"><music><body><mdiv><score><section>
            <measure><staff n="1"><layer n="1">
              <chord xml:id="c1"><note xml:id="n1"/><note xml:id="n2"/></chord><note xml:id="n3"/><note xml:id="n4"/>
            </layer></staff>
            <slur startid="#c1" endid="#n3"/><phrase startid="#n3" endid="#n4"/>
            <slur startid="#n1" endid="#gone"/><slur tstamp="1" tstamp2="0m+2"/></measure>
            </section></score></mdiv></body></music></mei>"##;
        let found = slurs(&document(mei).unwrap());
        let owned = |from: &str, to: &str| (from.to_owned(), to.to_owned());
        assert_eq!(found, [owned("n1", "n3"), owned("n3", "n4")]);
    }

    /// A score of these measures, as it is played.
    fn played(meter: (u8, u8), measures: &[String]) -> (Engraved, Timeline) {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let score = measured(meter, measures);
        let engraved = engraver.engrave_score(Kind::MusicXml, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        (engraved, timeline)
    }

    /// The score of a [`played`] one.
    fn measured(meter: (u8, u8), measures: &[String]) -> String {
        let (beats, unit) = meter;
        let mut score = format!(
            r#"<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list><part id="P1"><measure number="1"><attributes><divisions>2</divisions><time><beats>{beats}</beats><beat-type>{unit}</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>"#
        );
        score += &measures.join("</measure><measure number=\"2\">");
        score += "</measure></part></score-partwise>";
        score
    }

    /// A note of a [`played`] score: "C5", or "R" for a rest, of this many eighths (0 for a grace
    /// note), and what else it holds.
    fn note(name: &str, eighths: u8, voice: u8, more: &str) -> String {
        let what = match name.split_at(1) {
            ("R", _) => "<rest/>".to_owned(),
            (step, octave) => {
                format!("<pitch><step>{step}</step><octave>{octave}</octave></pitch>")
            }
        };
        let (length, kind) = match eighths {
            0 => (String::new(), "eighth"),
            1 => ("<duration>1</duration>".into(), "eighth"),
            2 => ("<duration>2</duration>".into(), "quarter"),
            4 => ("<duration>4</duration>".into(), "half"),
            _ => unreachable!("{eighths}"),
        };
        // A grace note and a note of a chord say so first.
        let (first, last) = more.split_once('|').unwrap_or(("", more));
        format!("<note>{first}{what}{length}<voice>{voice}</voice><type>{kind}</type>{last}</note>")
    }

    fn tempo(bpm: u16) -> String {
        format!(
            r#"<direction><direction-type><words>x</words></direction-type><sound tempo="{bpm}"/></direction>"#
        )
    }

    /// When each note starts, to the millisecond, the cursor being there too.
    fn starts((engraved, timeline): &(Engraved, Timeline)) -> Vec<i64> {
        for note in timeline.notes() {
            let id = timeline.element(note).expect("its engraved note is found");
            let there = engraved.events.iter().any(|event| {
                event.on.iter().any(|on| on == id) && (event.tstamp - note.on_ms).abs() < 1.5
            });
            assert!(there, "no cursor at {}", note.on_ms);
        }
        let notes = timeline.notes().iter();
        notes.map(|note| note.on_ms.round() as i64).collect()
    }

    #[test]
    fn a_tempo_that_changes_inside_a_measure_is_played_from_there() {
        let q = note("C4", 2, 1, "");
        let four = q.repeat(4);
        let measures = [
            format!("{}{q}{q}{}{q}{q}", tempo(60), tempo(120)),
            four.clone(),
            // Given at its end: it is the next measure's.
            format!("{four}{}", tempo(60)),
            format!(r#"{four}<barline location="right"><repeat direction="backward"/></barline>"#),
        ];
        let once = [
            0, 1000, 2000, 2500, // from 60 to 120
            3000, 3500, 4000, 4500, //
            5000, 5500, 6000, 6500, //
            7000, 8000, 9000, 10_000,
        ];
        let twice: Vec<i64> = [0, 11_000]
            .iter()
            .flat_map(|pass| once.map(|at| at + pass))
            .collect();
        let score = played((4, 4), &measures);
        assert_eq!(starts(&score), twice);
        let measures: Vec<_> = (0..8)
            .map(|at| score.1.measure_start_ms(at).unwrap().round())
            .collect();
        let wanted = [0., 3000., 5000., 7000., 11_000., 14_000., 16_000., 18_000.];
        assert_eq!(measures, wanted);
        assert!((score.1.duration_ms() - 22_000.).abs() < 1.);
    }

    #[test]
    fn a_tempo_inside_a_measure_is_placed_by_the_meter_s_own_beats() {
        let e = note("C4", 1, 1, "");
        let three = e.repeat(3);
        let measure = format!("{}{three}{}{three}", tempo(60), tempo(120));
        let score = played((6, 8), &[measure]);
        assert_eq!(starts(&score), [0, 500, 1000, 1500, 1750, 2000]);
    }

    #[test]
    fn a_first_tempo_given_after_the_first_beat_is_the_piece_s() {
        let q = note("C4", 2, 1, "");
        let score = played((4, 4), &[format!("{q}{}{q}{q}{q}", tempo(60))]);
        assert_eq!(starts(&score), [0, 1000, 2000, 3000]);
    }

    #[test]
    fn a_piece_whose_tempo_changes_with_its_measures_is_left_as_verovio_times_it() {
        let mut events: Vec<Event> = [(0., 0., "m1"), (4., 2000.4, "m2"), (8., 6000.4, "m3")]
            .map(|(qstamp, tstamp, measure)| Event {
                qstamp,
                tstamp,
                measure_on: Some(measure.into()),
                ..Event::default()
            })
            .into();
        let before = events.clone();
        let mei = r#"<mei xmlns="http://www.music-encoding.org/ns/mei"><scoreDef meter.unit="4" midi.bpm="120"/>
            <measure xml:id="m1"/><measure xml:id="m2"><tempo tstamp="1" midi.bpm="60"/><tempo tstamp="1.001" midi.bpm="60"/></measure><measure xml:id="m3"/></mei>"#;
        let mei = document(mei).unwrap();
        // Not even read as a MIDI file.
        let midi = b"as it is".to_vec();
        let timed = follow_tempi(&mut events, midi.clone(), &tempi(&mei)).unwrap();
        assert_eq!(timed, midi);
        assert_eq!(events, before);
    }

    #[test]
    fn the_tempi_of_an_mei_are_placed_by_its_meter_its_notes_and_its_definitions() {
        let places = |meters: &str, tempo: &str| -> Vec<(f64, f64)> {
            let mei = format!(
                r#"<mei xmlns="http://www.music-encoding.org/ns/mei"><scoreDef>{meters}</scoreDef><measure xml:id="m">{tempo}</measure></mei>"#
            );
            let mei = document(&mei).unwrap();
            let found = tempi(&mei);
            let places = found.of_measure["m"].iter().map(|said| match said.place {
                Place::After(after) => (after, said.bpm),
                Place::On => unreachable!(),
            });
            places.collect()
        };
        let group = |func: &str, meters: [(u8, u8); 2]| {
            let meters =
                meters.map(|(count, unit)| format!(r#"<meterSig count="{count}" unit="{unit}"/>"#));
            let meters = meters.concat();
            format!(r#"<meterSigGrp func="{func}">{meters}</meterSigGrp>"#)
        };
        let third = r#"<tempo tstamp="3" mm="30" mm.unit="2"/>"#;
        let either = group("interchanging", [(3, 4), (6, 8)]);
        assert_eq!(places(&either, third), [(2., 60.)]);
        let mixed = group("mixed", [(3, 8), (2, 4)]);
        assert_eq!(places(&mixed, third), [(1., 60.)]);
        // One of the group that says no unit counts in quarters, whatever came before.
        let silent = r#"<meterSig count="2" unit="2"/><meterSigGrp func="mixed"><meterSig count="3"/><meterSig count="1" unit="2"/></meterSigGrp>"#;
        assert_eq!(places(silent, third), [(2., 60.)]);

        // On a chord, after a tempo said between two measures.
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let notes = r#"<note pname="c" oct="4" dur="4"/>"#;
        let chord = r#"<chord xml:id="c" dur="4"><note pname="c" oct="4"/></chord>"#;
        let second = format!(
            r##"</measure><scoreDef midi.bpm="60"/><measure n="2"><staff n="1"><layer n="1">{notes}{notes}{chord}{notes}</layer></staff><tempo staff="1" startid="#c" midi.bpm="120">x</tempo></measure>"##
        );
        let score = dance.replacen("</measure>", &second, 1);
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver.engrave_score(Kind::Mei, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let wanted = [0, 500, 1000, 1500, 2000, 3000, 4000, 4500];
        assert_eq!(starts(&(engraved, timeline)), wanted);
    }

    #[test]
    fn a_clef_in_the_silence_of_a_triplet_moves_no_note() {
        let q = note("C4", 2, 1, "").replace("<duration>2<", "<duration>3<");
        let measure = format!(
            "<attributes><divisions>3</divisions></attributes>{q}<forward><duration>1</duration></forward><attributes><clef><sign>F</sign><line>4</line></clef></attributes><forward><duration>2</duration></forward>{q}{q}"
        );
        assert_eq!(starts(&played((4, 4), &[measure])), [0, 1000, 1500]);
    }

    /// The start ("down", "up") or the end ("stop") of an 8va, on no staff in particular.
    fn line(kind: &str) -> String {
        format!(
            r#"<direction><direction-type><octave-shift type="{kind}" size="8"/></direction-type></direction>"#
        )
    }

    #[test]
    fn an_octave_line_written_before_going_back_moves_no_note() {
        let go = |way: &str, by: u8| format!("<{way}><duration>{by}</duration></{way}>");
        let four = |voice: u8| {
            ["C4", "D4", "E4", "F4"]
                .map(|it| note(it, 2, voice, ""))
                .concat()
        };
        let above = [
            go("forward", 4),
            line("down"),
            go("backup", 4),
            four(1),
            line("stop"),
        ];
        let below = [
            note("G4", 4, 1, ""),
            note("G4", 4, 1, ""),
            go("backup", 4),
            line("up"),
            go("forward", 4),
            go("backup", 8),
            four(2),
            line("stop"),
        ];
        for (measure, wanted) in [
            (above.concat(), vec![60, 62, 64, 65]),
            (below.concat(), vec![60, 62, 64, 65, 67, 67]),
        ] {
            let (_, timeline) = played((4, 4), &[measure]);
            let mut keys: Vec<u8> = timeline.notes().iter().map(|note| note.key).collect();
            keys.sort_unstable();
            assert_eq!(keys, wanted);
        }
    }

    #[test]
    fn a_grace_note_tied_to_its_note_is_held_and_silences_no_other() {
        let start = r#"<notations><tied type="start"/></notations>"#;
        let stop = r#"<notations><tied type="stop"/></notations>"#;
        let measures = [
            // Two grace notes, each tied to its own in the chord.
            [
                note("G4", 2, 1, ""),
                note("C5", 0, 1, &format!("<grace slash=\"yes\"/>|{start}")),
                note("E5", 0, 1, &format!("<grace slash=\"yes\"/>|{start}")),
                note("C5", 4, 1, stop),
                note("E5", 4, 1, &format!("<chord/>|{stop}")),
                note("A4", 2, 1, ""),
            ]
            .concat(),
            // A later tie of the same key, its end written before its start.
            [
                note("R", 2, 1, ""),
                note("C5", 2, 1, stop),
                note("R", 4, 1, ""),
                "<backup><duration>8</duration></backup>".into(),
                note("C5", 2, 2, start),
                note("R", 2, 2, ""),
                note("R", 4, 2, ""),
            ]
            .concat(),
            // On the measure's first beat, a grace note that takes its time from the note.
            [
                note("D5", 0, 1, &format!("<grace/>|{start}")),
                note("D5", 4, 1, stop),
                note("B4", 4, 1, ""),
            ]
            .concat(),
        ];
        let (_, timeline) = played((4, 4), &measures);
        let found: Vec<(u8, f64, f64)> = timeline
            .notes()
            .iter()
            .map(|note| (note.key, note.on_ms, note.off_ms))
            .collect();
        let wanted = [
            (67, 0., 500.),
            (72, 441., 1500.),
            (76, 471., 1500.),
            (69, 1500., 2000.),
            (72, 2000., 3000.),
            (74, 4000., 5000.),
            (71, 5000., 6000.),
        ];
        let near = |a: f64, b: f64| (a - b).abs() < 10.;
        let same = found.len() == wanted.len()
            && found.iter().zip(&wanted).all(|(found, wanted)| {
                found.0 == wanted.0 && near(found.1, wanted.1) && near(found.2, wanted.2)
            });
        assert!(same, "{found:?}");
    }

    /// The notes of a score as they are read: each its name, the octave it is written at, and the one
    /// it sounds at.
    fn octaves_read(score: &str) -> Vec<String> {
        let cache = tempfile::tempdir().unwrap();
        let mut toolkit = Toolkit::new(Some(cache.path())).unwrap();
        ffi::set_input_from(toolkit.0.pin_mut(), "musicxml");
        assert!(ffi::load_data(toolkit.0.pin_mut(), score).unwrap());
        let mei = ffi::get_mei(toolkit.0.pin_mut(), "{}").unwrap();
        let mei = document(&mei).unwrap();
        let notes = mei
            .descendants()
            .filter(|it| it.has_tag_name((MEI, "note")));
        let said = notes.map(|note| {
            let [name, written] = ["pname", "oct"].map(|it| note.attribute(it).unwrap());
            let sounds = note.attribute("oct.ges").unwrap_or(written);
            format!("{name}{written} {sounds}")
        });
        said.collect()
    }

    const MEI: &str = "http://www.music-encoding.org/ns/mei";

    /// A voice is written whole before the one an 8va starts in, or ends in: it is under the line where
    /// the line is, and nowhere else.
    #[test]
    fn a_voice_written_before_an_octave_line_is_under_it() {
        let first = ["C5", "D5", "E5", "F5"].map(|it| note(it, 2, 1, ""));
        let first = first.concat() + "<backup><duration>8</duration></backup>";
        let (low, high) = (note("C4", 4, 2, ""), note("A4", 4, 2, ""));
        let starts = format!("{first}{low}{}{high}{}", line("down"), line("stop"));
        let ends = [
            format!("{}{first}{low}{high}", line("down")),
            format!("{first}{low}{}{high}", line("stop")),
        ];
        let start = ["c5 5", "d5 5", "e4 5", "f4 5", "c4 4", "a3 4"];
        let under = ["c4 5", "d4 5", "e4 5", "f4 5", "c3 4", "a3 4"];
        let end = ["c4 5", "d4 5", "e5 5", "f5 5", "c3 4", "a4 4"];
        let keys = [60, 69, 72, 74, 76, 77];
        let mut wrong = Vec::new();
        for (name, measures, read, times) in [
            ("starts", vec![starts], start.to_vec(), 1),
            ("ends", ends.to_vec(), [under, end].concat(), 2),
        ] {
            let found = octaves_read(&measured((4, 4), &measures));
            let (_, timeline) = played((4, 4), &measures);
            let mut heard: Vec<u8> = timeline.notes().iter().map(|note| note.key).collect();
            heard.sort_unstable();
            let mut wanted = keys.repeat(times);
            wanted.sort_unstable();
            if found != read || heard != wanted {
                wrong.push((name, found, heard));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The second part's only staff is not the score's first.
    #[test]
    fn an_octave_line_of_no_staff_is_of_its_own_part() {
        let first = format!("{COUNTED}{WHOLE}");
        let high = WHOLE.replace("<octave>4<", "<octave>5<");
        let second = format!("{COUNTED}{}{high}{}", line("down"), line("stop"));
        assert_eq!(
            heard(&[("1", first.as_str())], &[("1", second.as_str())]),
            [(0, 60), (0, 72)]
        );
    }

    /// The notes of the wanted keys in a [`played`] score, each its key, when it is struck and when it
    /// is let go, to a tick or so.
    fn assert_struck(score: &(Engraved, Timeline), wanted: &[(u8, f64, f64)]) {
        let notes = score.1.notes().iter();
        let found: Vec<(u8, f64, f64)> = notes
            .filter(|note| wanted.iter().any(|it| it.0 == note.key))
            .map(|note| (note.key, note.on_ms, note.off_ms))
            .collect();
        let near = |a: f64, b: f64| (a - b).abs() < 15.;
        let same = found.len() == wanted.len()
            && found.iter().zip(wanted).all(|(found, wanted)| {
                found.0 == wanted.0 && near(found.1, wanted.1) && near(found.2, wanted.2)
            });
        assert!(same, "{found:?}");
    }

    /// As long as at any other tempo, some 29 ms, whatever the measure's last one.
    #[test]
    fn a_grace_note_is_as_long_as_its_own_tempo_says() {
        let q = note("C4", 2, 1, "");
        let grace = |name: &str| note(name, 0, 1, "<grace slash=\"yes\"/>|");
        let measures = [
            // The second is before a note that starts with the new tempo.
            [
                tempo(40),
                q.clone(),
                grace("D5"),
                q.clone(),
                tempo(160),
                grace("E5"),
                q.repeat(2),
            ]
            .concat(),
            // Still at the tempo of the measure before.
            format!("{q}{}{q}{}{q}{q}", grace("F5"), tempo(40)),
        ];
        let wanted = [(74, 1471., 1500.), (76, 2971., 3000.), (77, 4096., 4125.)];
        assert_struck(&played((4, 4), &measures), &wanted);
    }

    #[test]
    fn an_arpeggio_is_as_slow_as_its_own_tempo_says() {
        let q = note("C4", 2, 1, "");
        let up = "<notations><arpeggiate/></notations>";
        let measure = [
            tempo(40),
            q.clone(),
            note("D5", 2, 1, up),
            note("F5", 2, 1, &format!("<chord/>|{up}")),
            tempo(160),
            q.repeat(2),
        ];
        let wanted = [(74, 1500., 3000.), (77, 1529., 3000.)];
        assert_struck(&played((4, 4), &[measure.concat()]), &wanted);
    }

    #[test]
    fn a_tempo_of_an_mei_on_a_rest_is_played_from_there() {
        let dance = std::fs::read_to_string(fixture("short-dance.mei")).unwrap();
        let q = r#"<note pname="c" oct="4" dur="4"/>"#;
        let second = format!(
            r##"</measure><measure n="2"><staff n="1"><layer n="1">{q}<rest xml:id="r" dur="4"/>{q}{q}</layer></staff><tempo staff="1" startid="#r" midi.bpm="60">x</tempo></measure>"##
        );
        let score = dance.replacen("</measure>", &second, 1);
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver.engrave_score(Kind::Mei, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let wanted = [0, 500, 1000, 1500, 2000, 3500, 4500];
        assert_eq!(starts(&(engraved, timeline)), wanted);
    }

    /// The beam is written in a reading that is not played: what stands for it is what is heard.
    #[test]
    fn what_stands_for_a_beam_of_a_reading_left_aside_is_heard() {
        let read = r#"<app><lem><beam><note pname="d" oct="4" dur="8"/><note pname="f" oct="4" dur="8"/></beam></lem><rdg><beam xml:id="x"><note pname="c" oct="5" dur="8"/><note pname="e" oct="5" dur="8"/></beam></rdg></app>"#;
        let low = r#"<note pname="g" oct="3" dur="4"/>"#;
        let score = voiced(&[
            format!("{read}{LAST}"),
            format!("<beam sameas=\"#x\"/>{low}"),
        ]);
        let notes = opened("a.mei", &score).map(|(notes, _)| {
            let notes = notes.into_iter().map(|(at, key, _)| (at, key));
            notes.collect::<Vec<_>>()
        });
        let wanted = [(0, 62), (0, 72), (250, 65), (250, 76), (500, 55), (500, 67)];
        assert_eq!(notes.as_deref(), Ok(&wanted[..]));
    }

    /// What a line is written before or after, at the same time or not, says what it is over.
    #[test]
    fn an_octave_line_is_over_the_notes_it_is_written_around() {
        let grace = |name: &str| note(name, 0, 1, "<grace slash=\"yes\"/>|");
        let half = |name: &str, voice: u8, staff: &str| note(name, 4, voice, staff);
        let back = "<backup><duration>8</duration></backup>";
        let graces = [
            note("C5", 2, 1, ""),
            grace("D5"),
            line("down"),
            note("E5", 2, 1, ""),
            grace("F5"),
            line("stop"),
            half("G5", 1, ""),
        ];
        // The next note read is of the other staff.
        let first = line("down").replace("</direction>", "<staff>1</staff></direction>");
        let staves = [
            half("C5", 1, "<staff>1</staff>"),
            half("D5", 1, "<staff>1</staff>"),
            first,
            back.into(),
            half("C3", 2, "<staff>2</staff>").repeat(2),
        ];
        let late = [
            line("down"),
            half("C5", 1, ""),
            half("D5", 1, ""),
            back.into(),
            line("stop"),
            half("C4", 2, "").repeat(2),
        ];
        let mut wrong = Vec::new();
        for (name, measure, wanted) in [
            (
                "grace notes",
                graces.concat(),
                vec!["c5 5", "d5 5", "e4 5", "f4 5", "g5 5"],
            ),
            (
                "another staff",
                staves.concat(),
                vec!["c5 5", "d5 5", "c3 3", "c3 3"],
            ),
            (
                "stopped after going back",
                late.concat(),
                vec!["c4 5", "d4 5", "c4 4", "c4 4"],
            ),
        ] {
            let score = measured((4, 4), &[measure]);
            let found = octaves_read(&score.replacen("</time>", "</time><staves>2</staves>", 1));
            if found != wanted {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// An MEI score, as it is played.
    fn played_mei(score: String) -> (Engraved, Timeline) {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver.engrave_score(Kind::Mei, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        (engraved, timeline)
    }

    #[test]
    fn a_grace_note_of_a_reading_left_aside_is_let_go() {
        let read = r#"<app><lem><note pname="d" oct="4" dur="4"/></lem><rdg><beam xml:id="x"><note pname="c" oct="5" dur="8"/><note pname="b" oct="4" dur="8" grace="unacc"/><note pname="e" oct="5" dur="8"/></beam></rdg></app>"#;
        let score = voiced(&[
            format!("{read}{LAST}"),
            r##"<beam sameas="#x"/>"##.to_owned(),
        ]);
        assert_struck(&played_mei(score), &[(71, 250., 279.)]);
    }

    /// A tuplet that holds a beam is as long as what the beam holds: the next measure waits for it.
    #[test]
    fn what_stands_for_a_tuplet_of_a_beam_takes_its_time() {
        let note = |pname: &str, oct: u8, dur: u8| {
            format!(r#"<note pname="{pname}" oct="{oct}" dur="{dur}"/>"#)
        };
        let three = ["c", "d", "e"].map(|pname| note(pname, 5, 8)).concat();
        let read = format!(
            r#"<app><lem>{}</lem><rdg><tuplet xml:id="x" num="3" numbase="2"><beam>{three}</beam></tuplet></rdg></app>"#,
            note("d", 4, 4)
        );
        let more = format!(
            r##"</measure><measure n="2"><staff n="1"><layer n="1"><tuplet sameas="#x"/>{}</layer></staff></measure><measure n="3"><staff n="1"><layer n="1">{}</layer></staff></measure>"##,
            note("g", 4, 4),
            note("a", 4, 4)
        );
        let score = voiced(&[format!("{read}{LAST}")]).replacen("</measure>", &more, 1);
        let (_, timeline) = played_mei(score);
        let notes = timeline.notes().iter();
        let found: Vec<_> = notes
            .map(|note| (note.on_ms.round() as i64, note.key))
            .collect();
        let wanted = [
            (0, 62),
            (500, 67),
            (1500, 72),
            (1667, 74),
            (1833, 76),
            (2000, 67),
            (2500, 69),
        ];
        assert_eq!(found, wanted);
    }

    /// A reading that is played, and one left aside whose beam others stand for.
    const ASIDE: &str = r#"<app><lem><beam><note pname="d" oct="4" dur="8"/><note pname="f" oct="4" dur="8"/></beam></lem><rdg><beam xml:id="x"><note pname="c" oct="5" dur="8"/><note pname="e" oct="5" dur="8"/></beam></rdg></app>"#;

    /// When each note is struck, in milliseconds, and its key.
    fn struck((_, timeline): &(Engraved, Timeline)) -> Vec<(i64, u8)> {
        let notes = timeline.notes().iter();
        let mut struck: Vec<_> = notes
            .map(|note| (note.on_ms.round() as i64, note.key))
            .collect();
        struck.sort_unstable();
        struck
    }

    /// The dance of these voices, with these tempi in its measure and this one before it.
    fn paced(voices: &[String], tempi: &str, first: &str) -> String {
        let score = voiced(voices).replacen("</measure>", &format!("{tempi}</measure>"), 1);
        let first = format!("meter.unit=\"4\" midi.bpm=\"{first}\"");
        score.replacen("meter.unit=\"4\"", &first, 1)
    }

    #[test]
    fn a_beam_left_aside_that_is_stood_for_twice_in_a_measure_is_heard_twice() {
        let score = played_mei(voiced(&[
            format!("{ASIDE}{LAST}"),
            r##"<beam sameas="#x"/>"##.repeat(2),
        ]));
        let wanted = [
            (0, 62),
            (0, 72),
            (250, 65),
            (250, 76),
            (500, 67),
            (500, 72),
            (750, 76),
        ];
        assert_eq!(struck(&score), wanted);
        starts(&score);
    }

    /// On the first beat of a measure, then on the second of a slower one.
    #[test]
    fn a_beam_left_aside_that_is_stood_for_in_two_measures_is_heard_in_each() {
        let a = r#"<note pname="a" oct="4" dur="4"/>"#;
        let more = format!(
            r##"</measure><measure n="2"><staff n="1"><layer n="1"><beam sameas="#x"/>{a}</layer></staff></measure><measure n="3"><staff n="1"><layer n="1">{a}<beam sameas="#x"/></layer></staff><tempo staff="1" tstamp="1" midi.bpm="60">x</tempo></measure>"##
        );
        let score = voiced(&[format!("{ASIDE}{LAST}")]).replacen("</measure>", &more, 1);
        let score = played_mei(score);
        let wanted = [
            (0, 62),
            (250, 65),
            (500, 67),
            (1500, 72),
            (1750, 76),
            (2000, 69),
            (2500, 69),
            (3500, 72),
            (4000, 76),
        ];
        assert_eq!(struck(&score), wanted);
        starts(&score);
    }

    const QUARTER: &str = r#"<note pname="c" oct="4" dur="4"/>"#;

    /// 120 is also what a piece that says none is played at.
    #[test]
    fn a_grace_note_before_a_piece_slows_from_120_is_as_long_as_120_says() {
        let graces = ["d", "e"]
            .map(|name| format!(r#"<note pname="{name}" oct="5" dur="8" grace="unacc"/>"#));
        let voice = format!("{QUARTER}{}{}", graces.concat(), QUARTER.repeat(3));
        let slower = r#"<tempo staff="1" tstamp="3" midi.bpm="60">x</tempo>"#;
        let score = played_mei(paced(&[voice], slower, "120"));
        assert_struck(&score, &[(74, 441., 471.), (76, 471., 500.)]);
    }

    /// The measure's second voice says the first tempo of it, after the first voice said the last.
    #[test]
    fn the_tempo_a_measure_leaves_is_its_last_one_whatever_is_written_last() {
        let q = note("C4", 2, 1, "");
        let rests = note("R", 4, 2, "").repeat(2);
        let back = "<backup><duration>8</duration></backup>";
        let measures = [
            format!("{q}{q}{}{q}{q}{back}{}{rests}", tempo(160), tempo(40)),
            format!(
                "{q}{}{}",
                note("E5", 0, 1, "<grace slash=\"yes\"/>|"),
                q.repeat(3)
            ),
        ];
        // Two beats at 40, then all at 160.
        assert_struck(&played((4, 4), &measures), &[(76, 4096., 4125.)]);
    }

    /// The note it leads to starts with the new tempo, and it is before that note.
    #[test]
    fn a_tempo_on_a_grace_note_is_played_from_the_beat_it_leads_to() {
        let voice = format!(
            r#"{}<note xml:id="g" pname="d" oct="5" dur="8" grace="unacc"/>{QUARTER}<note pname="b" oct="4" dur="4"/>"#,
            QUARTER.repeat(2)
        );
        let slower = r##"<tempo staff="1" startid="#g" midi.bpm="30">x</tempo>"##;
        let score = played_mei(paced(&[voice], slower, "120"));
        // A key is let go a tick early, 17 ms at this tempo.
        assert_struck(&score, &[(74, 971., 1000.), (71, 3000., 4983.)]);
    }

    #[test]
    fn a_tempo_on_a_space_is_played_from_there() {
        let spaces = r#"<space dur="4"/><space xml:id="s" dur="4"/><space dur="2"/>"#;
        let slower = r##"<tempo staff="1" startid="#s" midi.bpm="60">x</tempo>"##;
        let voices = [QUARTER.repeat(4), spaces.to_owned()];
        let score = played_mei(paced(&voices, slower, "120"));
        assert_eq!(starts(&score), [0, 500, 1500, 2500]);
    }

    /// Four quarters, the third one named.
    fn third_named() -> String {
        let third = r#"<note xml:id="t" pname="c" oct="4" dur="4"/>"#;
        format!("{}{third}{QUARTER}", QUARTER.repeat(2))
    }

    #[test]
    fn a_tempo_of_a_reading_left_aside_is_not_played() {
        let tempi = r##"<app><lem><tempo staff="1" startid="#t" midi.bpm="60">x</tempo></lem><rdg><tempo staff="1" startid="#t" midi.bpm="30">y</tempo></rdg></app>"##;
        let score = played_mei(paced(&[third_named()], tempi, "120"));
        assert_eq!(starts(&score), [0, 500, 1000, 2000]);
    }

    /// Verovio looks at the beat only when there is no such note.
    #[test]
    fn a_tempo_that_names_a_note_and_a_beat_is_on_the_note() {
        let tempi = r##"<tempo staff="1" startid="#t" tstamp="2" midi.bpm="60">x</tempo>"##;
        let score = played_mei(paced(&[third_named()], tempi, "120"));
        assert_eq!(starts(&score), [0, 500, 1000, 2000]);
    }

    /// Of two readings, the one left aside says another tempo, by its beat too.
    #[test]
    fn a_tempo_by_its_beat_in_a_reading_left_aside_is_not_played() {
        let tempi = r#"<app><lem><tempo staff="1" tstamp="3" midi.bpm="60">x</tempo></lem><rdg><tempo staff="1" tstamp="2" midi.bpm="30">y</tempo></rdg></app>"#;
        let score = played_mei(paced(&[third_named()], tempi, "120"));
        assert_eq!(starts(&score), [0, 500, 1000, 2000]);
    }

    /// Whether it holds its notes or stands for another, and whatever beat the tempo says too.
    #[test]
    fn a_tempo_that_names_a_beam_is_played_from_its_first_note() {
        let named = BEAM.replace("\"o\"", "\"b\"");
        let tuplet = format!("<tuplet xml:id=\"b\" num=\"2\" numbase=\"2\">{BEAM}</tuplet>");
        let stands = format!("{BEAM}{QUARTER}<beam xml:id=\"b\" sameas=\"#o\"/>{QUARTER}");
        let holds = |what: &str| format!("{}{what}{QUARTER}", QUARTER.repeat(2));
        let written = vec![0, 500, 1000, 1500, 2000];
        let mut wrong = Vec::new();
        for (name, voice, beat, wanted) in [
            ("a beam", holds(&named), "", written.clone()),
            ("a tuplet", holds(&tuplet), "", written.clone()),
            ("a beat too", holds(&named), "tstamp=\"2\"", written),
            (
                "one that stands for another",
                stands,
                "",
                vec![0, 250, 500, 1000, 1500, 2000],
            ),
        ] {
            let slower =
                format!("<tempo staff=\"1\" startid=\"#b\" {beat} midi.bpm=\"60\">x</tempo>");
            let found = starts(&played_mei(paced(&[voice], &slower, "120")));
            if found != wanted {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// At another beat of its measure or of the next one, before it or after, for one voice or two.
    #[test]
    fn a_beam_stood_for_at_another_beat_is_heard_there_too() {
        let g = r#"<note pname="g" oct="4" dur="4"/>"#;
        let tremolo = r#"<fTrem xml:id="o"><note pname="d" oct="4" dur="4"/><note pname="f" oct="4" dur="4"/></fTrem>"#;
        let graced = BEAM.replacen(
            "<note",
            "<note pname=\"b\" oct=\"4\" dur=\"8\" grace=\"unacc\"/><note",
            1,
        );
        let next = format!(
            "</measure><measure n=\"2\"><staff n=\"1\"><layer n=\"1\">{g}{SAME}</layer></staff></measure>"
        );
        let first = vec![(0, 62), (250, 65), (500, 67), (1000, 62), (1250, 65)];
        let mut wrong = Vec::new();
        for (name, voices, more, wanted) in [
            (
                "after it",
                vec![format!("{BEAM}{g}{SAME}")],
                "",
                first.clone(),
            ),
            (
                "before it",
                vec![format!("{SAME}{g}{BEAM}")],
                "",
                first.clone(),
            ),
            (
                "for two voices",
                vec![
                    format!("{BEAM}{g}{SAME}"),
                    format!("<space dur=\"2\"/>{SAME}"),
                ],
                "",
                first.clone(),
            ),
            (
                "a tremolo",
                vec![format!("{tremolo}{g}<fTrem sameas=\"#o\"/>")],
                "",
                first.clone(),
            ),
            // Before the beat, but on the first one of a measure: 29.3 ms, and a note struck between two
            // ticks of the MIDI, 4.17 ms each, is on the first. The beam in the middle is the one written.
            (
                "with a grace note",
                vec![format!("{SAME}{g}{graced}{g}{SAME}")],
                "",
                vec![
                    (0, 71),
                    (29, 62),
                    (250, 65),
                    (500, 67),
                    (967, 71),
                    (1000, 62),
                    (1250, 65),
                    (1500, 67),
                    (1967, 71),
                    (2000, 62),
                    (2250, 65),
                ],
            ),
            (
                "in the next measure",
                vec![format!("{BEAM}{g}{SAME}{g}")],
                next.as_str(),
                [
                    &first[..],
                    &[(1500, 67), (2000, 67), (2500, 62), (2750, 65)],
                ]
                .concat(),
            ),
        ] {
            let mut score = voiced(&voices);
            if !more.is_empty() {
                score = score.replacen("</measure>", more, 1);
            }
            let score = played_mei(score);
            let found = struck(&score);
            if found != wanted {
                wrong.push((name, found));
                continue;
            }
            // The cursor is there too, but for the tick (4.17 ms) and the ms a grace note is cut to,
            // which is more than `starts` lets through.
            let (engraved, timeline) = &score;
            for note in timeline.notes() {
                let id = timeline.element(note).expect("its engraved note is found");
                let there = engraved.events.iter().any(|event| {
                    event.on.iter().any(|on| on == id) && (event.tstamp - note.on_ms).abs() < 5.2
                });
                assert!(there, "{name}: no cursor at {}", note.on_ms);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A beam left aside holds one that stands for another, which is left aside too or is played.
    #[test]
    fn what_a_beam_left_aside_holds_that_stands_for_another_is_heard() {
        let short = r#"<beam xml:id="z"><note pname="c" oct="5" dur="16"/><note pname="e" oct="5" dur="16"/></beam>"#;
        let holds =
            r##"<beam xml:id="x"><beam sameas="#z"/><note pname="g" oct="5" dur="8"/></beam>"##;
        let app = |aside: &str| {
            format!(
                "<app><lem><note pname=\"d\" oct=\"4\" dur=\"4\"/></lem><rdg>{aside}</rdg></app>"
            )
        };
        let stands = r##"<beam sameas="#x"/>"##;
        let mut wrong = Vec::new();
        for (name, voices, wanted) in [
            (
                "left aside, twice",
                [
                    format!("{}{LAST}", app(&format!("{short}{holds}"))),
                    stands.repeat(2),
                ],
                vec![
                    (0, 62),
                    (0, 72),
                    (125, 76),
                    (250, 79),
                    (500, 67),
                    (500, 72),
                    (625, 76),
                    (750, 79),
                ],
            ),
            (
                "played",
                [
                    format!("{short}<space dur=\"8\"/>{}", app(holds)),
                    format!("<space dur=\"4\"/>{stands}"),
                ],
                vec![
                    (0, 72),
                    (125, 76),
                    (500, 62),
                    (500, 72),
                    (625, 76),
                    (750, 79),
                ],
            ),
        ] {
            let score = played_mei(voiced(&voices));
            let found = struck(&score);
            if found == wanted {
                starts(&score);
            } else {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// For two voices at once, whichever comes first; what the tuplet holds beside the beam is heard too.
    #[test]
    fn a_tuplet_and_the_beam_it_holds_stood_for_at_once_are_heard_once() {
        let short = |pname: &str| format!(r#"<note pname="{pname}" oct="5" dur="8"/>"#);
        let tuplet = |beamed: &[&str], after: &[&str]| {
            let [beamed, after] = [beamed, after].map(|names| {
                let notes = names.iter().map(|name| short(name));
                notes.collect::<String>()
            });
            format!(
                r#"<tuplet xml:id="t" num="3" numbase="2"><beam xml:id="b">{beamed}</beam>{after}</tuplet>{QUARTER}"#
            )
        };
        let whole = tuplet(&["c", "d", "e"], &[]);
        let part = tuplet(&["c", "d"], &["e"]);
        let of_tuplet = r##"<space dur="2"/><tuplet sameas="#t"/>"##;
        let of_beam = r##"<space dur="2"/><beam sameas="#b"/>"##;
        let wanted = [
            (0, 72),
            (167, 74),
            (333, 76),
            (500, 60),
            (1000, 72),
            (1167, 74),
            (1333, 76),
        ];
        let mut wrong = Vec::new();
        for (name, written, voices) in [
            ("the tuplet first", &whole, [of_tuplet, of_beam]),
            ("the beam first", &whole, [of_beam, of_tuplet]),
            ("more than the beam", &part, [of_beam, of_tuplet]),
        ] {
            let voices = [written.as_str(), voices[0], voices[1]].map(str::to_owned);
            let score = played_mei(voiced(&voices));
            let found = struck(&score);
            // The timemap has each of them once too.
            let lit: usize = score.0.events.iter().map(|event| event.on.len()).sum();
            if found != wanted || lit != wanted.len() {
                wrong.push((name, found, lit));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// [`BEAM`], its two notes named.
    const NAMED: &str = r#"<beam xml:id="o"><note xml:id="p" pname="d" oct="4" dur="8"/><note xml:id="q" pname="f" oct="4" dur="8"/></beam>"#;

    /// A tie into the beam, or out of it, is of the notes around the one written; one inside it is heard
    /// wherever the beam is.
    #[test]
    fn what_stands_for_a_beam_is_not_tied_to_the_notes_around_it() {
        let quarter = |id: &str, pname: &str| {
            format!(r#"<note xml:id="{id}" pname="{pname}" oct="4" dur="4"/>"#)
        };
        let g = quarter("g", "g");
        let one_key = NAMED.replace("\"f\"", "\"d\"");
        let mut wrong = Vec::new();
        for (name, voice, [from, to], wanted) in [
            (
                "into it",
                format!("{}{NAMED}{g}{SAME}", quarter("a", "d")),
                ["a", "p"],
                vec![
                    (62, 0., 750.),
                    (65, 750., 1000.),
                    (67, 1000., 1500.),
                    (62, 1500., 1750.),
                    (65, 1750., 2000.),
                ],
            ),
            (
                "out of it",
                format!("{NAMED}{}{SAME}{g}", quarter("a", "f")),
                ["q", "a"],
                vec![
                    (62, 0., 250.),
                    (65, 250., 1000.),
                    (62, 1000., 1250.),
                    (65, 1250., 1500.),
                    (67, 1500., 2000.),
                ],
            ),
            (
                "inside it",
                format!("{one_key}{g}{SAME}{QUARTER}"),
                ["p", "q"],
                vec![
                    (62, 0., 500.),
                    (67, 500., 1000.),
                    (62, 1000., 1500.),
                    (60, 1500., 2000.),
                ],
            ),
        ] {
            let tie = format!("<tie startid=\"#{from}\" endid=\"#{to}\"/>");
            let (_, timeline) = played_mei(paced(&[voice], &tie, "120"));
            let notes = timeline.notes().iter();
            let found: Vec<_> = notes
                .map(|note| (note.key, note.on_ms, note.off_ms))
                .collect();
            // A key is let go a tick early, 4 ms.
            let near = |a: f64, b: f64| (a - b).abs() < 15.;
            let same = found.len() == wanted.len()
                && found.iter().zip(&wanted).all(|(found, wanted)| {
                    found.0 == wanted.0 && near(found.1, wanted.1) && near(found.2, wanted.2)
                });
            if !same {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// It moves the first note of the beam on the first beat of a measure, 29 ms, or where it is accented,
    /// by half of that note: not what stands for the beam.
    #[test]
    fn a_grace_note_before_a_beam_does_not_move_what_stands_for_it() {
        let grace = |kind: &str| format!(r#"<note pname="b" oct="4" dur="8" grace="{kind}"/>"#);
        let (short, accented) = (grace("unacc"), grace("acc"));
        let g = r#"<note pname="g" oct="4" dur="4"/>"#;
        let chord = r#"<beam xml:id="o"><chord dur="8"><note pname="d" oct="4"/><note pname="a" oct="4"/></chord><note pname="f" oct="4" dur="8"/></beam>"#;
        let mut wrong = Vec::new();
        for (name, voice, wanted) in [
            (
                "on the first beat",
                format!("{short}{BEAM}{g}{SAME}"),
                vec![
                    (0, 71),
                    (29, 62),
                    (250, 65),
                    (500, 67),
                    (1000, 62),
                    (1250, 65),
                ],
            ),
            (
                "a chord",
                format!("{short}{chord}{g}{SAME}"),
                vec![
                    (0, 71),
                    (29, 62),
                    (29, 69),
                    (250, 65),
                    (500, 67),
                    (1000, 62),
                    (1000, 69),
                    (1250, 65),
                ],
            ),
            (
                "accented",
                format!("{QUARTER}{accented}{BEAM}{SAME}"),
                vec![
                    (0, 60),
                    (500, 71),
                    (625, 62),
                    (750, 65),
                    (1000, 62),
                    (1250, 65),
                ],
            ),
        ] {
            let found = struck(&played_mei(voiced(&[voice])));
            if found != wanted {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What stands for a beam is moved by the line over its own place, not by the one over the beam; and
    /// what follows it is moved as if it were not there.
    #[test]
    fn an_octave_line_moves_what_stands_for_a_beam_only_over_its_place() {
        let quarter = |id: &str| format!(r#"<note xml:id="{id}" pname="g" oct="4" dur="4"/>"#);
        let (a, z) = (quarter("a"), quarter("z"));
        let mut wrong = Vec::new();
        for (name, voice, [from, to], wanted) in [
            (
                "over the beam, right before",
                format!("{NAMED}{SAME}{a}"),
                ["p", "q"],
                [(0, 74), (250, 77), (500, 62), (750, 65), (1000, 67)].to_vec(),
            ),
            (
                "over the beam, after",
                format!("{SAME}{a}{NAMED}{z}"),
                ["p", "q"],
                vec![
                    (0, 62),
                    (250, 65),
                    (500, 67),
                    (1000, 74),
                    (1250, 77),
                    (1500, 67),
                ],
            ),
            (
                "over what stands for it, the beam before",
                format!("{NAMED}{a}{SAME}{z}"),
                ["a", "z"],
                vec![
                    (0, 62),
                    (250, 65),
                    (500, 79),
                    (1000, 74),
                    (1250, 77),
                    (1500, 79),
                ],
            ),
            (
                "over what stands for it, the beam after",
                format!("{a}{SAME}{z}{NAMED}"),
                ["a", "z"],
                vec![
                    (0, 79),
                    (500, 74),
                    (750, 77),
                    (1000, 79),
                    (1500, 62),
                    (1750, 65),
                ],
            ),
        ] {
            let line = format!(
                "<octave staff=\"1\" startid=\"#{from}\" endid=\"#{to}\" dis=\"8\" dis.place=\"above\"/>"
            );
            let found = struck(&played_mei(paced(&[voice], &line, "120")));
            if found != wanted {
                wrong.push((name, found));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// How far along a page the text of its only tempo starts, if it is drawn, and the heads of its notes
    /// `a` and `z`.
    fn tempo_drawn(page: &str) -> (Option<f64>, [f64; 2]) {
        let page = roxmltree::Document::parse(page).unwrap();
        let is = |node: &roxmltree::Node, class: &str| {
            let classes = node.attribute("class").unwrap_or_default();
            classes.split(' ').any(|one| one == class)
        };
        let tempo = page.descendants().find(|node| is(node, "tempo"));
        let text = tempo.and_then(|tempo| tempo.descendants().find_map(|node| node.attribute("x")));
        let heads = ["a", "z"].map(|id| {
            let mut nodes = page.descendants();
            let note = nodes.find(|node| node.attribute("id") == Some(id)).unwrap();
            let head = note.descendants().find(|node| is(node, "notehead"));
            let mut below = head.unwrap().descendants();
            let place = below.find_map(|node| node.attribute("transform")).unwrap();
            let place = place.strip_prefix("translate(").unwrap();
            place.split([',', ' ']).next().unwrap().parse().unwrap()
        });
        (text.map(|x| x.parse().unwrap()), heads)
    }

    /// Whether it holds its notes, or stands for another written before.
    #[test]
    fn a_tempo_that_names_a_beam_is_drawn_at_its_place() {
        let quarter = |id: &str| format!(r#"<note xml:id="{id}" pname="g" oct="4" dur="4"/>"#);
        let (a, z) = (quarter("a"), quarter("z"));
        let tuplet = format!("<tuplet xml:id=\"b\" num=\"2\" numbase=\"2\">{BEAM}</tuplet>");
        let mut wrong = Vec::new();
        for (name, voice) in [
            (
                "a beam",
                format!("{a}{}{z}", BEAM.replace("\"o\"", "\"b\"")),
            ),
            ("a tuplet", format!("{a}{tuplet}{z}")),
            (
                "one that stands for another",
                format!(
                    "{BEAM}{a}{}{z}",
                    SAME.replace("<beam", "<beam xml:id=\"b\"")
                ),
            ),
        ] {
            let slower = r##"<tempo staff="1" startid="#b" midi.bpm="60">x</tempo>"##;
            let (engraved, _) = played_mei(paced(&[voice], slower, "120"));
            let (tempo, [before, after]) = tempo_drawn(&engraved.pages[0]);
            if !tempo.is_some_and(|tempo| before < tempo && tempo < after) {
                wrong.push((name, tempo, before, after));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The dance on two staves, `first` on the upper one, and `second` on the lower one from the third
    /// quarter on.
    fn on_two(first: &str, second: &str) -> String {
        let defined = r#"<staffDef n="1" lines="5" clef.shape="G" clef.line="2"/>"#;
        let both = format!("{defined}{}", defined.replace("n=\"1\"", "n=\"2\""));
        let second = format!(
            "</staff><staff n=\"2\"><layer n=\"1\"><space dur=\"2\"/>{second}</layer></staff>"
        );
        voiced(&[first.to_owned()])
            .replacen(defined, &both, 1)
            .replacen("</staff>", &second, 1)
    }

    /// When each note is struck, its key, its hand and the engraved note that lights up.
    fn lit(timeline: &Timeline) -> Vec<(i64, u8, Hand, Option<&str>)> {
        let notes = timeline.notes().iter();
        notes
            .map(|note| {
                let at = note.on_ms.round() as i64;
                (at, note.key, note.hand, timeline.element(note))
            })
            .collect()
    }

    /// The beam is the right hand's, and what stands for it, two beats later, is the left hand's: the notes
    /// of the beam light up both times. So do they for what stands for the one that stands for it.
    #[test]
    fn a_beam_stood_for_on_another_staff_lights_up_there_too() {
        let first = format!(r#"{NAMED}<note xml:id="g" pname="g" oct="4" dur="4"/>"#);
        let second = r##"<beam xml:id="s" sameas="#o"/><beam sameas="#s"/>"##;
        let (_, timeline) = played_mei(on_two(&first, second));
        let wanted = [
            (0, 62, Hand::Right, Some("p")),
            (250, 65, Hand::Right, Some("q")),
            (500, 67, Hand::Right, Some("g")),
            (1000, 62, Hand::Left, Some("p")),
            (1250, 65, Hand::Left, Some("q")),
            (1500, 62, Hand::Left, Some("p")),
            (1750, 65, Hand::Left, Some("q")),
        ];
        assert_eq!(lit(&timeline), wanted);
    }

    /// The left hand strikes a key the right hand holds, a tie's second note, and its own engraved note is
    /// not known: it does not light the right hand's, though a beam of that one is stood for just before.
    #[test]
    fn a_note_that_stands_for_none_is_not_lit_on_another_staff() {
        let c = |id: &str| format!(r#"<note xml:id="{id}" pname="c" oct="5" dur="4"/>"#);
        let first = format!("{NAMED}<space dur=\"4\"/>{}{}", c("a"), c("z"));
        let score = on_two(&first, &format!("{SAME}{}", c("b")));
        let tie = r##"<tie startid="#a" endid="#z"/></measure>"##;
        let (mut engraved, _) = played_mei(score.replacen("</measure>", tie, 1));
        engraved.written.remove("b").unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let wanted = [
            (0, 62, Hand::Right, Some("p")),
            (250, 65, Hand::Right, Some("q")),
            (1000, 62, Hand::Left, Some("p")),
            (1000, 72, Hand::Right, Some("a")),
            (1250, 65, Hand::Left, Some("q")),
            (1500, 72, Hand::Left, None),
        ];
        assert_eq!(lit(&timeline), wanted);
    }

    /// The right hand holds a key into the beam as the left hand strikes it: the left hand's own note
    /// lights up, not the beam's, which the left hand plays a beat later.
    #[test]
    fn a_note_lights_up_before_one_of_a_beam_stood_for_on_its_staff() {
        let note = |id: &str, pname: &str, dur: u8| {
            format!(r#"<note xml:id="{id}" pname="{pname}" oct="4" dur="{dur}"/>"#)
        };
        let first = format!("<space dur=\"4\"/>{}{NAMED}", note("g", "d", 4));
        let second = format!("{}{}{SAME}", note("x", "d", 8), note("y", "e", 8));
        let tie = r##"<tie startid="#g" endid="#p"/></measure>"##;
        let (_, timeline) = played_mei(on_two(&first, &second).replacen("</measure>", tie, 1));
        let wanted = [
            (500, 62, Hand::Right, Some("g")),
            (1000, 62, Hand::Left, Some("x")),
            (1250, 64, Hand::Left, Some("y")),
            (1250, 65, Hand::Right, Some("q")),
            (1500, 62, Hand::Left, Some("p")),
            (1750, 65, Hand::Left, Some("q")),
        ];
        assert_eq!(lit(&timeline), wanted);
    }

    /// The line goes over the beam and on to the note the right hand strikes with what stands for it: the
    /// left hand plays the beam's chord as it is written, and each of its keys lights up its own note.
    #[test]
    fn an_octave_line_moves_no_light_of_a_beam_stood_for_on_another_staff() {
        let first = r#"<beam xml:id="o"><chord xml:id="c" dur="8"><note xml:id="p" pname="d" oct="4"/><note xml:id="h" pname="a" oct="4"/></chord><note xml:id="q" pname="f" oct="4" dur="8"/></beam><space dur="4"/><note xml:id="y" pname="g" oct="4" dur="2"/>"#;
        let line =
            r##"<octave staff="1" startid="#c" endid="#y" dis="8" dis.place="above"/></measure>"##;
        let (_, timeline) = played_mei(on_two(first, SAME).replacen("</measure>", line, 1));
        let wanted = [
            (0, 74, Hand::Right, Some("p")),
            (0, 81, Hand::Right, Some("h")),
            (250, 77, Hand::Right, Some("q")),
            (1000, 62, Hand::Left, Some("p")),
            (1000, 69, Hand::Left, Some("h")),
            (1000, 79, Hand::Right, Some("y")),
            (1250, 65, Hand::Left, Some("q")),
        ];
        assert_eq!(lit(&timeline), wanted);
    }

    /// The copies of a section played again have names of their own.
    #[test]
    fn a_tempo_on_a_note_is_on_it_each_time_its_section_is_played() {
        let tempi = r##"<tempo staff="1" startid="#t" midi.bpm="60">x</tempo>"##;
        let first = r#"<tempo staff="1" tstamp="1" midi.bpm="120">x</tempo>"#;
        let score = paced(&[third_named()], &format!("{first}{tempi}"), "120")
            .replacen(
                "<section>",
                r##"<section><expansion plist="#s #s"/><section xml:id="s">"##,
                1,
            )
            .replacen("</section>", "</section></section>", 1);
        let once = [0, 500, 1000, 2000];
        let twice = [once, once.map(|at| at + 3000)].concat();
        assert_eq!(starts(&played_mei(score)), twice);
    }

    /// Of a section that expansions inside another play, Verovio keeps its copies alone.
    #[test]
    fn a_tempo_of_a_section_whose_copies_alone_are_played_is_played_in_each() {
        let tempi = [(1, 120), (3, 60)].map(|(beat, bpm)| {
            format!("<tempo staff=\"1\" tstamp=\"{beat}\" midi.bpm=\"{bpm}\">x</tempo>")
        });
        let ends = ["b", "c"].map(|id| {
            format!(
                "<section xml:id=\"{id}\"><measure><staff n=\"1\"><layer n=\"1\">{QUARTER}</layer></staff></measure></section>"
            )
        });
        let score = paced(&[QUARTER.repeat(4)], &tempi.concat(), "120")
            .replacen(
                "<section>",
                r##"<section><expansion plist="#e1 #e2"/><expansion xml:id="e1" plist="#a #b"/><expansion xml:id="e2" plist="#a #c"/><section xml:id="a">"##,
                1,
            )
            .replacen("</section>", &format!("</section>{}</section>", ends.concat()), 1);
        let wanted = [0, 500, 1000, 2000, 3000, 4000, 4500, 5000, 6000, 7000];
        assert_eq!(starts(&played_mei(score)), wanted);
    }

    /// No one hears the one before.
    #[test]
    fn a_tempo_that_cannot_be_played_is_let_through_when_the_first_beat_has_another() {
        for first in ["0.01", "1000000000"] {
            let other = r#"<tempo staff="1" tstamp="1" midi.bpm="60">x</tempo>"#;
            let score = played_mei(paced(&[QUARTER.repeat(4)], other, first));
            assert_eq!(starts(&score), [0, 1000, 2000, 3000], "{first}");
        }
    }

    /// It is heard until the other one comes.
    #[test]
    fn a_tempo_that_cannot_be_played_is_refused_when_another_comes_later() {
        for first in ["0.01", "1000000000"] {
            let other = r#"<tempo staff="1" tstamp="3" midi.bpm="60">x</tempo>"#;
            let score = paced(&[QUARTER.repeat(4)], other, first);
            let played = played_or_why(score[score.find("<mei").unwrap()..].to_owned());
            let refused = matches!(&played, Err(why) if why.contains("tempo"));
            assert!(refused, "{first}: {played:?}");
        }
    }

    /// Its silence says more measures than are left: the piece lasts as many as it has.
    #[test]
    fn a_silence_past_the_end_of_the_piece_ends_with_it() {
        let mut wrong = Vec::new();
        for (held, lasts) in [("C3--", 8_000.), ("C9--", 8_000.), ("C9", 4_000.)] {
            let score = parts_of(&silences(1, 5, held), &silences(1, 4, held));
            let cache = tempfile::tempdir().unwrap();
            let engraver = Engraver::start(Some(cache.path().into()));
            let engraved = engraver.engrave_score(Kind::MusicXml, score).unwrap();
            let timeline =
                Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
                    .unwrap();
            let score = (engraved, timeline);
            assert_eq!(struck(&score), [(0, 60), (0, 72)], "{held}");
            let found = score.1.duration_ms().round();
            if found != lasts {
                wrong.push(format!("{held}: {found}, not {lasts}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A process ended as it unpacked: what it left goes, and what another unpacks now stays.
    #[test]
    fn what_a_process_that_was_ended_unpacked_is_taken_away() {
        let cache = tempfile::tempdir().unwrap();
        let (ended, running) = (
            cache.path().join(".verovio-1.0.2"),
            cache.path().join(".verovio-1.0.3"),
        );
        for folder in [&ended, &running] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("font"), "").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
        let folder = std::fs::File::open(&ended).unwrap();
        folder.set_modified(long_ago).unwrap();
        unpack(cache.path(), "1.0").unwrap();
        assert!(!ended.exists(), "it stays in the cache");
        assert!(running.exists(), "another's work is gone");
    }

    /// Drawn, not read: Verovio's ids are new at each reading.
    #[test]
    fn the_pages_are_drawn_the_same_whether_bars_are_engraved_apart_or_not() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let score = std::fs::read_to_string(&file).unwrap();
        let ink = gpui_kit::Rgba {
            a: 1.,
            ..gpui_kit::Rgba::default()
        };
        let drawn = |engraved: Engraved| -> Vec<Vec<u8>> {
            let score = crate::score::Score::place(engraved).unwrap();
            let pages = score.pages().iter();
            let pages = pages.map(|page| crate::raster::page(page, 1_100, ink));
            pages
                .map(|page| page.as_bytes(0).unwrap().to_vec())
                .collect()
        };
        let whole = || drawn(engraver.engrave(&file).unwrap());
        let before = whole();
        assert!(before.iter().flatten().any(|&byte| byte > 0), "nothing");
        let (layout, left) = (Layout::Bars(0..2), Left::default());
        let bars = engraver.draw_as(Kind::MusicXml, &score, layout, &left);
        let bars = drawn(bars.unwrap().unwrap());
        assert!(before == whole(), "the pages changed");
        assert!(before != bars, "the bars are not drawn apart");
    }

    #[test]
    fn bars_are_laid_out_from_one_side_to_the_other_of_a_page_as_wide_as_asked() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let score = include_str!("../tests/fixtures/five-fingers.musicxml");
        for width in [1_200, 1_800, 3_000] {
            let layout = Layout::Wide { bars: 0..2, width };
            let bars = engraver.draw_as(Kind::MusicXml, score, layout, &Left::default());
            let score = crate::score::Score::place(bars.unwrap().unwrap()).unwrap();
            let page = width as f32 / 2.;
            assert_eq!(score.page_size(0).0, page);
            let right = score.measures()[1].area.right;
            assert!((page - 40.0..=page).contains(&right), "{right} of {page}");
        }
    }

    /// What Verovio says of a character that no font it has draws.
    const NOT_DRAWN: &str = "using .notdef";

    /// What it says of an element it leaves out of a score.
    const NOT_READ: &str = "is not supported";

    /// A score engraved, and what its process said meanwhile on its standard error.
    fn engraved_saying(
        cache: &Path,
        kind: Kind,
        score: &str,
        layout: Layout,
    ) -> (Engraved, String) {
        let said = tempfile::NamedTempFile::new().unwrap();
        let mut command = score_process::again();
        command.stderr(said.reopen().unwrap());
        let asked = (kind, score, layout);
        let (limits, left) = (Limits::default(), Left::default());
        let engraved = score_process::engrave(command, limits, Some(cache), asked, &left);
        let said = std::fs::read_to_string(said.path()).unwrap();
        (engraved.unwrap().unwrap(), said)
    }

    /// Each piece of text of a page, with the height it is written at.
    fn texts(page: &str) -> Vec<(String, i32)> {
        let page = roxmltree::Document::parse(page).unwrap();
        page.descendants()
            .filter(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "tspan")))
            .filter(|node| node.children().all(|child| child.is_text()))
            .filter_map(|node| {
                let y = node.ancestors().find_map(|above| above.attribute("y"))?;
                Some((node.text()?.to_owned(), y.parse().unwrap()))
            })
            .collect()
    }

    #[test]
    fn the_fingers_of_a_chord_written_on_two_lines_are_drawn_one_over_the_other() {
        let fingers = "<notations><technical><fingering>3\n1</fingering></technical></notations>";
        let bar = [
            note("C5", 4, 1, ""),
            note("E5", 4, 1, &format!("<chord/>|{fingers}")),
            note("R", 4, 1, ""),
        ];
        let score = measured((4, 4), &[bar.concat()]);
        assert_one_over_the_other(Kind::MusicXml, &score, Layout::Pages);
        assert_one_over_the_other(Kind::MusicXml, &score, Layout::Bars(0..1));
    }

    #[test]
    fn the_fingers_an_mei_writes_on_two_lines_are_drawn_one_over_the_other() {
        let score = r##"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><music><body><mdiv><score><scoreDef meter.count="2" meter.unit="4"><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2"/></staffGrp></scoreDef><section><measure n="1"><staff n="1"><layer n="1"><chord xml:id="c1" dur="2"><note pname="c" oct="5"/><note pname="e" oct="5"/></chord></layer></staff><fing staff="1" startid="#c1" place="above">3<lb/>1</fing></measure></section></score></mdiv></body></music></mei>"##;
        assert_one_over_the_other(Kind::Mei, score, Layout::Pages);
    }

    /// Whether the fingers 3 and 1 of `score` are on two lines, with nothing left out.
    fn assert_one_over_the_other(kind: Kind, score: &str, layout: Layout) {
        let cache = tempfile::tempdir().unwrap();
        let (engraved, said) = engraved_saying(cache.path(), kind, score, layout);
        let texts = texts(&engraved.pages[0]);
        let height = |finger: &str| texts.iter().find(|(text, _)| text == finger).map(|it| it.1);
        let (Some(third), Some(first)) = (height("3"), height("1")) else {
            panic!("the fingers are not each on a line: {texts:?}");
        };
        assert!(third < first, "3 at {third}, 1 at {first}");
        assert!(!said.contains(NOT_DRAWN), "{said}");
        assert!(!said.contains(NOT_READ), "{said}");
    }

    /// A note fingered by one text, a finger on each of its lines.
    fn fingered(name: &str, chord: &str, lines: &str) -> String {
        let fingers = format!(
            "{chord}|<notations><technical><fingering>{lines}</fingering></technical></notations>"
        );
        note(name, 2, 1, &fingers)
    }

    /// The keys of the notes that have a finger, from the lowest, each with it.
    fn fingers_by_key(engraved: &Engraved) -> Vec<(u8, u8)> {
        let mut found: Vec<(u8, u8)> = engraved
            .fingers
            .iter()
            .map(|(id, &finger)| (engraved.written[id].key.unwrap(), finger))
            .collect();
        found.sort_unstable();
        found
    }

    /// A measure of four quarters, on two staves.
    fn on_two_staves(bar: &[String]) -> String {
        let score = measured((4, 4), &[bar.concat()]);
        score.replacen("</time>", "</time><staves>2</staves>", 1)
    }

    /// The fingers of a measure of four quarters, on two staves.
    fn fingers_of(bar: &[String]) -> Vec<(u8, u8)> {
        let score = on_two_staves(bar);
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        fingers_by_key(&engraver.engrave_score(Kind::MusicXml, score).unwrap())
    }

    const THREE_QUARTERS: &str = "<forward><duration>6</duration></forward>";
    const BACK_A_QUARTER: &str = "<backup><duration>2</duration></backup>";
    const NONE: [(u8, u8); 0] = [];

    /// The rule of docs/design.md, §4.3, whichever note of the chord holds the text.
    #[test]
    fn the_fingers_of_a_chord_on_as_many_lines_are_each_of_its_note() {
        let bar = [
            note("C4", 2, 1, ""),
            fingered("E4", "<chord/>", "3\n1"),
            fingered("D4", "", "4\n2"),
            note("F4", 2, 1, "<chord/>|"),
            // Written from the top, as the left hand has them.
            note("D5", 2, 1, ""),
            fingered("B4", "<chord/>", "1\n3\n5"),
            note("G4", 2, 1, "<chord/>|"),
            note("R", 2, 1, ""),
        ];
        let wanted = [
            (60, 1),
            (62, 2),
            (64, 3),
            (65, 4),
            (67, 5),
            (71, 3),
            (74, 1),
        ];
        assert_eq!(fingers_of(&bar), wanted);
    }

    /// A chord of an MEI, C and E, with "3" over "1" written on what `on` names.
    fn fingers_of_an_mei(on: &str) -> Vec<(u8, u8)> {
        let score = format!(
            r##"<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><music><body><mdiv><score><scoreDef meter.count="2" meter.unit="4"><staffGrp><staffDef n="1" lines="5" clef.shape="G" clef.line="2"/></staffGrp></scoreDef><section><measure n="1"><staff n="1"><layer n="1"><chord xml:id="c1" dur="2"><note xml:id="n1" pname="c" oct="5"/><note xml:id="n2" pname="e" oct="5"/></chord></layer></staff><fing staff="1" startid="#{on}" place="above">3<lb/>1</fing></measure></section></score></mdiv></body></music></mei>"##
        );
        fingers_by_key(&played_mei(score).0)
    }

    #[test]
    fn the_fingers_an_mei_writes_on_a_note_of_a_chord_are_each_of_its_note() {
        assert_eq!(fingers_of_an_mei("n1"), [(72, 1), (76, 3)]);
    }

    #[test]
    fn the_fingers_an_mei_writes_on_a_chord_are_each_of_its_note() {
        assert_eq!(fingers_of_an_mei("c1"), [(72, 1), (76, 3)]);
    }

    #[test]
    fn three_notes_with_two_fingers_have_none() {
        let bar = [
            note("C5", 2, 1, ""),
            note("E5", 2, 1, "<chord/>|"),
            fingered("G5", "<chord/>", "5\n1"),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    #[test]
    fn two_notes_with_three_fingers_have_none() {
        let bar = [
            note("C5", 2, 1, ""),
            fingered("E5", "<chord/>", "5\n3\n1"),
            // A change of finger on a line makes three of two lines.
            note("D5", 2, 1, ""),
            fingered("F5", "<chord/>", "4-5\n2"),
            note("R", 4, 1, ""),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// No hand has its middle finger beyond both its thumb and its little finger.
    #[test]
    fn fingers_in_no_order_of_a_hand_are_of_no_note() {
        let bar = [
            note("C5", 2, 1, ""),
            note("E5", 2, 1, "<chord/>|"),
            fingered("G5", "<chord/>", "3\n5\n1"),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// Neither is over the other.
    #[test]
    fn the_fingers_of_two_notes_on_one_key_are_of_neither() {
        let bar = [
            note("C5", 2, 1, ""),
            fingered("C5", "<chord/>", "3\n1"),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// The score has them both all the same.
    #[test]
    fn the_fingers_of_a_lone_note_that_may_be_another_voice_s_are_of_none() {
        let bar = [
            fingered("G5", "", "3\n1"),
            BACK_A_QUARTER.into(),
            note("C5", 2, 2, ""),
            THREE_QUARTERS.into(),
        ];
        assert_one_over_the_other(Kind::MusicXml, &on_two_staves(&bar), Layout::Pages);
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// The end of a fingering and the start of another on the same note.
    const AND: &str = "</fingering><fingering>";

    #[test]
    fn two_fingerings_of_a_lone_note_that_may_be_another_voice_s_are_of_none() {
        let bar = [
            fingered("G5", "", &format!("3{AND}1")),
            BACK_A_QUARTER.into(),
            note("C5", 2, 2, ""),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// Neither a note that has its own finger nor the other hand's leaves a doubt.
    #[test]
    fn a_lone_note_keeps_its_change_of_finger_beside_notes_that_ask_for_none() {
        for change in ["4\n5", &format!("4{AND}5")] {
            let bar = [
                fingered("G5", "", change),
                BACK_A_QUARTER.into(),
                fingered("C5", "", "1").replace("<voice>1</voice>", "<voice>2</voice>"),
                BACK_A_QUARTER.into(),
                note("C3", 2, 5, "<staff>2</staff>"),
                THREE_QUARTERS.into(),
            ];
            assert_eq!(fingers_of(&bar), [(72, 1), (79, 4)], "{change:?}");
        }
    }

    /// The hand strikes three notes, and two fingers are written.
    #[test]
    fn fingers_that_may_be_of_another_voice_s_note_are_of_none() {
        let bar = [
            note("E5", 2, 1, ""),
            fingered("G5", "<chord/>", "5\n1"),
            BACK_A_QUARTER.into(),
            note("C5", 2, 2, ""),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), NONE);
    }

    /// Neither a note that has its own finger nor the other hand's leaves a doubt.
    #[test]
    fn the_fingers_of_a_chord_are_its_own_beside_notes_that_ask_for_none() {
        let bar = [
            note("E5", 2, 1, ""),
            fingered("G5", "<chord/>", "5\n3"),
            BACK_A_QUARTER.into(),
            fingered("C5", "", "1").replace("<voice>1</voice>", "<voice>2</voice>"),
            BACK_A_QUARTER.into(),
            note("C3", 2, 5, "<staff>2</staff>"),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), [(72, 1), (76, 3), (79, 5)]);
    }

    /// The other note of the chord has its own: a change of finger, the first strikes. So has a lone
    /// note.
    #[test]
    fn fingers_on_two_lines_are_a_change_when_the_chord_has_its_own() {
        let bar = [
            fingered("C5", "", "1"),
            fingered("G5", "<chord/>", "4\n5"),
            fingered("E5", "", "3\n2"),
            note("R", 4, 1, ""),
        ];
        assert_eq!(fingers_of(&bar), [(72, 1), (76, 3), (79, 4)]);
    }

    /// One of the two lines may be the finger of the chord's note that has none.
    #[test]
    fn fingers_on_two_lines_in_a_chord_that_has_its_own_may_be_of_its_note_without_one() {
        let bar = [
            fingered("C5", "", "1"),
            note("E5", 2, 1, "<chord/>|"),
            fingered("G5", "<chord/>", "4\n5"),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), [(72, 1)]);
    }

    /// Every note of the chord has its finger, but not the other voice's.
    #[test]
    fn a_change_of_finger_in_a_chord_that_may_be_another_voice_s_is_of_none() {
        let bar = [
            fingered("C5", "", "1"),
            fingered("G5", "<chord/>", "4\n5"),
            BACK_A_QUARTER.into(),
            note("E5", 2, 2, ""),
            THREE_QUARTERS.into(),
        ];
        assert_eq!(fingers_of(&bar), [(72, 1)]);
    }

    /// Verovio does not say which character it is: those of the piece's texts that are neither
    /// printable nor of a European alphabet are told with it.
    #[test]
    fn nothing_the_published_pieces_write_is_left_out() {
        let cache = tempfile::tempdir().unwrap();
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let mut missing = Vec::new();
        let mut count = 0;
        for piece in std::fs::read_dir(scores).unwrap() {
            let piece = piece.unwrap().path();
            let name = piece.file_name().unwrap().to_str().unwrap();
            let bytes = std::fs::read(&piece).unwrap();
            let (_, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
            let score = String::from_utf8(score).unwrap();
            let (engraved, said) =
                engraved_saying(cache.path(), Kind::MusicXml, &score, Layout::Pages);
            count += 1;
            if let Some(left_out) = said.lines().find(|line| line.contains(NOT_READ)) {
                missing.push(format!("{name}: {left_out}"));
            }
            if said.contains(NOT_DRAWN) {
                let rare = |c: char| c.is_control() || c > '\u{24F}';
                let texts = engraved.pages.iter().flat_map(|page| texts(page));
                let suspects: HashSet<(char, String)> = texts
                    .filter_map(|(text, _)| Some((text.chars().find(|&c| rare(c))?, text)))
                    .collect();
                missing.push(format!("{name}: {suspects:?}"));
            }
        }
        assert!(count > 0, "no piece");
        missing.sort();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn a_folder_left_half_made_is_made_again() {
        let cache = tempfile::tempdir().unwrap();
        let half = cache.path().join("verovio-1.0");
        std::fs::create_dir_all(&half).unwrap();
        std::fs::write(half.join("stray"), "").unwrap();
        let folder = unpack(cache.path(), "1.0").unwrap();
        assert!(folder.join("fonts/Leipzig.woff2").is_file());
        assert!(!folder.join("stray").exists());
    }
}
