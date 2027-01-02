//! The history as it is shown: each formula at the left and its answer at the right, or below where both don't fit one line. The newest
//! is at the bottom, beside the line where the next is typed.

use paranoid_ui::{
    Context, Key, Measure, MouseButton, Painter, Point, Rect, Response, Scroll, TextStyle, View,
    ViewEvent,
};

use crate::history::Row;
use crate::window::Message;

/// Between an edge and the text beside it, in pixels.
const PADDING: i32 = 4;

/// Between a formula and its answer, at the least: a formula's own spaces are narrower.
const GAP: i32 = 24;

/// 120ths of a wheel's step in one pixel: three rows of about 20 pixels to a step, as in the toolkit's own lists.
const WHEEL: i64 = 2;

/// What is shown of a number that is not exact.
#[must_use]
pub(crate) fn marked(row: &Row) -> String {
    if row.is_exact { row.answer.clone() } else { ["≈ ", &row.answer].concat() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Formula,
    Answer,
}

/// A row, and where it is, from the top of all.
#[derive(Debug)]
struct Line {
    row: Row,
    answer: String,
    top: i64,
    height: i32,
    /// Where each part is, from the row's top left.
    formula_at: Rect,
    answer_at: Rect,
}

impl Line {
    fn new(row: Row) -> Self {
        let answer = marked(&row);
        let nowhere = Rect::default();
        Self { row, answer, top: 0, height: 0, formula_at: nowhere, answer_at: nowhere }
    }

    fn text(&self, part: Part) -> &str {
        match part {
            Part::Formula => &self.row.formula,
            Part::Answer => &self.row.answer,
        }
    }

    const fn place(&self, part: Part) -> Rect {
        match part {
            Part::Formula => self.formula_at,
            Part::Answer => self.answer_at,
        }
    }

    fn end(&self) -> i64 {
        self.top.saturating_add(self.height.into())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tape {
    lines: Vec<Line>,
    /// What was clicked last.
    chosen: Option<(usize, Part)>,
    position: i64,
    /// The end is to be seen after the next layout.
    is_at_end: bool,
    page: i32,
    text_height: i32,
}

impl Tape {
    pub(crate) fn set_rows(&mut self, rows: Vec<Row>) -> Response<Message> {
        self.lines = rows.into_iter().map(Line::new).collect();
        self.chosen = None;
        self.is_at_end = true;
        Response::none().layout().redraw()
    }

    pub(crate) fn rows(&self) -> impl DoubleEndedIterator<Item = &Row> {
        self.lines.iter().map(|line| &line.row)
    }

    fn length(&self) -> i64 {
        self.lines.last().map_or(0, Line::end)
    }

    /// How far down the first row is when there are too few to fill the view.
    fn lead(&self) -> i64 {
        i64::from(self.page).saturating_sub(self.length()).max(0)
    }

    /// Where the top of a row is in the view, or far outside of it.
    fn top(&self, line: &Line) -> i32 {
        let top = line.top.saturating_add(self.lead()).saturating_sub(self.scroll().position);
        i32::try_from(top).unwrap_or(if top < 0 { i32::MIN / 2 } else { i32::MAX / 2 })
    }

    /// The part of a row at a point, and where that is in the view.
    fn hit(&self, at: Point) -> Option<(usize, Part, Rect)> {
        let down = self.scroll().position.saturating_add(at.y.into()).saturating_sub(self.lead());
        let row = self.lines.partition_point(|line| line.end() <= down);
        let line = self.lines.get(row).filter(|_| down >= 0)?;
        let top = self.top(line);
        let (answer, from_top) = (line.answer_at, at.y.saturating_sub(top));
        // What lies between the two belongs to the nearer one.
        let is_answer = from_top >= answer.y()
            && (answer.y() > line.formula_at.y() || at.x >= answer.x().saturating_sub(GAP / 2));
        let part = if is_answer { Part::Answer } else { Part::Formula };
        Some((row, part, moved(line.place(part), top)))
    }

    /// Where a part of a row is in the view.
    #[cfg(test)]
    pub(crate) fn place(&self, row: usize, part: Part) -> Rect {
        let line = &self.lines[row];
        moved(line.place(part), self.top(line))
    }

    fn scrolled(&mut self, to: i64) -> Response<Message> {
        self.position = self.scroll().clamp(to);
        Response::none().redraw()
    }

    fn pressed(&mut self, at: Point, button: MouseButton, count: u8) -> Response<Message> {
        let hit = self.hit(at);
        self.chosen = hit.map(|(row, part, _)| (row, part));
        let chosen = hit.and_then(|(row, part, place)| Some((self.lines.get(row)?, part, place)));
        // The keyboard stays with the line, whatever is clicked here.
        let response = Response::none().redraw().message(Message::Focus);
        match (chosen, button) {
            (Some((line, part, _)), MouseButton::Left) if count == 2 => {
                response.message(Message::Insert(line.text(part).to_owned()))
            }
            (Some((line, _, _)), MouseButton::Right) => {
                response.message(Message::Menu(line.row.clone()))
            }
            _ => response,
        }
    }
}

fn moved(place: Rect, down: i32) -> Rect {
    Rect::new(place.x(), place.y().saturating_add(down), place.w(), place.h())
}

impl View<Message> for Tape {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        let height = text.line_height(TextStyle::Regular);
        let room = cx.size.w().saturating_sub(PADDING.saturating_mul(2)).max(0);
        let mut top = 0_i64;
        for line in &mut self.lines {
            let formula = text.width(TextStyle::Regular, &line.row.formula);
            let answer = text.width(TextStyle::Regular, &line.answer);
            let is_one = formula.saturating_add(GAP).saturating_add(answer) <= room;
            let second = if is_one { PADDING } else { PADDING.saturating_add(height) };
            let answer = answer.min(room);
            let left = PADDING.saturating_add(room).saturating_sub(answer);
            line.formula_at = Rect::new(PADDING, PADDING, formula.min(room), height);
            line.answer_at = Rect::new(left, second, answer, height);
            line.top = top;
            line.height = second.saturating_add(height).saturating_add(PADDING);
            top = line.end();
        }
        self.page = cx.size.h();
        self.text_height = height;
        Response::none()
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            length: self.length(),
            page: self.page.into(),
            position: self.position,
            step: i64::from(self.text_height.saturating_add(PADDING.saturating_mul(2))),
            ..Scroll::default()
        };
        let position = if self.is_at_end { scroll.end() } else { scroll.clamp(self.position) };
        Scroll { position, ..scroll }
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        if matches!(event, ViewEvent::ScrollTo(_) | ViewEvent::Wheel { .. } | ViewEvent::Key(..)) {
            self.position = self.scroll().position;
            self.is_at_end = false;
        }
        match event {
            ViewEvent::Pressed { at, button, count, .. } => self.pressed(at, button, count),
            ViewEvent::ScrollTo(position) => self.scrolled(position),
            ViewEvent::Wheel { amount, .. } => {
                self.scrolled(self.position.saturating_add(i64::from(amount) / WHEEL))
            }
            ViewEvent::Key(key @ (Key::PageUp | Key::PageDown), _) => {
                let page = i64::from(self.page);
                let by = if key == Key::PageUp { page.saturating_neg() } else { page };
                self.scrolled(self.position.saturating_add(by))
            }
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Cancelled
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Focus(_)
            | ViewEvent::Timer(_)
            | _ => Response::none(),
        }
    }

    fn tip_measured(&self, at: Point, text: &mut Measure<'_>) -> Option<(Rect, String)> {
        let (row, part, place) = self.hit(at)?;
        let line = self.lines.get(row)?;
        let whole = if part == Part::Answer { &line.answer } else { &line.row.formula };
        (text.width(TextStyle::Regular, whole) > place.w()).then(|| (place, whole.clone()))
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let exposed = painter.exposed();
        for (at, line) in self.lines.iter().enumerate() {
            let top = self.top(line);
            if top >= exposed.bottom() || top.saturating_add(line.height) <= exposed.y() {
                continue;
            }
            for (part, whole) in [(Part::Formula, &line.row.formula), (Part::Answer, &line.answer)]
            {
                let place = moved(line.place(part), top);
                let mut ink = cx.theme.text_on_view;
                if self.chosen == Some((at, part)) {
                    painter.fill(place, cx.theme.selected);
                    ink = cx.theme.text_on_selected;
                }
                let text = painter.measure().shorten(TextStyle::Regular, whole, place.w());
                painter.text(Point::new(place.x(), place.y()), TextStyle::Regular, &text, ink);
            }
        }
    }
}
