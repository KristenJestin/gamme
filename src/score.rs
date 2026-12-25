//! A score engraved: its pages as SVG trees, where each measure, system and note sits on them,
//! and where the cursor is at each moment of the piece.
//!
//! Places are read from the trees by composing each group's transform down to what it draws:
//! usvg's absolute boxes are wrong for Verovio's SVG (a `<use>`'s offset counted twice, the
//! empty groups of notes and measures pulling boxes to the origin).

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use resvg::usvg::{self, fontdb, roxmltree};

use crate::engraver::{Engraved, Event, Result, Source, Spelled};
use crate::spelling::Accidental;

/// A box on a page, in the page's own units (those of [`Score::page_size`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    fn of(rect: usvg::Rect) -> Self {
        Self {
            left: rect.left(),
            top: rect.top(),
            right: rect.right(),
            bottom: rect.bottom(),
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

/// Something engraved: its page (from 0) and its box there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub page: usize,
    pub area: Area,
}

/// A measure as it is played: a repeat plays the same engraved measure again.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    /// When it starts, in ms.
    pub at: f64,
    /// Its number in the order of play, from 1.
    pub number: usize,
    /// Its number as the score prints it; its number in the order of play when it has none.
    pub name: String,
    pub page: usize,
    /// Its own box, across the height of its system.
    pub area: Area,
}

/// Where the cursor is drawn: a line across a system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    pub page: usize,
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

/// What the score shows at one moment.
#[derive(Debug, Default)]
pub struct Moment<'a> {
    pub measure: Option<&'a Measure>,
    pub cursor: Option<Cursor>,
    /// The noteheads that sound.
    pub sounding: &'a [Placed],
}

/// A moment of the timemap, placed.
struct Step {
    at: f64,
    /// The index in `measures` of the measure it is in.
    measure: Option<usize>,
    sounding: Vec<Placed>,
}

/// A point the cursor passes: the leftmost note starting at a step, or the start of a measure
/// that starts with nothing (a rest).
#[derive(Clone, Copy)]
struct Mark {
    at: f64,
    x: f32,
    measure: usize,
}

/// How an engraved note is read: its name, and its place on its staff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// 0 (C) to 6 (B).
    pub letter: u8,
    /// How many keys its accidental moves it, -2 to 2.
    pub alter: i8,
    pub accidental: Accidental,
    /// How many steps it is above the bottom line of its staff; none when that has not five lines,
    /// or the note is drawn on another.
    pub place: Option<i16>,
    /// The key signature's sign it takes its accidental from.
    pub sign: Option<Placed>,
}

/// A sign of a key signature, on its staff.
struct Sign {
    system: String,
    staff: usize,
    at: Placed,
}

/// How many pages keep their shapes: more than the longest piece Gamme publishes has, whose pages are
/// thus read once.
const KEPT: usize = 1_000;

/// A page: its drawing as text, and its shapes, which weigh far more, while it is one of the [`KEPT`]
/// read last.
#[derive(Clone)]
pub struct Page {
    svg: Arc<str>,
    size: (f32, f32),
    /// Its place in the score.
    at: usize,
    shapes: Arc<Shapes>,
}

/// The shapes of the pages of a score read last, the oldest first.
#[derive(Default)]
struct Shapes(Mutex<VecDeque<(usize, Arc<usvg::Tree>)>>);

impl Shapes {
    /// Those of the page `at`, now the last read.
    fn find(&self, at: usize) -> Option<Arc<usvg::Tree>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let place = kept.iter().position(|(page, _)| *page == at)?;
        let found = kept.remove(place)?;
        let tree = found.1.clone();
        kept.push_back(found);
        Some(tree)
    }

    fn keep(&self, at: usize, tree: Arc<usvg::Tree>) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // Another thread may have read the same page meanwhile.
        kept.retain(|(page, _)| *page != at);
        kept.push_back((at, tree));
        while kept.len() > KEPT {
            kept.pop_front();
        }
    }
}

impl Page {
    /// Its size, in its own units.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Its shapes, read again when they were let go, which is long: never on the main thread.
    pub fn tree(&self) -> Arc<usvg::Tree> {
        self.shapes.find(self.at).unwrap_or_else(|| {
            let tree = Arc::new(shapes(&self.svg).expect("a page read once is read again"));
            self.shapes.keep(self.at, tree.clone());
            tree
        })
    }
}

#[cfg(test)]
thread_local! {
    static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread read the shapes of a page.
#[cfg(test)]
pub fn pages_read_here() -> usize {
    READ.get()
}

/// The shapes `svg` draws.
fn shapes(svg: &str) -> Result<usvg::Tree> {
    #[cfg(test)]
    READ.set(READ.get() + 1);
    let options = usvg::Options {
        fontdb: fonts(),
        // A score may name a picture: any file of the machine, which would be read.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    usvg::Tree::from_str(svg, &options).map_err(|error| format!("a page cannot be read: {error}"))
}

pub struct Score {
    pages: Vec<Page>,
    /// How each note of `heads` is read, by its engraved id.
    readings: HashMap<String, Reading>,
    /// Each note the timemap plays, by its engraved id: its head.
    heads: HashMap<String, Placed>,
    /// The fingers it writes, on a note or not.
    fingers: Vec<Placed>,
    measures: Vec<Measure>,
    steps: Vec<Step>,
    marks: Vec<Mark>,
    duration: f64,
    source: Option<Source>,
}

/// How many times its width a page may be high: more than the most staves a score may have
/// (`piece_file.rs`) one under another. Each page becomes an image, and what its process says of it is
/// not trusted (`score_process.rs`): this refuses what no score gives, and does not bound the memory
/// the pages of a very large one take.
const TALLEST: f32 = 250.;

impl Score {
    /// Reads the pages Verovio drew and places its timemap on them.
    pub fn place(mut engraved: Engraved) -> Result<Self> {
        let mut parts = Parts::default();
        let drawn = std::mem::take(&mut engraved.pages).into_iter();
        let drawn: Vec<String> = drawn.map(|svg| parts.read(&svg)).collect::<Result<_>>()?;
        let wanted = parts.wanted(&engraved.events);
        let mut placed = HashMap::new();
        let mut pages = Vec::with_capacity(drawn.len());
        let kept = Arc::new(Shapes::default());
        // One page after another: the shapes of all of them are never there together.
        for (at, mut svg) in drawn.into_iter().enumerate() {
            let mut tree = shapes(&svg)?;
            let size = (tree.size().width(), tree.size().height());
            if size.1 > TALLEST * size.0 {
                return Err("This score cannot be drawn: one of its pages is too tall.".into());
            }
            if let Some(fitted) = fit_header(&tree, &svg) {
                tree = shapes(&fitted)?;
                svg = fitted;
            }
            let above = usvg::Transform::default();
            collect(tree.root(), above, at, &wanted, &mut placed);
            // A piece is mostly opened at its start.
            if at < KEPT {
                kept.keep(at, Arc::new(tree));
            }
            pages.push(Page {
                svg: svg.into(),
                size,
                at,
                shapes: kept.clone(),
            });
        }
        let mut score = Self::timeline(&engraved, &parts, &placed);
        score.pages = pages;
        score.source = engraved.source;
        score.readings = parts.readings(&engraved.spelled, &score.heads, &placed);
        let fingers = parts.fingers.iter();
        score.fingers = fingers.filter_map(|id| placed.get(id).copied()).collect();
        Ok(score)
    }

    /// The measures, steps and marks of the timemap, placed with `placed`.
    fn timeline(engraved: &Engraved, parts: &Parts, placed: &HashMap<String, Placed>) -> Self {
        let events = &engraved.events;
        let note = |id: &String| {
            let head = parts.heads.get(id).unwrap_or(id);
            placed.get(head).or_else(|| placed.get(id)).copied()
        };
        let mut measures: Vec<Measure> = Vec::new();
        let mut steps = Vec::with_capacity(events.len());
        let mut marks: Vec<Mark> = Vec::new();
        let mut sounding: Vec<&String> = Vec::new();
        let mut heads = HashMap::new();
        let mut current = None;
        for event in events {
            sounding.retain(|id| !event.off.contains(*id));
            sounding.extend(&event.on);
            for id in &event.on {
                if let Some(head) = note(id) {
                    heads.insert(id.clone(), head);
                }
            }
            if let Some(id) = &event.measure_on {
                let number = measures.len() + 1;
                let name = engraved
                    .numbers
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| number.to_string());
                current = measure(id, event.tstamp, number, name, parts, placed).map(|m| {
                    measures.push(m);
                    measures.len() - 1
                });
            }
            let onset = current.and_then(|index| {
                let page = measures[index].page;
                event
                    .on
                    .iter()
                    .filter_map(note)
                    .filter(|placed| placed.page == page)
                    .map(|placed| placed.area.left)
                    .min_by(f32::total_cmp)
            });
            match (onset, current) {
                (Some(x), Some(index)) => marks.push(Mark {
                    at: event.tstamp,
                    x,
                    measure: index,
                }),
                (None, Some(index)) if event.measure_on.is_some() => marks.push(Mark {
                    at: event.tstamp,
                    x: measures[index].area.left,
                    measure: index,
                }),
                _ => {}
            }
            steps.push(Step {
                at: event.tstamp,
                measure: current,
                sounding: sounding.iter().copied().filter_map(note).collect(),
            });
        }
        let duration = events.last().map_or(0., |event| event.tstamp);
        Self {
            pages: Vec::new(),
            readings: HashMap::new(),
            fingers: Vec::new(),
            heads,
            measures,
            steps,
            marks,
            duration,
            source: None,
        }
    }

    /// The text it was engraved from; none for a few bars engraved apart.
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// How many pages have their shapes in memory.
    #[cfg(test)]
    pub fn shapes_kept(&self) -> usize {
        let shapes = self.pages.first().map(|page| &page.shapes);
        shapes.map_or(0, |shapes| shapes.0.lock().unwrap().len())
    }

    /// A page's size, in its own units.
    pub fn page_size(&self, page: usize) -> (f32, f32) {
        self.pages[page].size()
    }

    /// Where the head of the engraved note `id` (a timeline's [`Timeline::element`]) is.
    ///
    /// [`Timeline::element`]: crate::timeline::Timeline::element
    pub fn head(&self, id: &str) -> Option<Placed> {
        self.heads.get(id).copied()
    }

    /// How the engraved note `id` is read; none when its score does not name it.
    pub fn reading(&self, id: &str) -> Option<Reading> {
        self.readings.get(id).copied()
    }

    /// Where the fingers it writes are drawn, those too that are not known to be a note's.
    pub fn printed_fingers(&self) -> &[Placed] {
        &self.fingers
    }

    /// The measure `head` is in, across its system.
    pub fn measure_of(&self, head: Placed) -> Option<&Measure> {
        let (x, y) = middle(head.area);
        self.measures.iter().find(|measure| {
            let area = measure.area;
            measure.page == head.page
                && (area.left..=area.right).contains(&x)
                && (area.top..=area.bottom).contains(&y)
        })
    }

    /// What the system of `measure` starts with, before its first note: its clefs and its key
    /// signature. None when a note is there at once.
    pub fn start_of_system(&self, measure: &Measure) -> Option<Placed> {
        let (page, area) = (measure.page, measure.area);
        let of_system = |other: &&Measure| {
            other.page == page && other.area.top == area.top && other.area.bottom == area.bottom
        };
        let measures = self.measures.iter().filter(of_system);
        let first = measures.min_by(|a, b| a.area.left.total_cmp(&b.area.left))?;
        let head = self
            .heads
            .values()
            .filter(|head| {
                let (x, y) = middle(head.area);
                head.page == page
                    && (first.area.left..=first.area.right).contains(&x)
                    && (area.top..=area.bottom).contains(&y)
            })
            .min_by(|a, b| a.area.left.total_cmp(&b.area.left));
        // Room for the accidental of that note, which is not the signature's.
        let right = head.map_or(first.area.right, |head| {
            head.area.left - 1.2 * head.area.width()
        });
        (right > first.area.left).then_some(Placed {
            page,
            area: Area {
                left: 0.,
                right,
                ..area
            },
        })
    }

    /// The length of the piece, in ms.
    pub fn duration(&self) -> f64 {
        self.duration
    }

    /// The measures in the order they are played.
    pub fn measures(&self) -> &[Measure] {
        &self.measures
    }

    /// What is shown at `ms`: the measure, the cursor, the notes that sound.
    pub fn at(&self, ms: f64) -> Moment<'_> {
        let Some(step) = self
            .steps
            .partition_point(|step| step.at <= ms)
            .checked_sub(1)
            .map(|index| &self.steps[index])
        else {
            return Moment::default();
        };
        Moment {
            measure: step.measure.map(|index| &self.measures[index]),
            cursor: self.cursor(ms),
            sounding: &step.sounding,
        }
    }

    /// The cursor at `ms`, across its measure's system, gliding from one mark to the next; to
    /// the end of the measure when the next mark is on another system.
    fn cursor(&self, ms: f64) -> Option<Cursor> {
        let k = self
            .marks
            .partition_point(|mark| mark.at <= ms)
            .checked_sub(1)?;
        let from = self.marks[k];
        let measure = &self.measures[from.measure];
        let (to_x, to_at) = match self.marks.get(k + 1) {
            Some(next) => {
                let next_measure = &self.measures[next.measure];
                let same_system = next_measure.page == measure.page
                    && next_measure.area.top < measure.area.bottom
                    && next_measure.area.bottom > measure.area.top;
                match same_system && next.x >= from.x {
                    true => (next.x, next.at),
                    false => (measure.area.right, next.at),
                }
            }
            None => (measure.area.right, self.duration.max(from.at + 1.)),
        };
        let t = ((ms - from.at) / (to_at - from.at)).clamp(0., 1.) as f32;
        Some(Cursor {
            page: measure.page,
            x: from.x + (to_x - from.x) * t,
            top: measure.area.top,
            bottom: measure.area.bottom,
        })
    }
}

/// The middle of a box.
fn middle(area: Area) -> (f32, f32) {
    ((area.left + area.right) / 2., (area.top + area.bottom) / 2.)
}

/// The measure `id` starting at `at`: its own width, its system's height.
fn measure(
    id: &str,
    at: f64,
    number: usize,
    name: String,
    parts: &Parts,
    placed: &HashMap<String, Placed>,
) -> Option<Measure> {
    let own = placed.get(id)?;
    let system = parts
        .systems
        .get(id)
        .and_then(|system| placed.get(system))
        .filter(|system| system.page == own.page)
        .map_or(own.area, |system| system.area);
    Some(Measure {
        at,
        number,
        name,
        page: own.page,
        area: Area {
            left: own.area.left,
            right: own.area.right,
            top: system.top,
            bottom: system.bottom,
        },
    })
}

/// What Verovio's classes say and the trees no longer do: the system each measure is in, and
/// the head of each note (a note's own box takes in its stem and flag). Verovio gives a
/// notehead no id: it is given one, `<note>-head`, for the tree to keep.
#[derive(Default)]
struct Parts {
    /// Measure id to system id.
    systems: HashMap<String, String>,
    /// Note id to notehead id.
    heads: HashMap<String, String>,
    /// Note id to the staff of its measure it is in.
    staves: HashMap<String, Staff>,
    /// The signs of the key signatures: their ids, each with its staff.
    signs: Vec<(String, Staff)>,
    /// The ids of the fingers written.
    fingers: Vec<String>,
}

/// The staff of one measure.
#[derive(Clone)]
struct Staff {
    id: String,
    /// Its place in the measure, from the top.
    at: usize,
    system: String,
}

impl Parts {
    /// Reads a page, and gives it back with an id on each notehead and each text of its header
    /// ([`HEADER`]), and its texts without their tooltips.
    ///
    /// Verovio labels a title with a `<title>` (a browser's tooltip), first in the `<tspan>` that
    /// places it. usvg skips the label but keeps the blank before it, and gives that blank the
    /// place: the title itself, left with none, is drawn around the left edge, cut.
    fn read(&mut self, svg: &str) -> Result<String> {
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        let document = roxmltree::Document::parse_with_options(svg, options)
            .map_err(|error| format!("a page cannot be read: {error}"))?;
        fn is(node: roxmltree::Node, class: &str) -> bool {
            node.tag_name().name() == "g"
                && node
                    .attribute("class")
                    .is_some_and(|classes| classes.split_whitespace().any(|c| c == class))
        }
        // What is put in place of what, in the order of the text.
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut headers = 0;
        for node in document.descendants() {
            let name = node.tag_name().name();
            if name == "title"
                && node
                    .ancestors()
                    .any(|above| above.tag_name().name() == "text")
            {
                edits.push((node.range(), String::new()));
            } else if name == "text"
                && node.attribute("id").is_none()
                && node.ancestors().any(|above| is(above, "pgHead"))
            {
                let at = node.range().start + "<text".len();
                edits.push((at..at, format!(" id=\"{HEADER}{headers}\"")));
                headers += 1;
            }
            let Some(id) = node.attribute("id") else {
                continue;
            };
            if is(node, "staff") {
                // Its lines are its own paths, the top one first: the first and the last of five are
                // given an id, to be placed.
                let lines: Vec<_> = node
                    .children()
                    .filter(|line| line.tag_name().name() == "path")
                    .collect();
                if let [top, _, _, _, bottom] = lines[..] {
                    for (line, name) in [(top, TOP), (bottom, BOTTOM)] {
                        if line.attribute("id").is_none() {
                            let at = line.range().start + "<path".len();
                            edits.push((at..at, format!(" id=\"{id}{name}\"")));
                        }
                    }
                }
                let above = |class| node.ancestors().find(|above| is(*above, class));
                let system = above("system").and_then(|system| system.attribute("id"));
                if let (Some(measure), Some(system)) = (above("measure"), system) {
                    let staff = Staff {
                        id: id.to_owned(),
                        at: measure
                            .children()
                            .filter(|staff| is(*staff, "staff"))
                            .position(|staff| staff == node)
                            .unwrap_or(0),
                        system: system.to_owned(),
                    };
                    for below in node.descendants() {
                        let Some(id) = below.attribute("id") else {
                            continue;
                        };
                        if is(below, "note") {
                            self.staves.insert(id.to_owned(), staff.clone());
                        } else if is(below, "keyAccid") {
                            self.signs.push((id.to_owned(), staff.clone()));
                        }
                    }
                }
            } else if is(node, "measure") {
                let system = node
                    .ancestors()
                    .find(|above| is(*above, "system"))
                    .and_then(|system| system.attribute("id"));
                if let Some(system) = system {
                    self.systems.insert(id.to_owned(), system.to_owned());
                }
            } else if is(node, "fing") {
                self.fingers.push(id.to_owned());
            } else if is(node, "note") {
                let Some(head) = node.descendants().find(|below| is(*below, "notehead")) else {
                    continue;
                };
                let head_id = match head.attribute("id") {
                    Some(head_id) => head_id.to_owned(),
                    None if svg[head.range().start..].starts_with("<g") => {
                        let head_id = format!("{id}-head");
                        let at = head.range().start + "<g".len();
                        edits.push((at..at, format!(" id=\"{head_id}\"")));
                        head_id
                    }
                    None => continue,
                };
                self.heads.insert(id.to_owned(), head_id);
            }
        }
        // A staff's ids are found before those of what it holds.
        edits.sort_by_key(|(range, _)| range.start);
        let mut page = String::with_capacity(svg.len() + edits.len() * 24);
        let mut from = 0;
        for (range, text) in edits {
            page.push_str(&svg[from..range.start]);
            page.push_str(&text);
            from = range.end;
        }
        page.push_str(&svg[from..]);
        Ok(page)
    }

    /// The ids to place for `events`: their measures and systems, their notes and noteheads.
    fn wanted(&self, events: &[Event]) -> HashSet<String> {
        let mut wanted = HashSet::new();
        for event in events {
            for id in event.on.iter().chain(&event.measure_on) {
                wanted.extend(self.systems.get(id).cloned());
                wanted.extend(self.heads.get(id).cloned());
                wanted.insert(id.clone());
                if let Some(staff) = self.staves.get(id) {
                    wanted.extend([TOP, BOTTOM].map(|line| format!("{}{line}", staff.id)));
                }
            }
        }
        wanted.extend(self.signs.iter().map(|(id, _)| id.clone()));
        wanted.extend(self.fingers.iter().cloned());
        wanted
    }

    /// How each note of `heads` that `spelled` names is read.
    fn readings(
        &self,
        spelled: &HashMap<String, Spelled>,
        heads: &HashMap<String, Placed>,
        placed: &HashMap<String, Placed>,
    ) -> HashMap<String, Reading> {
        let signs: Vec<Sign> = self
            .signs
            .iter()
            .filter_map(|(id, staff)| {
                Some(Sign {
                    system: staff.system.clone(),
                    staff: staff.at,
                    at: *placed.get(id)?,
                })
            })
            .collect();
        let read = |(id, head): (&String, &Placed)| {
            let spelled = spelled.get(id)?;
            let staff = self.staves.get(id);
            let line = |name: &str| {
                let line = placed.get(&format!("{}{name}", staff?.id))?;
                Some(middle(line.area).1)
            };
            let lines = line(TOP).zip(line(BOTTOM)).filter(|_| !spelled.crossed);
            // Five lines are eight steps apart, a head two high.
            let step = lines.map_or(head.area.height() / 2., |(top, bottom)| (bottom - top) / 8.);
            let (x, y) = middle(head.area);
            let place = lines
                .filter(|_| step > 0.)
                .map(|(_, bottom)| ((bottom - y) / step).round() as i16);
            // The one written last before the note, on its letter in any octave. A sharp and a flat
            // are not centred on their line: a flat's body is, under its stem.
            let sign = staff.filter(|_| place.is_some() && spelled.alter != 0);
            let sign = sign.and_then(|staff| {
                let of_letter = |sign: &&Sign| {
                    let area = sign.at.area;
                    let line = match spelled.alter < 0 {
                        true => area.bottom - 1.4 * step,
                        false => middle(area).1,
                    };
                    let steps = ((line - y) / step).round() as i32;
                    sign.system == staff.system
                        && sign.staff == staff.at
                        && sign.at.page == head.page
                        && area.right <= x
                        && steps % 7 == 0
                };
                let before = signs.iter().filter(of_letter);
                let last = before.max_by(|a, b| a.at.area.left.total_cmp(&b.at.area.left))?;
                Some(last.at)
            });
            let accidental = match (spelled.written, sign) {
                (true, _) => Accidental::Written,
                (false, Some(_)) => Accidental::Signature,
                (false, None) => Accidental::Carried,
            };
            let reading = Reading {
                letter: spelled.letter,
                alter: spelled.alter,
                accidental,
                place,
                sign: sign.filter(|_| accidental == Accidental::Signature),
            };
            Some((id.clone(), reading))
        };
        heads.iter().filter_map(read).collect()
    }
}

/// What follows a staff's id in those of its top and bottom lines.
const TOP: &str = "-top-line";
const BOTTOM: &str = "-bottom-line";

/// Bravura, the font Verovio engraves in, as it ships it. It draws the score's symbols as shapes,
/// but writes those within a text (a tempo mark's note) as characters of this font, which the page
/// carries as a WOFF2 `@font-face`: usvg reads none, and no other font has them.
const MUSIC: &[u8] = include_bytes!("../assets/fonts/Bravura.otf");

/// The system's fonts and [`MUSIC`], read once: Verovio's titles ask for "Times, serif".
fn fonts() -> Arc<fontdb::Database> {
    static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = fontdb::Database::new();
            fonts.load_system_fonts();
            fonts.load_font_source(fontdb::Source::Binary(Arc::new(MUSIC)));
            // fontdb's own serif is "Times New Roman"; without it, it may take a symbol font.
            let serif = [
                "Times New Roman",
                "Nimbus Roman",
                "Liberation Serif",
                "DejaVu Serif",
            ]
            .into_iter()
            .find(|family| {
                fonts
                    .faces()
                    .any(|face| face.families.iter().any(|(name, _)| name == *family))
            });
            if let Some(serif) = serif {
                fonts.set_serif_family(serif);
            }
            Arc::new(fonts)
        })
        .clone()
}

/// The id of each text of a page's header (its title, or its credits), before its number there.
const HEADER: &str = "page-header-";

/// `svg`, the page `tree` was read from, with the texts of its header that are wider than its
/// systems made smaller, to their width: Verovio neither breaks nor shrinks a long title. `None`
/// when they all fit. Nothing else moves.
fn fit_header(tree: &usvg::Tree, svg: &str) -> Option<String> {
    let mut fits = Vec::new();
    header_fits(
        tree.root(),
        usvg::Transform::default(),
        tree.size().width(),
        &mut fits,
    );
    if fits.is_empty() {
        return None;
    }
    Some(fits.iter().fold(svg.to_owned(), |svg, (id, fit)| {
        let id = format!(" id=\"{id}\"");
        let (k, x, y) = (fit.sx, fit.tx, fit.ty);
        let fitted = format!("{id} transform=\"matrix({k} 0 0 {k} {x} {y})\"");
        svg.replacen(&id, &fitted, 1)
    }))
}

/// The transform that brings each text of the header that is out of the page's margins between
/// them, on the foot it had, by its id; `parent` the transform above `group`.
fn header_fits(
    group: &usvg::Group,
    parent: usvg::Transform,
    page_width: f32,
    out: &mut Vec<(String, usvg::Transform)>,
) {
    let transform = parent.pre_concat(group.transform());
    for node in group.children() {
        match node {
            usvg::Node::Group(child) => header_fits(child, transform, page_width, out),
            usvg::Node::Text(text) if text.id().starts_with(HEADER) => {
                let area = Area::of(text.bounding_box());
                // The text is placed from the left margin; the right one is as wide.
                let room = (page_width - 2. * transform.tx) / transform.sx;
                if area.left >= 0. && area.right <= room {
                    continue;
                }
                let k = (room / area.width()).min(1.);
                let width = area.width() * k;
                let left = (area.left + (area.width() - width) / 2.)
                    .min(room - width)
                    .max(0.);
                let (x, y) = (left - area.left * k, area.bottom * (1. - k));
                let fit = usvg::Transform::from_row(k, 0., 0., k, x, y);
                out.push((text.id().to_owned(), fit));
            }
            _ => {}
        }
    }
}

/// Places every node of `group` whose id is `wanted`, `parent` the transform above it.
fn collect(
    group: &usvg::Group,
    parent: usvg::Transform,
    page: usize,
    wanted: &HashSet<String>,
    out: &mut HashMap<String, Placed>,
) {
    let transform = parent.pre_concat(group.transform());
    for node in group.children() {
        if wanted.contains(node.id())
            && let Some(area) = ink(node, transform)
        {
            out.insert(node.id().to_owned(), Placed { page, area });
        }
        if let usvg::Node::Group(child) = node {
            collect(child, transform, page, wanted, out);
        }
    }
}

/// The box around what `node` draws on the page, `parent` the transform above it: each group's
/// own transform composed the way resvg draws, and empty groups taking no room, nor what is hidden
/// (Verovio marks where a section starts with a dot no one sees, over the system). A text is its
/// letters' outlines: its own box is as tall as its font says, far more than a note for [`MUSIC`].
fn ink(node: &usvg::Node, parent: usvg::Transform) -> Option<Area> {
    let group = match node {
        usvg::Node::Group(group) => group,
        usvg::Node::Text(text) => text.flattened(),
        usvg::Node::Path(path) if !path.is_visible() => return None,
        _ => return node.bounding_box().transform(parent).map(Area::of),
    };
    let transform = parent.pre_concat(group.transform());
    group
        .children()
        .iter()
        .filter_map(|child| ink(child, transform))
        .reduce(Area::union)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::engraver;

    /// A page shaped as Verovio draws one: a nested, scaled `<svg>`, a page margin moved by a
    /// transform, glyphs placed by `<use>` with an offset, and an empty group.
    const PAGE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="200px" height="100px" version="1.1">
<defs><path id="head" d="M0 0 L10 0 L10 8 L0 8 Z"/></defs>
<svg class="definition-scale" viewBox="0 0 2000 1000">
<g class="page-margin" transform="translate(100, 50)">
<g id="sys1" class="system">
  <g class="placeholder" visibility="hidden"><ellipse cx="0" cy="0" rx="40" ry="40"/></g>
  <path d="M0 100 L1800 100" stroke="black" stroke-width="2"/>
  <path d="M0 300 L1800 300" stroke="black" stroke-width="2"/>
  <g id="m1" class="measure">
    <path d="M0 100 L0 300" stroke="black" stroke-width="2"/>
    <g id="n1" class="note">
      <g id="h1" class="notehead"><use xlink:href="#head" x="200" y="150" transform="translate(200, 150) scale(2, 2) translate(-200, -150)"/></g>
      <g id="s1" class="stem"><path d="M218 50 L218 166" stroke="black" stroke-width="2"/></g>
    </g>
    <g id="empty" class="dir"></g>
  </g>
  <g id="m2" class="measure">
    <path d="M900 100 L900 300" stroke="black" stroke-width="2"/>
    <g id="n2" class="note">
      <g class="notehead"><use xlink:href="#head" x="1100" y="200"/></g>
      <g id="s2" class="stem"><path d="M1108 100 L1108 208" stroke="black" stroke-width="2"/></g>
    </g>
  </g>
</g>
</g>
</svg>
</svg>"##;

    fn event(at: f64, on: &[&str], off: &[&str], measure: Option<&str>) -> Event {
        Event {
            tstamp: at,
            qstamp: at / 500.,
            on: on.iter().map(|id| id.to_string()).collect(),
            off: off.iter().map(|id| id.to_string()).collect(),
            measure_on: measure.map(str::to_owned),
        }
    }

    fn score() -> Score {
        let events = vec![
            event(0., &["n1"], &[], Some("m1")),
            event(1000., &["n2"], &["n1"], Some("m2")),
            // The repeat plays m1 again.
            event(2000., &["n1"], &["n2"], Some("m1")),
            event(3000., &[], &["n1"], None),
        ];
        Score::place(Engraved {
            pages: vec![PAGE.to_owned()],
            events,
            numbers: HashMap::from([("m1".to_owned(), "1".to_owned())]),
            midi: Vec::new(),
            written: HashMap::new(),
            fingers: HashMap::new(),
            spelled: HashMap::new(),
            slurs: Vec::new(),
            source: None,
        })
        .unwrap()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn a_notehead_is_placed_by_its_transforms_composed() {
        let score = score();
        let head = score.at(0.).sounding[0];
        // Units of the outer page: the viewBox halves everything, the margin moves it by
        // (100, 50), the `<use>` scales the glyph by 2 around (200, 150).
        let expected = Area {
            left: (100. + 200.) / 10.,
            top: (50. + 150.) / 10.,
            right: (100. + 220.) / 10.,
            bottom: (50. + 166.) / 10.,
        };
        let area = head.area;
        assert!(
            close(area.left, expected.left)
                && close(area.top, expected.top)
                && close(area.right, expected.right)
                && close(area.bottom, expected.bottom),
            "{area:?} is not {expected:?}"
        );
    }

    #[test]
    fn a_note_says_its_name_its_place_and_where_its_accidental_comes_from() {
        use Accidental::{Carried, Signature, Written};
        let cache = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(cache.path().join("gamme")));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let engraved = engraver
            .engrave(&fixtures.join("notes-to-read.musicxml"))
            .unwrap();
        let events = engraved.events.clone();
        let score = Score::place(engraved).unwrap();
        // The notes of a moment, from the top of the page down.
        let read = |event: &Event| {
            let mut notes: Vec<_> = event
                .on
                .iter()
                .map(|id| {
                    let (head, read) = (score.head(id).unwrap(), score.reading(id).unwrap());
                    let said = (read.letter, read.alter, read.place.unwrap());
                    (head.area.top, said, read.accidental, read.sign)
                })
                .collect();
            notes.sort_by(|a, b| a.0.total_cmp(&b.0));
            notes
        };
        let said = |event: &Event| -> Vec<_> { read(event).iter().map(|note| note.1).collect() };
        let starts: Vec<&Event> = events.iter().filter(|e| e.measure_on.is_some()).collect();
        // D over a chord of the left hand: D, B and G.
        assert_eq!(
            said(starts[0]),
            [(1, 0, 6), (1, 0, 11), (6, 0, 9), (4, 0, 7)]
        );
        assert_eq!(
            said(starts[4]),
            [(3, 1, 8), (1, 0, 6), (6, 0, 4), (5, 0, 3), (4, 0, 2)]
        );
        // The F of the chord is the signature's, and says which sign.
        let (top, _, accidental, sign) = read(starts[4])[0];
        assert_eq!(accidental, Signature);
        let sign = sign.unwrap();
        assert!(sign.area.left < score.head(&starts[4].on[0]).unwrap().area.left);
        assert!(sign.area.top < top && top < sign.area.bottom, "on its line");
        // A flat and a natural written on their notes.
        let written = read(starts[5]);
        assert_eq!(written[0].1, (2, -1, 7));
        assert_eq!((written[0].2, written[0].3), (Written, None));
        assert_eq!(written[3].1, (3, 0, 1));
        assert_eq!(written[1].2, Carried, "none at all");
    }

    #[test]
    fn a_measure_is_as_tall_as_its_system_and_an_empty_group_takes_no_room() {
        let score = score();
        let measures = score.measures();
        assert_eq!(
            measures.len(),
            3,
            "the repeat plays the first measure again"
        );
        let first = measures[0].area;
        // m1 draws from its barline (x 0) to its notehead (x 220); its empty group does not
        // pull it to 0, 0. Boxes are those of the shapes, strokes left out.
        assert!(close(first.left, (100. + 0.) / 10.), "{first:?}");
        assert!(close(first.right, (100. + 220.) / 10.), "{first:?}");
        // Its height is its system's: from the stem's top (y 50) to the lowest line (y 300).
        assert!(close(first.top, (50. + 50.) / 10.), "{first:?}");
        assert!(close(first.bottom, (50. + 300.) / 10.), "{first:?}");
        assert_eq!(measures[2].area, first);
        assert_eq!(
            measures.iter().map(|m| m.number).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        // Named as printed; a measure with no number of its own by its order of play.
        assert_eq!(
            measures.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["1", "2", "1"]
        );
    }

    #[test]
    fn the_cursor_glides_from_note_to_note_in_its_measure() {
        let score = score();
        let start = score.at(0.).cursor.unwrap();
        assert!(close(start.x, 30.), "{start:?}");
        let half = score.at(500.).cursor.unwrap();
        // Halfway to the note of the next measure, on the same system.
        assert!(close(half.x, (30. + 120.) / 2.), "{half:?}");
        let second = score.at(1000.);
        assert_eq!(second.measure.unwrap().number, 2);
        assert!(close(second.cursor.unwrap().x, 120.));
        // Back at the repeat: the cursor is in the first measure again.
        let again = score.at(2500.);
        assert_eq!(again.measure.unwrap().number, 3);
        let x = again.cursor.unwrap().x;
        assert!(x >= 30. && x <= score.measures()[2].area.right, "{x}");
        assert!(score.at(-1.).cursor.is_none());
    }

    /// Verovio itself, on the fixture: 108 measures over three pages, the first eight repeated.
    #[test]
    fn a_piece_is_engraved_and_its_cursor_is_in_the_measure_played() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(cache.path().join("gamme")));
        let piece =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let score = Score::place(engraver.engrave(&piece).unwrap()).unwrap();
        assert_eq!(score.pages().len(), 3);

        let measures = score.measures();
        assert_eq!(measures.len(), 116, "108 measures, 8 of them played twice");
        let names: Vec<&str> = measures.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(
            names[..10],
            ["1", "2", "3", "4", "5", "6", "7", "8", "1", "2"]
        );
        assert_eq!(names[115], "108");
        assert_eq!(
            measures[8].area, measures[0].area,
            "the repeat is the same measure"
        );
        let pages: HashSet<usize> = measures.iter().map(|m| m.page).collect();
        assert_eq!(pages.len(), 3, "measures on every page");

        for (index, measure) in measures.iter().enumerate() {
            let end = measures
                .get(index + 1)
                .map_or(score.duration(), |next| next.at);
            let moment = score.at((measure.at + end) / 2.);
            let name = &measure.name;
            assert_eq!(moment.measure, Some(measure), "measure {name}");
            let cursor = moment.cursor.unwrap();
            assert_eq!(cursor.page, measure.page, "measure {name}");
            let area = measure.area;
            assert!(
                (area.left..=area.right).contains(&cursor.x),
                "measure {name}: the cursor at {cursor:?} is out of {area:?}"
            );
            assert!(!moment.sounding.is_empty(), "measure {name}");
            for head in moment.sounding {
                let inside = head.page == measure.page
                    && head.area.left >= area.left
                    && head.area.right <= area.right
                    && head.area.top >= area.top
                    && head.area.bottom <= area.bottom;
                assert!(
                    inside,
                    "measure {name}: a head at {head:?} is out of {area:?}"
                );
                // A head is wider than tall; with its stem, a note is not.
                let a = head.area;
                assert!(a.height() < a.width(), "a head, not its stem: {head:?}");
            }
        }

        // Verovio's resources went into the cache, once, and nothing else did.
        let entries: Vec<_> = std::fs::read_dir(cache.path().join("gamme"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(
            matches!(&entries[..], [one] if one.starts_with("verovio-")),
            "{entries:?}"
        );
    }

    #[test]
    fn every_fingering_is_drawn_in_line_with_its_note() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(cache.path().join("gamme")));
        let piece =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let mut fings = HashSet::new();
        for svg in &engraved.pages {
            let options = roxmltree::ParsingOptions {
                allow_dtd: true,
                ..roxmltree::ParsingOptions::default()
            };
            let document = roxmltree::Document::parse_with_options(svg, options).unwrap();
            fings.extend(
                document
                    .descendants()
                    .filter(|node| node.attribute("class") == Some("fing"))
                    .map(|node| node.attribute("id").unwrap().to_owned()),
            );
        }
        assert_eq!(fings.len(), 28, "as many as the file writes");
        assert_eq!(engraved.fingers.len(), 28);
        let score = Score::place(engraved).unwrap();
        let mut placed = HashMap::new();
        for (at, page) in score.pages().iter().enumerate() {
            let above = usvg::Transform::default();
            collect(page.tree().root(), above, at, &fings, &mut placed);
        }
        assert_eq!(placed.len(), 28, "each draws its figure");
        for fing in placed.values() {
            let middle = (fing.area.left + fing.area.right) / 2.;
            let over = score.heads.values().any(|head| {
                let width = head.area.width();
                head.page == fing.page
                    && (head.area.left - width / 2. ..head.area.right + width / 2.)
                        .contains(&middle)
            });
            assert!(over, "{fing:?} is over no note");
        }
    }

    /// The key a reader finds for each note of a page, by its id: its height on its staff, under the
    /// last clef drawn before it there. Neither accidentals nor octave lines are read. One
    /// key for each staff, from the top: a note may be drawn on another than its voice's.
    fn as_read(svg: &str) -> HashMap<String, Vec<u8>> {
        type Node<'a, 'input> = roxmltree::Node<'a, 'input>;
        fn all<'a, 'input>(within: Node<'a, 'input>, class: &str) -> Vec<Node<'a, 'input>> {
            let is = |node: &Node| {
                node.attribute("class")
                    .is_some_and(|said| said.split_whitespace().any(|one| one == class))
            };
            within.descendants().filter(is).collect()
        }
        /// The first symbol a group draws, if any: its code in the font, and where it is put.
        fn symbol<'a>(group: Node<'a, '_>) -> Option<(&'a str, f32, f32)> {
            let mut below = group.descendants();
            let drawn = below.find(|node| node.tag_name().name() == "use")?;
            let href = drawn.attribute(("http://www.w3.org/1999/xlink", "href"));
            let put = drawn.attribute("transform").unwrap();
            let put = put.strip_prefix("translate(").unwrap();
            let (x, y) = put.split_once(')').unwrap().0.split_once(',').unwrap();
            let number = |text: &str| text.trim().parse().unwrap();
            Some((&href.unwrap()[1..5], number(x), number(y)))
        }
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        let document = roxmltree::Document::parse_with_options(svg, options).unwrap();
        let mut read = HashMap::new();
        for system in all(document.root(), "system") {
            // Each staff's clefs: where they are, and the white key of the line they name.
            let mut clefs: HashMap<usize, Vec<(f32, f32, i32)>> = HashMap::new();
            let mut notes = Vec::new();
            for measure in all(system, "measure") {
                for (staff, group) in all(measure, "staff").into_iter().enumerate() {
                    // Its five lines come first, from the top: "M0 1000 L500 1000".
                    let lines: Vec<f32> = group
                        .children()
                        .filter_map(|node| node.attribute("d")?.split_whitespace().nth(1))
                        .take(5)
                        .map(|y| y.parse().unwrap())
                        .collect();
                    let step = (lines[4] - lines[0]) / 8.;
                    // A clef both voices have is drawn by one of them: the other's group is empty.
                    for (code, x, y) in all(group, "clef").into_iter().filter_map(symbol) {
                        // The full clef of a line's start, or the small one of a change.
                        let key = match code {
                            "E050" | "E07A" => 4 * 7 + 4,
                            "E062" | "E07C" => 3 * 7 + 3,
                            other => panic!("{other} is no clef of the fixture"),
                        };
                        clefs.entry(staff).or_default().push((x, y, key));
                    }
                    for note in all(group, "note") {
                        // A hidden one has no head.
                        let head = all(note, "notehead").into_iter().find_map(symbol);
                        let Some((_, x, y)) = head else {
                            continue;
                        };
                        notes.push((note.attribute("id").unwrap(), x, y, step));
                    }
                }
            }
            for (id, x, y, step) in notes {
                let on = |staff: usize| {
                    let before = clefs[&staff].iter().filter(|clef| clef.0 < x);
                    let clef = before.max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
                    let white = clef.2 + ((clef.1 - y) / step).round() as i32;
                    let within = [0, 2, 4, 5, 7, 9, 11][white.rem_euclid(7) as usize];
                    (12 * (white.div_euclid(7) + 1) + within) as u8
                };
                read.insert(id.to_owned(), (0..clefs.len()).map(on).collect());
            }
        }
        read
    }

    /// A fixture engraved, with the key each of its notes sounds and the one it is read as, sorted.
    fn sounded_and_read(name: &str) -> (Engraved, Vec<(u8, u8)>) {
        let cache = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(cache.path().join("gamme")));
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let engraved = engraver.engrave(&fixtures.join(name)).unwrap();
        let mut keys: Vec<_> = engraved
            .pages
            .iter()
            .flat_map(|svg| as_read(svg))
            .map(|(id, read)| {
                let note = &engraved.written[&id];
                (note.key.unwrap(), read[usize::from(note.staff) - 1])
            })
            .collect();
        keys.sort_unstable();
        (engraved, keys)
    }

    #[test]
    fn a_clef_given_away_from_its_notes_is_drawn_before_them() {
        let (_, mut keys) = sounded_and_read("clefs-between-voices.musicxml");
        assert_eq!(keys.len(), 16, "every note of the file");
        keys.retain(|(written, read)| written != read);
        assert!(keys.is_empty(), "(written, read): {keys:?}");
    }

    #[test]
    fn both_voices_are_drawn_an_octave_lower_under_an_8va_and_only_there() {
        let (engraved, keys) = sounded_and_read("octave-line-voices.musicxml");
        let under = [
            (76, 64),
            (77, 65),
            (79, 67),
            (81, 69),
            (84, 72),
            (86, 74),
            (88, 76),
            (89, 77),
        ];
        let mut wanted: Vec<(u8, u8)> = [64, 65, 65, 67, 72, 74, 74, 76]
            .map(|key| (key, key))
            .into_iter()
            .chain(under)
            .collect();
        wanted.sort_unstable();
        assert_eq!(keys, wanted, "(sounded, read)");
        let played = crate::timeline::Timeline::from_engraved(
            &engraved.midi,
            &engraved.events,
            &engraved.written,
        );
        let mut played: Vec<u8> = played.unwrap().notes().iter().map(|it| it.key).collect();
        played.sort_unstable();
        let sounded: Vec<u8> = wanted.iter().map(|&(sounded, _)| sounded).collect();
        assert_eq!(played, sounded);
    }

    #[test]
    fn every_note_is_read_in_the_clef_drawn_before_it() {
        let (engraved, mut misread) = sounded_and_read("changing-clefs.musicxml");
        assert_eq!(misread.len(), 30, "every note of the file");
        misread.retain(|(written, read)| written != read);
        assert!(misread.is_empty(), "(written, read): {misread:?}");
        // What is hidden lengthens no measure: one of them is of two beats, the others of four.
        let starts: Vec<f64> = engraved
            .events
            .iter()
            .filter(|event| event.measure_on.is_some())
            .map(|event| event.qstamp)
            .collect();
        assert_eq!(starts, [0., 4., 8., 12., 16., 20., 24., 28., 30.]);
    }

    /// Verovio puts the pictures of an MEI score in its page, by a path or whole.
    #[test]
    fn a_picture_a_score_names_is_never_read_and_the_score_opens_without_it() {
        fn pictures(group: &usvg::Group) -> usize {
            let of = |node: &usvg::Node| match node {
                usvg::Node::Group(child) => pictures(child),
                usvg::Node::Image(_) => 1,
                _ => 0,
            };
            group.children().iter().map(of).sum()
        }
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("picture.svg");
        let picture = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0 L9 0 L9 9 Z"/></svg>"#;
        std::fs::write(&file, picture).unwrap();
        // Where the file system says when a file was read, it says so of this one from now on.
        let long_ago = std::time::SystemTime::UNIX_EPOCH;
        let times = std::fs::FileTimes::new().set_accessed(long_ago);
        let opened = std::fs::File::options().write(true).open(&file).unwrap();
        opened.set_times(times).unwrap();
        let inside = {
            use base64::Engine as _;
            let picture = base64::engine::general_purpose::STANDARD.encode(picture);
            format!("data:image/svg+xml;base64,{picture}")
        };
        let dance = std::fs::read_to_string(here.join("tests/fixtures/short-dance.mei")).unwrap();
        let engraver = engraver::Engraver::start(Some(folder.path().join("gamme")));
        let mut shown = Vec::new();
        for named in [file.to_str().unwrap(), &inside] {
            let head = format!(
                r#"<pgHead func="first"><fig><svg xmlns="http://www.w3.org/2000/svg" width="20px" height="20px"><image href="{named}" width="9" height="9"/></svg></fig></pgHead><staffGrp>"#
            );
            let piece = folder.path().join("dance.mei");
            std::fs::write(&piece, dance.replacen("<staffGrp>", &head, 1)).unwrap();
            let engraved = engraver.engrave(&piece).unwrap();
            assert!(engraved.pages[0].contains(named), "Verovio left it out");
            let score = Score::place(engraved).unwrap();
            assert!(!score.heads.is_empty());
            shown.push(pictures(score.pages()[0].tree().root()));
        }
        assert_eq!(shown, [0, 0], "the pictures of the page");
        let read = std::fs::metadata(&file).unwrap().accessed().unwrap();
        assert_eq!(read, long_ago);
    }

    /// Its image would fill the memory of the window.
    #[test]
    fn a_page_taller_than_any_score_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(folder.path().join("gamme")));
        let song =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/little-song.musicxml");
        let mut engraved = engraver.engrave(&song).unwrap();
        let page = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10px" height="9000000px"><path d="M0 0 L9 0 L9 9 Z"/></svg>"#;
        engraved.pages.push(page.into());
        let refused = Score::place(engraved).err();
        assert!(
            refused.is_some_and(|why| why.contains("too tall")),
            "it is drawn"
        );
    }

    /// Gamme's own pieces (`pieces/`), each note against its file: the line it is drawn on, under
    /// the clef before it, and the key it is played on.
    #[test]
    fn the_published_pieces_are_read_and_played_as_their_files_say() {
        let folder = tempfile::tempdir().unwrap();
        let engraver = engraver::Engraver::start(Some(folder.path().join("gamme")));
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let mut pieces: Vec<_> = std::fs::read_dir(scores)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        pieces.sort();
        let mut wrong = Vec::new();
        for piece in pieces {
            let name = piece.file_name().unwrap().to_str().unwrap();
            let bytes = std::fs::read(&piece).unwrap();
            let (_, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
            // Each note is given an id, which Verovio keeps.
            let score = String::from_utf8(score).unwrap();
            let mut parts = score.split("<note");
            let mut named = parts.next().unwrap().to_owned();
            for (place, part) in parts.enumerate() {
                named += "<note";
                if part.starts_with(['>', ' ']) {
                    named += &format!(" id=\"n{place}\"");
                }
                named += part;
            }
            let file = folder.path().join("piece.musicxml");
            std::fs::write(&file, &named).unwrap();
            let engraved = engraver.engrave(&file).unwrap();
            let read: HashMap<String, Vec<u8>> =
                engraved.pages.iter().flat_map(|svg| as_read(svg)).collect();

            let options = roxmltree::ParsingOptions {
                allow_dtd: true,
                ..roxmltree::ParsingOptions::default()
            };
            let document = roxmltree::Document::parse_with_options(&named, options).unwrap();
            for note in document.descendants().filter(|n| n.has_tag_name("note")) {
                let said = |name: &str| note.descendants().find(|n| n.has_tag_name(name))?.text();
                let Some(step) = said("step") else {
                    continue;
                };
                let id = note.attribute("id").unwrap();
                let within = [9, 11, 0, 2, 4, 5, 7][usize::from(step.as_bytes()[0] - b'A')];
                let octave: i32 = said("octave").unwrap().parse().unwrap();
                let alter: i32 = said("alter").map_or(0, |alter| alter.parse().unwrap());
                let measure = note.parent_element().unwrap().attribute("number").unwrap();
                let at = format!("{name}, measure {measure}, {step}{octave}");
                let played = engraved.written.get(id).and_then(|written| written.key);
                if played.map(i32::from) != Some(12 * (octave + 1) + within + alter) {
                    wrong.push(format!("{at} altered by {alter}: played {played:?}"));
                }
                // An octave line moves it by octaves, a wrong clef never does.
                let staff: usize = said("staff").map_or(1, |staff| staff.parse().unwrap());
                let hidden = note.attribute("print-object") == Some("no");
                match read.get(id).map(|keys| keys[staff - 1]) {
                    Some(key) if i32::from(key % 12) == within => {}
                    None if hidden => {}
                    key => wrong.push(format!("{at}: read {key:?}")),
                }
            }
        }
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    /// The exercise engraved under `title`: the pages as Verovio drew them, and the score.
    fn titled(title: &str) -> (Vec<String>, Score) {
        let folder = tempfile::tempdir().unwrap();
        let exercise =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let exercise = std::fs::read_to_string(exercise).unwrap();
        let named = "<work-title>Exercise in C</work-title>";
        assert!(exercise.contains(named));
        let piece = folder.path().join("titled.musicxml");
        let title = format!("<work-title>{title}</work-title>");
        std::fs::write(&piece, exercise.replace(named, &title)).unwrap();
        let engraver = engraver::Engraver::start(Some(folder.path().join("gamme")));
        let engraved = engraver.engrave(&piece).unwrap();
        let pages = engraved.pages.clone();
        (pages, Score::place(engraved).unwrap())
    }

    /// The box of the text on the first page that says `what`, all of it.
    fn text(score: &Score, what: &str) -> Area {
        fn find(group: &usvg::Group, parent: usvg::Transform, what: &str) -> Option<Area> {
            let transform = parent.pre_concat(group.transform());
            group.children().iter().find_map(|node| match node {
                usvg::Node::Group(child) => find(child, transform, what),
                usvg::Node::Text(text) => {
                    let said: String = text.chunks().iter().map(|chunk| chunk.text()).collect();
                    (said.trim() == what).then(|| ink(node, transform))?
                }
                _ => None,
            })
        }
        let page = score.pages()[0].tree();
        find(page.root(), usvg::Transform::default(), what)
            .unwrap_or_else(|| panic!("{what:?} is not on the page"))
    }

    /// Whether `title` is whole on the first page, over its first system and in its middle.
    fn assert_over_the_score(score: &Score, title: Area) {
        let (width, _) = score.page_size(0);
        assert!(
            title.left >= 0. && title.right <= width && title.top >= 0.,
            "{title:?} is cut by a page {width} wide"
        );
        let system = score.measures()[0].area;
        assert!(title.bottom <= system.top, "{title:?} is on {system:?}");
        let middle = (title.left + title.right) / 2.;
        assert!(
            (middle - width / 2.).abs() < width * 0.01,
            "{title:?} is not in the middle of a page {width} wide"
        );
    }

    /// Whether each system is where Verovio drew it on `pages`.
    fn assert_systems_unmoved(pages: &[String], score: &Score) {
        let mut parts = Parts::default();
        for page in pages {
            parts.read(page).unwrap();
        }
        let systems: HashSet<String> = parts.systems.into_values().collect();
        let places = |trees: Vec<Arc<usvg::Tree>>| {
            let mut placed = HashMap::new();
            for (page, tree) in trees.iter().enumerate() {
                let parent = usvg::Transform::default();
                collect(tree.root(), parent, page, &systems, &mut placed);
            }
            placed
        };
        let options = usvg::Options {
            fontdb: fonts(),
            ..usvg::Options::default()
        };
        let drawn = pages
            .iter()
            .map(|page| Arc::new(usvg::Tree::from_str(page, &options).unwrap()));
        let drawn = places(drawn.collect());
        assert_eq!(drawn.len(), systems.len());
        let own = score.pages().iter().map(Page::tree);
        assert_eq!(places(own.collect()), drawn);
    }

    #[test]
    fn a_short_title_is_whole_over_the_score() {
        let (pages, score) = titled("Exercise in C");
        assert_over_the_score(&score, text(&score, "Exercise in C"));
        assert_systems_unmoved(&pages, &score);
    }

    #[test]
    fn a_title_longer_than_the_first_system_is_whole_over_the_score() {
        let title = "An Exercise in C, Written to Be Longer Than the First System of Its Own Score, \
                     With Every One of Its Words Kept on the Page";
        let (pages, score) = titled(title);
        let area = text(&score, title);
        assert_over_the_score(&score, area);
        // It takes the room there is, no less.
        let (width, _) = score.page_size(0);
        assert!(area.width() > width * 0.9, "{area:?} of {width}");
        assert_systems_unmoved(&pages, &score);
    }

    /// A piece at 120 `unit`s a minute (MusicXML's beat unit).
    fn marked(unit: &str) -> Score {
        let folder = tempfile::tempdir().unwrap();
        let round =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/round-and-back.musicxml");
        let round = std::fs::read_to_string(round).unwrap();
        let quarter = "<beat-unit>quarter</beat-unit>";
        assert!(round.contains(quarter));
        let piece = folder.path().join("marked.musicxml");
        std::fs::write(&piece, round.replace(quarter, unit)).unwrap();
        let engraver = engraver::Engraver::start(Some(folder.path().join("gamme")));
        Score::place(engraver.engrave(&piece).unwrap()).unwrap()
    }

    /// The tempo mark of `score`, as its page draws it: each character with the family of the font
    /// its glyph is from, `None` when no font has it.
    fn tempo_mark(score: &Score) -> Vec<(String, Option<String>)> {
        fn find(group: &usvg::Group) -> Option<&usvg::Text> {
            group.children().iter().find_map(|node| match node {
                usvg::Node::Group(child) => find(child),
                usvg::Node::Text(text) => {
                    let said: String = text.chunks().iter().map(|chunk| chunk.text()).collect();
                    said.contains("120").then_some(&**text)
                }
                _ => None,
            })
        }
        let page = score.pages()[0].tree();
        let mark = find(page.root()).expect("the tempo mark is on the page");
        mark.layouted()
            .iter()
            .flat_map(|span| &span.positioned_glyphs)
            .map(|glyph| {
                let face = page.fontdb().face(glyph.font).unwrap();
                let family = (glyph.id.0 != 0).then(|| face.families[0].0.clone());
                (glyph.text.clone(), family)
            })
            .collect()
    }

    /// Whether `mark` draws `symbol` with the font the score is engraved in.
    fn assert_drawn(mark: &[(String, Option<String>)], symbol: &str) {
        let drawn = (symbol.to_owned(), Some("Bravura".to_owned()));
        assert!(mark.contains(&drawn), "{symbol:?} is not drawn: {mark:?}");
    }

    /// SMuFL's metNoteQuarterUp and metAugmentationDot.
    const QUARTER: &str = "\u{ECA5}";
    const DOT: &str = "\u{ECB7}";

    #[test]
    fn a_tempo_mark_draws_its_quarter_note() {
        let mark = tempo_mark(&marked("<beat-unit>quarter</beat-unit>"));
        assert_drawn(&mark, QUARTER);
        assert!(mark.iter().all(|(text, _)| text != DOT), "{mark:?}");
    }

    #[test]
    fn a_tempo_mark_draws_its_dotted_quarter_note() {
        let mark = tempo_mark(&marked("<beat-unit>quarter</beat-unit><beat-unit-dot/>"));
        assert_drawn(&mark, QUARTER);
        assert_drawn(&mark, DOT);
    }

    #[test]
    fn a_tempo_mark_makes_its_system_no_taller_than_its_note() {
        let score = marked("<beat-unit>quarter</beat-unit>");
        // The cursor and the measure shown stay under the title.
        assert_over_the_score(&score, text(&score, "Round and Back"));
    }

    #[test]
    fn the_notes_that_sound_are_those_started_and_not_stopped() {
        let score = score();
        assert_eq!(score.at(999.).sounding.len(), 1);
        let second = score.at(1000.).sounding;
        assert_eq!(second.len(), 1);
        // The head Verovio gave no id, without its stem.
        let head = second[0].area;
        assert!(close(head.left, 120.) && close(head.top, 25.), "{head:?}");
        assert!(score.at(3000.).sounding.is_empty());
        assert_eq!(score.duration(), 3000.);
    }

    #[test]
    fn a_note_played_is_found_by_its_id_at_its_head() {
        let score = score();
        assert_eq!(score.head("n1"), Some(score.at(0.).sounding[0]));
        assert_eq!(score.head("n2"), Some(score.at(1000.).sounding[0]));
        assert_eq!(score.head("m1"), None, "a measure is no note");
    }
}
