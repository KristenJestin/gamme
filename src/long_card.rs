//! A card of many rows, the kit's [`ListCard`] to the pixel, which makes and draws only the rows in
//! view: a level of a thousand pieces costs what a level of twenty does. It waits to be in the kit.
//!
//! It scrolls with its page and has no scroll of its own, so neither of GPUI's lists would do. The
//! height of every row is known without making it: rows of the same kind are as high as each other,
//! so one of each kind is measured. Where the card stands in the view is only known once the page is
//! laid out, and that is when its rows are chosen: a scroll, a fold or a first frame never shows
//! the rows of the frame before.
//!
//! The rows not drawn leave their room as the margins of those that are ([`Room`]).

use std::ops::Range;

use gpui_design_system::{ListCard, ListRow};
use gpui_kit::*;

/// The room a row keeps, above and below it, for those around it that are not drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Room {
    above: Pixels,
    below: Pixels,
}

impl Room {
    /// Given to [`ListRow::decorate`], which every row of the card calls once.
    pub fn keep(self, row: Stateful<Div>) -> Stateful<Div> {
        row.mt(self.above).mb(self.below)
    }
}

/// Makes a row: its index, and the room it keeps, none when it is only measured.
type Make = Box<dyn Fn(usize, Option<Room>, &mut App) -> Option<ListRow>>;

pub struct LongCard {
    id: ElementId,
    kinds: Vec<u8>,
    held: Option<usize>,
    make: Make,
}

impl LongCard {
    /// A card with a row for each of `kinds`: two rows of the same kind are as high as each other.
    /// A row that is only measured shows nothing: it goes without what may be drawn once alone.
    pub fn new(
        id: impl Into<ElementId>,
        kinds: Vec<u8>,
        make: impl Fn(usize, Option<Room>, &mut App) -> Option<ListRow> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            kinds,
            held: None,
            make: Box::new(make),
        }
    }

    /// The row that is drawn out of view too: the one with the keyboard, which would lose it.
    pub fn held(mut self, row: Option<usize>) -> Self {
        self.held = row;
        self
    }

    /// How high a card of these rows is.
    fn height(&self, rows: &[usize], window: &mut Window, cx: &mut App) -> Pixels {
        let id = ElementId::NamedChild(self.id.clone().into(), "measured".into());
        let mut card = ListCard::new(id);
        for &row in rows {
            if let Some(row) = (self.make)(row, None, cx) {
                card = card.row(row);
            }
        }
        // In a block, as wide as it can be, whatever the card is.
        let mut card = div().child(card).into_any_element();
        let room = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        card.layout_as_root(room, window, cx).height
    }

    fn places(&self, window: &mut Window, cx: &mut App) -> Places {
        let edges = self.height(&[], window, cx);
        let mut heights: Vec<(u8, Pixels)> = Vec::new();
        for (row, &kind) in self.kinds.iter().enumerate() {
            if heights.iter().all(|(known, _)| *known != kind) {
                heights.push((kind, self.height(&[row], window, cx) - edges));
            }
        }
        let line = match self.kinds.len() {
            0 | 1 => px(0.),
            _ => self.height(&[0, 0], window, cx) - edges - heights[0].1 * 2.,
        };
        let height = |kind: &u8| {
            let known = heights.iter().find(|(known, _)| known == kind);
            known.map_or(px(0.), |(_, height)| *height)
        };
        Places::new(edges / 2., line, self.kinds.iter().map(height))
    }
}

/// Where the rows of a card are, from its top.
pub struct Places {
    /// The card's border.
    edge: Pixels,
    /// The line between two rows.
    line: Pixels,
    /// Each row, without the line above it.
    rows: Vec<Range<Pixels>>,
}

impl Places {
    fn new(edge: Pixels, line: Pixels, heights: impl Iterator<Item = Pixels>) -> Self {
        let mut top = edge;
        let rows = heights
            .map(|height| {
                let row = top..top + height;
                top = row.end + line;
                row
            })
            .collect();
        Self { edge, line, rows }
    }

    fn end(&self) -> Pixels {
        self.rows.last().map_or(self.edge, |row| row.end)
    }

    fn height(&self) -> Pixels {
        self.end() + self.edge
    }

    /// The rows to draw when `view` is what shows of the card, each with the room it keeps: those in
    /// it, one more on each side, and `held`. The first and the last drawn are as the first and the
    /// last of a card, round and with no line above: that is out of view, unless they are.
    fn drawn(&self, view: Range<Pixels>, held: Option<usize>) -> Vec<(usize, Room)> {
        let mut rows: Vec<usize> = Vec::new();
        if view.start < view.end && view.end > px(0.) && view.start < self.height() {
            let first = self.rows.partition_point(|row| row.end <= view.start);
            let after = self.rows.partition_point(|row| row.start < view.end);
            rows.extend(first.saturating_sub(1)..(after + 1).min(self.rows.len()));
        }
        if let Some(held) = held.filter(|held| *held < self.rows.len())
            && let Err(at) = rows.binary_search(&held)
        {
            rows.insert(at, held);
        }
        let mut top = self.edge;
        let mut drawn: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let above = self.rows[row].start - top;
                top = self.rows[row].end + self.line;
                let below = px(0.);
                (row, Room { above, below })
            })
            .collect();
        if let Some((row, room)) = drawn.last_mut() {
            room.below = self.end() - self.rows[*row].end;
        }
        drawn
    }
}

impl IntoElement for LongCard {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for LongCard {
    type RequestLayoutState = Places;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Places) {
        let places = self.places(window, cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = places.height().into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), places)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        places: &mut Places,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        // What the page shows; more, on the frames where GPUI keeps what is around it for the next
        // ones, which then only move it.
        let shown = window.content_mask().bounds;
        let view = shown.top() - bounds.top()..shown.bottom() - bounds.top();
        let drawn = places.drawn(view, self.held);
        if drawn.is_empty() {
            return None;
        }
        let mut card = ListCard::new(self.id.clone());
        for (row, room) in drawn {
            if let Some(row) = (self.make)(row, Some(room), cx) {
                card = card.row(row);
            }
        }
        let mut card = div().w(bounds.size.width).child(card).into_any_element();
        let room = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::MinContent,
        );
        card.prepaint_as_root(bounds.origin, room, window, cx);
        Some(card)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Places,
        card: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(card) = card {
            card.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::{Identity, ListCard, ListRow, Theme};
    use gpui_kit::prelude::FluentBuilder as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, Bounds, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
        Pixels, Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestAppContext,
        VisualTestContext, Window, div, point, px, size,
    };

    use super::{LongCard, Places, Room};
    use crate::theme;

    fn rows(drawn: &[(usize, Room)]) -> Vec<usize> {
        drawn.iter().map(|(row, _)| *row).collect()
    }

    #[test]
    fn the_rows_in_view_are_drawn_and_one_more_on_each_side() {
        let places = Places::new(px(1.), px(1.), std::iter::repeat_n(px(52.), 100));
        assert_eq!(places.height(), px(2. + 100. * 53. - 1.));
        let drawn = |from: f32, to: f32, held| rows(&places.drawn(px(from)..px(to), held));
        assert_eq!(drawn(0., 106., None), [0, 1, 2]);
        assert_eq!(drawn(531., 637., None), [9, 10, 11, 12]);
        assert_eq!(drawn(5_250., 9_000., None), [98, 99]);
        // Out of view, before it and after it, and where nothing shows.
        assert!(drawn(-600., 0., None).is_empty());
        assert!(drawn(5_301., 6_000., None).is_empty());
        assert!(drawn(600., 600., None).is_empty());
        // The one held is drawn wherever it is, once.
        assert_eq!(drawn(0., 60., Some(50)), [0, 1, 2, 50]);
        assert_eq!(drawn(0., 60., Some(1)), [0, 1, 2]);
        assert_eq!(drawn(-600., 0., Some(50)), [50]);
        assert_eq!(drawn(-600., 0., Some(100)), [0_usize; 0]);
    }

    #[test]
    fn the_rows_not_drawn_leave_their_room() {
        let heights = [52., 60., 52., 60., 52.].map(px);
        let places = Places::new(px(1.), px(1.), heights.into_iter());
        let room = |above: f32, below: f32| Room {
            above: px(above),
            below: px(below),
        };
        let all = places.drawn(px(0.)..places.height(), None);
        assert_eq!(rows(&all), [0, 1, 2, 3, 4]);
        assert!(all.iter().all(|(_, kept)| *kept == room(0., 0.)));
        // The third alone: two rows and their lines above it, a line and a row twice under it.
        let third = places.drawn(px(-10.)..px(-5.), Some(2));
        assert_eq!(third, [(2, room(114., 114.))]);
        // The first and the last: what is between them is above the last.
        let view = px(-10.)..px(1.);
        assert_eq!(rows(&places.drawn(view.clone(), None)), [0]);
        let ends = places.drawn(view, Some(4));
        assert_eq!(ends, [(0, room(0., 0.)), (4, room(175., 0.))]);
    }

    const COUNT: usize = 200;

    /// A page with a card of [`COUNT`] rows of four kinds, whole or drawn in view alone.
    struct Page {
        long: bool,
        held: Option<usize>,
        scroll: ScrollHandle,
    }

    fn row(index: usize, room: Room) -> ListRow {
        ListRow::new(named(index), format!("Study {index}"))
            .when(index % 2 == 1, |row| row.line("A. Writer"))
            .when(index % 3 == 1, |row| row.tag("MIDI"))
            .decorate(move |row| room.keep(row))
    }

    fn named(index: usize) -> ElementId {
        ElementId::Name(format!("row-{index}").into())
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let card = match self.long {
                true => {
                    let kinds = (0..COUNT).map(|index| (index % 6) as u8).collect();
                    let make = |index: usize, room: Option<Room>, _: &mut App| {
                        Some(row(index, room.unwrap_or_default()))
                    };
                    LongCard::new("card", kinds, make)
                        .held(self.held)
                        .into_any_element()
                }
                false => ListCard::new("card")
                    .rows((0..COUNT).map(|index| row(index, Room::default())))
                    .into_any_element(),
            };
            div()
                .id("page")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .p(px(33.))
                        .child(div().h(px(150.)))
                        .child(card)
                        .child(div().h(px(90.))),
                )
        }
    }

    #[gpui_kit::test]
    fn the_rows_drawn_are_where_a_whole_card_has_them(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (page, cx) = cx.add_window_view(|_, _| Page {
            long: false,
            held: None,
            scroll: ScrollHandle::new(),
        });
        cx.simulate_resize(size(px(700.), px(500.)));
        let places = |cx: &mut VisualTestContext| -> Vec<Option<Bounds<Pixels>>> {
            cx.run_until_parked();
            cx.update(|window, _| {
                (0..COUNT)
                    .map(|index| window.try_find(named(index)).map(|row| row.bounds()))
                    .collect()
            })
        };
        let mut lengths = Vec::new();
        for (down, held) in [
            (0., None),
            (777., None),
            (5_000., Some(3)),
            (100_000., None),
        ] {
            let mut show = |long| {
                page.update(cx, |page, cx| {
                    (page.long, page.held) = (long, held);
                    page.scroll.set_offset(point(px(0.), px(-down)));
                    cx.notify();
                });
                let places = places(cx);
                lengths.push(page.read_with(cx, |page, _| page.scroll.max_offset().y));
                places
            };
            let (whole, long) = (show(false), show(true));
            let mut drawn = 0;
            for (index, (whole, long)) in whole.iter().zip(&long).enumerate() {
                let whole = whole.expect("a whole card draws every row");
                let seen = whole.bottom() > px(0.) && whole.top() < px(500.);
                assert!(long.is_some() || !seen, "{index} is in view at {down}");
                if let Some(long) = long {
                    assert_eq!(*long, whole, "{index} at {down}");
                    drawn += 1;
                }
            }
            assert!(drawn <= 13, "{drawn} rows drawn at {down}");
            assert!(held.is_none_or(|held| long[held].is_some()));
        }
        assert!(lengths.iter().all(|length| *length == lengths[0]));
    }
}
