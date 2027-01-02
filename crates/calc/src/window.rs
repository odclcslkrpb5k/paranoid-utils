//! The window: the history, the line below it, and what that comes to.

use paranoid_ui::{
    App, Entry, Id, Key, Label, Menu, MenuItem, Modifiers, Offer, Program, Size, Ui, UiError,
    Window, WindowId,
};

use crate::history::{Change, Row};
use crate::tape::{Tape, marked};
use crate::worker::{News, Worker};
use crate::{Fault, MOST_BYTES};

/// The first size, in pixels: a formula and its answer side by side, and a dozen rows.
const FIRST_SIZE: Size = Size::new(420, 360);

/// The least of the history that is shown: three rows, and a short formula beside its answer.
const LEAST_TAPE: Size = Size::new(200, 80);

/// The least width of what stands below the line. A longer text is cut, and whole in its tip.
const LEAST_NOTE: u16 = 200;

/// Of the line, in bytes. Longer than a formula may be, so that one that is too long is told, and not cut and worked out.
const MOST_LINE: usize = MOST_BYTES * 4;

/// Everything that can happen.
#[derive(Clone, Debug)]
pub enum Message {
    Typed,
    Enter,
    /// The keyboard goes back to the line.
    Focus,
    /// Puts a text into the line.
    Insert(String),
    /// Asks what to do with a row.
    Menu(Row),
    Copy(String),
    Change(Change),
    /// An earlier formula, or a later one.
    Recall {
        is_earlier: bool,
    },
    /// Empties the line.
    Escape,
    News(News),
}

/// What stands below the line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Note {
    text: String,
    is_fault: bool,
}

#[derive(Debug)]
pub struct Calculator {
    worker: Worker,
    window: WindowId,
    tape: Id<Tape>,
    line: Id<Entry<Message>>,
    answer: Id<Label>,
    fault: Id<Label>,
    note: Note,
    /// Of the newest preview that was asked for: what comes to an older one is no longer wanted.
    number: u64,
    /// How many formulas back the line shows, and what was typed before.
    back: usize,
    draft: String,
}

/// Which key means what, where the line has no use for it.
fn key(key: Key, held: Modifiers) -> Option<Message> {
    if held != Modifiers::default() {
        return None;
    }
    let known = [
        (Key::Up, Message::Recall { is_earlier: true }),
        (Key::Down, Message::Recall { is_earlier: false }),
        (Key::Escape, Message::Escape),
    ];
    known.into_iter().find(|(own, _)| *own == key).map(|(_, message)| message)
}

impl Calculator {
    /// Opens the window. What the worker tells has to come back as `Message::News`.
    ///
    /// # Errors
    /// When the window can't be made.
    pub fn open(program: &mut Program<Message>, worker: Worker) -> Result<Self, UiError> {
        let window = Window::new("para-calc").size(FIRST_SIZE);
        let opened = program.open(window, |ui| {
            let root = ui.root();
            let tape = ui.add_view(root, Tape::default(), LEAST_TAPE)?;
            let line = Entry::new().max_bytes(MOST_LINE).hint("2 * (3 + 4)");
            let line = line.on_change(|_| Message::Typed).on_submit(Message::Enter);
            let line = ui.add(root, line)?;
            let answer = ui.add(root, Label::default().dim().shortened(LEAST_NOTE))?;
            let fault = ui.add(root, Label::default().shortened(LEAST_NOTE))?;
            ui.set_visible(fault, false)?;
            ui.on_key(key);
            ui.focus(line)?;
            Ok((tape, line, answer, fault))
        })?;
        let (window, (tape, line, answer, fault)) = opened.ok_or(UiError::Gone)?;
        let (note, number, back, draft) = (Note::default(), 0, 0, String::new());
        Ok(Self { worker, window, tape, line, answer, fault, note, number, back, draft })
    }

    fn show_answer(&mut self, ui: &mut Ui<Message>, text: &str) -> Result<(), UiError> {
        self.show(ui, Note { text: text.to_owned(), is_fault: false })
    }

    fn show_fault(&mut self, ui: &mut Ui<Message>, text: &str) -> Result<(), UiError> {
        self.show(ui, Note { text: text.to_owned(), is_fault: true })
    }

    fn show(&mut self, ui: &mut Ui<Message>, note: Note) -> Result<(), UiError> {
        let (shown, hidden) =
            if note.is_fault { (self.fault, self.answer) } else { (self.answer, self.fault) };
        ui.set_text(shown, &note.text)?;
        ui.set_visible(hidden, false)?;
        ui.set_visible(shown, true)?;
        self.note = note;
        Ok(())
    }

    /// Shows a text in the line, as if it had been typed.
    fn put(&mut self, ui: &mut Ui<Message>, text: &str) -> Result<(), UiError> {
        ui.set_text(self.line, text)?;
        self.look(ui)
    }

    /// Asks what the line comes to.
    fn look(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        self.number = self.number.wrapping_add(1);
        let text = ui.get(self.line)?.text().to_owned();
        if text.trim().is_empty() {
            return self.show_answer(ui, "");
        }
        // Until then the answer before stays, so that nothing flickers.
        self.worker.preview(self.number, text);
        Ok(())
    }

    fn enter(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        let text = ui.get(self.line)?.text().to_owned();
        if text.trim().is_empty() {
            return Ok(());
        }
        self.back = 0;
        self.number = self.number.wrapping_add(1);
        // At once, so that what is typed next is not put behind it. If it is wrong, it comes back.
        ui.set_text(self.line, "")?;
        self.show_answer(ui, "")?;
        self.worker.enter(text);
        Ok(())
    }

    fn refused(&mut self, ui: &mut Ui<Message>, text: &str, fault: &Fault) -> Result<(), UiError> {
        if ui.get(self.line)?.text().is_empty() {
            ui.set_text(self.line, text)?;
            ui.select(self.line, fault.at.clone())?;
            return self.show_fault(ui, &fault.message);
        }
        self.show_fault(ui, &[text, ": ", &fault.message].concat())
    }

    fn recall(&mut self, ui: &mut Ui<Message>, is_earlier: bool) -> Result<(), UiError> {
        let back =
            if is_earlier { self.back.saturating_add(1) } else { self.back.saturating_sub(1) };
        if back == self.back {
            return Ok(());
        }
        if self.back == 0 {
            ui.get(self.line)?.text().clone_into(&mut self.draft);
        }
        let text = match back.checked_sub(1) {
            None => std::mem::take(&mut self.draft),
            Some(skipped) => {
                let Some(row) = ui.view(self.tape)?.rows().rev().nth(skipped) else {
                    return Ok(());
                };
                row.formula.clone()
            }
        };
        self.back = back;
        self.put(ui, &text)
    }

    fn insert(&mut self, ui: &mut Ui<Message>, text: &str) -> Result<(), UiError> {
        self.back = 0;
        // The toolkit can't put it in at the caret yet: asked for, 2027-01-02.
        let whole = [ui.get(self.line)?.text(), text].concat();
        self.put(ui, &whole)
    }

    fn menu(row: Row) -> Menu<Message> {
        Menu::new()
            .item(MenuItem::new("Copy formula", Message::Copy(row.formula.clone())))
            .item(MenuItem::new("Copy answer", Message::Copy(row.answer.clone())))
            .separator()
            .item(MenuItem::new("Remove", Message::Change(Change::Remove(row))))
            .item(MenuItem::new("Clear history", Message::Change(Change::Clear)))
    }

    fn news(&mut self, ui: &mut Ui<Message>, news: News) -> Result<(), UiError> {
        match news {
            News::Preview(number, row) if number == self.number => {
                let text = row.map_or_else(String::new, |row| {
                    if row.is_exact { ["= ", &row.answer].concat() } else { marked(&row) }
                });
                self.show_answer(ui, &text)
            }
            // Of what the line held before; and a row that comes again with all the others.
            News::Preview(..) | News::Entered(_, Ok(_)) => Ok(()),
            News::Entered(text, Err(fault)) => self.refused(ui, &text, &fault),
            News::Rows(rows) => ui.update_view(self.tape, |tape| tape.set_rows(rows)),
            News::Unsaved(why) => {
                self.show_fault(ui, &["The history was not saved: ", &why].concat())
            }
        }
    }
}

impl App for Calculator {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        // It may have closed by the time an answer comes.
        let Some(ui) = program.window(self.window) else { return Ok(()) };
        match message {
            Message::Typed => {
                self.back = 0;
                self.look(ui)
            }
            Message::Enter => self.enter(ui),
            Message::Focus => ui.focus(self.line),
            Message::Insert(text) => self.insert(ui, &text),
            Message::Menu(row) => {
                ui.open_menu(Self::menu(row));
                Ok(())
            }
            Message::Copy(text) => {
                ui.copy(Offer::new().text(text));
                Ok(())
            }
            Message::Change(change) => {
                self.back = 0;
                self.worker.change(change);
                // The preview that was asked for is dropped, and `ans` may be gone.
                self.look(ui)
            }
            Message::Recall { is_earlier } => self.recall(ui, is_earlier),
            Message::Escape => {
                self.back = 0;
                self.put(ui, "")
            }
            Message::News(news) => self.news(ui, news),
        }
    }
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "helpers of tests, whose failure is the test's")]
mod tests {
    use std::time::{Duration, Instant};

    use paranoid_ui::theme::CLASSIC;
    use paranoid_ui::{
        ClipboardAsk, Event, FontFiles, Fonts, MouseButton, Order, Point, Rect, TextSize,
    };

    use super::*;
    use crate::history::History;
    use crate::tape::Part;

    const FONT: &[u8] = include_bytes!("../../convert/tests/fixtures/fonts/para-test.ttf");

    /// Longer than any answer takes, on a machine that does much else.
    const PATIENCE: Duration = Duration::from_secs(30);

    const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };

    /// The calculator without a display.
    struct Desk {
        program: Program<Message>,
        calculator: Calculator,
        /// In milliseconds. Presses are a second apart, unless they are one double click.
        clock: u32,
    }

    impl Desk {
        fn new() -> Self {
            let files = FontFiles { regular: FONT, bold: FONT, italic: FONT, bold_italic: FONT };
            let fonts = Fonts::from_files(files, TextSize::pixels(13)).unwrap();
            let mut program = Program::new(fonts, CLASSIC).unwrap();
            let proxy = program.proxy();
            let tell = move |news| drop(proxy.send(Message::News(news)));
            let worker = Worker::start(History::open(None), tell).unwrap();
            let calculator = Calculator::open(&mut program, worker).unwrap();
            let mut desk = Self { program, calculator, clock: 0 };
            desk.event(Event::Resized(FIRST_SIZE));
            desk.event(Event::Active(true));
            desk
        }

        fn event(&mut self, event: Event) {
            let window = self.calculator.window;
            self.program.event(&mut self.calculator, window, event, None).unwrap();
            self.program.settle(&mut self.calculator, None).unwrap();
            self.ui().layout(FIRST_SIZE);
        }

        fn ui(&mut self) -> &mut Ui<Message> {
            self.program.window(self.calculator.window).unwrap()
        }

        fn press(&mut self, key: Key) {
            self.event(Event::Key(key, PLAIN));
        }

        fn type_in(&mut self, text: &str) {
            for c in text.chars() {
                self.press(Key::Char(c));
            }
        }

        fn line(&mut self) -> String {
            let line = self.calculator.line;
            self.ui().get(line).unwrap().text().to_owned()
        }

        /// What stands below the line, and whether it is what went wrong.
        fn note(&self) -> (String, bool) {
            let note = self.calculator.note.clone();
            (note.text, note.is_fault)
        }

        fn rows(&mut self) -> Vec<(String, String)> {
            let tape = self.calculator.tape;
            let rows = self.ui().view(tape).unwrap().rows();
            rows.map(|row| (row.formula.clone(), marked(row))).collect()
        }

        /// Takes what the worker says until that is so.
        fn until(&mut self, is_so: impl Fn(&mut Self) -> bool) {
            let end = Instant::now() + PATIENCE;
            while !is_so(self) {
                assert!(
                    Instant::now() < end,
                    "{:?} {:?} {:?}",
                    self.line(),
                    self.note(),
                    self.rows()
                );
                std::thread::sleep(Duration::from_millis(1));
                self.program.take_inbox(&mut self.calculator).unwrap();
                self.program.settle(&mut self.calculator, None).unwrap();
                self.ui().layout(FIRST_SIZE);
            }
        }

        /// Types a formula and waits for its row.
        fn enter(&mut self, text: &str) {
            let count = self.rows().len() + 1;
            self.type_in(text);
            self.press(Key::Enter);
            self.until(|desk| desk.rows().len() == count);
        }

        /// Where a part of a row is in the window.
        fn place(&mut self, row: usize, part: Part) -> Rect {
            let tape = self.calculator.tape;
            let ui = self.ui();
            let inside = ui.rect(tape).unwrap();
            ui.view(tape).unwrap().place(row, part).moved(inside.x(), inside.y())
        }

        fn click(&mut self, at: Rect, button: MouseButton, times: u32) {
            let at = Point::new(at.x() + at.w() / 2, at.y() + at.h() / 2);
            self.clock += 1000;
            for _ in 0..times {
                self.clock += 50;
                self.event(Event::Pressed(at, button, PLAIN, self.clock));
                self.event(Event::Released(at, button));
            }
        }
    }

    fn pair(formula: &str, answer: &str) -> (String, String) {
        (formula.to_owned(), answer.to_owned())
    }

    #[test]
    fn the_answer_shows_while_typing_and_a_half_formula_is_no_mistake() {
        let mut desk = Desk::new();
        desk.type_in("1/3");
        desk.until(|desk| desk.note().0 == "≈ 0.33333333333333333333");
        desk.type_in("+");
        desk.until(|desk| desk.note().0.is_empty());
        assert!(!desk.note().1);
        desk.type_in("2/3");
        desk.until(|desk| desk.note().0 == "= 1");
        desk.press(Key::Escape);
        assert_eq!((desk.line(), desk.note()), (String::new(), (String::new(), false)));
    }

    #[test]
    fn enter_moves_the_formula_into_the_history() {
        let mut desk = Desk::new();
        desk.press(Key::Enter);
        desk.enter("sin(30)");
        assert_eq!(desk.line(), "");
        desk.enter("sqrt(2)");
        let rows = [pair("sin(30°)", "0.5"), pair("sqrt(2)", "≈ 1.4142135623730950488")];
        assert_eq!(desk.rows(), rows);
    }

    #[test]
    fn a_mistake_comes_back_with_its_place_selected() {
        let mut desk = Desk::new();
        desk.type_in("1 + 2/0");
        desk.press(Key::Enter);
        desk.until(|desk| desk.note().1);
        assert_eq!((desk.line(), desk.rows()), ("1 + 2/0".to_owned(), Vec::new()));
        // What is typed now replaces the zero.
        desk.type_in("4");
        assert_eq!(desk.line(), "1 + 2/4");
        desk.until(|desk| desk.note() == ("= 1.5".to_owned(), false));
    }

    #[test]
    fn what_is_typed_meanwhile_is_not_overwritten() {
        let mut desk = Desk::new();
        desk.type_in("1/0");
        desk.press(Key::Enter);
        desk.type_in("7");
        desk.until(|desk| desk.note().0 == "1/0: this divides by zero" || desk.note().0 == "= 7");
        assert_eq!(desk.line(), "7");
    }

    #[test]
    fn a_double_click_puts_either_text_into_the_line() {
        let mut desk = Desk::new();
        desk.enter("2^0.5");
        desk.enter("200+10%");
        desk.type_in("3*");
        let place = desk.place(1, Part::Answer);
        desk.click(place, MouseButton::Left, 1);
        assert_eq!(desk.line(), "3*", "one click is none");
        desk.click(place, MouseButton::Left, 2);
        assert_eq!(desk.line(), "3*220");
        desk.until(|desk| desk.note().0 == "= 660");
        // The keyboard is still with the line.
        desk.press(Key::Escape);
        let place = desk.place(0, Part::Formula);
        desk.click(place, MouseButton::Left, 2);
        desk.type_in("*2");
        assert_eq!(desk.line(), "2^0.5*2");
        // The digits without the sign that they are rounded.
        desk.press(Key::Escape);
        let place = desk.place(0, Part::Answer);
        desk.click(place, MouseButton::Left, 2);
        assert_eq!(desk.line(), "1.4142135623730950488");
    }

    #[test]
    fn what_is_too_long_is_told_and_not_cut() {
        let mut desk = Desk::new();
        let long = ["1", &"+1000".repeat(1000)].concat();
        desk.calculator.update(&mut desk.program, None, Message::Insert(long.clone())).unwrap();
        desk.press(Key::Enter);
        desk.until(|desk| desk.note().1);
        assert_eq!((desk.note().0.as_str(), desk.line()), ("this is too long", long));
    }

    #[test]
    fn a_change_of_the_history_is_seen_in_what_is_typed() {
        let mut desk = Desk::new();
        desk.enter("7");
        desk.type_in("ans+1");
        desk.until(|desk| desk.note().0 == "= 8");
        desk.calculator.update(&mut desk.program, None, Message::Change(Change::Clear)).unwrap();
        desk.until(|desk| desk.rows().is_empty() && desk.note().0.is_empty());
    }

    #[test]
    fn up_and_down_go_through_earlier_formulas() {
        let mut desk = Desk::new();
        desk.enter("1+1");
        desk.enter("2+2");
        desk.type_in("5");
        let seen: Vec<String> = [Key::Up, Key::Up, Key::Up, Key::Down, Key::Down, Key::Down]
            .map(|key| {
                desk.press(key);
                desk.line()
            })
            .into();
        assert_eq!(seen, ["2+2", "1+1", "1+1", "2+2", "5", "5"]);
    }

    #[test]
    fn the_menu_copies_and_removes() {
        let mut desk = Desk::new();
        desk.enter("1/3");
        desk.enter("2+2");
        let place = desk.place(0, Part::Formula);
        desk.click(place, MouseButton::Right, 1);
        let menu = desk.ui().popups().first().map(|popup| popup.id);
        assert!(menu.is_some());
        drop(desk.program.take_orders());
        // The second item.
        desk.press(Key::Down);
        desk.press(Key::Down);
        desk.press(Key::Enter);
        let orders = desk.program.take_orders();
        let is_offer =
            |order: &&Order| matches!(order, Order::Clipboard(_, ClipboardAsk::Offer(..)));
        assert_eq!(orders.iter().filter(is_offer).count(), 1);
        for (key, left) in [(3, vec![pair("2+2", "4")]), (4, Vec::new())] {
            let place = desk.place(0, Part::Formula);
            desk.click(place, MouseButton::Right, 1);
            for _ in 0..key {
                desk.press(Key::Down);
            }
            desk.press(Key::Enter);
            desk.until(|desk| desk.rows() == left);
        }
    }

    #[test]
    fn a_long_formula_has_its_answer_below() {
        let mut desk = Desk::new();
        desk.enter("1+1");
        desk.enter(&["1", &"+1".repeat(60)].concat());
        let (short, its_answer) = (desk.place(0, Part::Formula), desk.place(0, Part::Answer));
        assert_eq!(short.y(), its_answer.y());
        let (long, its_answer) = (desk.place(1, Part::Formula), desk.place(1, Part::Answer));
        assert!(long.bottom() <= its_answer.y());
        assert!(long.right() <= FIRST_SIZE.w() && its_answer.right() <= FIRST_SIZE.w());
    }

    #[test]
    fn the_newest_row_is_in_sight_and_the_wheel_shows_the_others() {
        let mut desk = Desk::new();
        for n in 0..40 {
            desk.enter(&n.to_string());
        }
        let tape = desk.calculator.tape;
        let inside = desk.ui().rect(tape).unwrap();
        let is_seen = |place: Rect| place.y() >= inside.y() && place.bottom() <= inside.bottom();
        let (first, last) = (desk.place(0, Part::Answer), desk.place(39, Part::Answer));
        assert!(!is_seen(first) && is_seen(last));
        let middle = Point::new(inside.x() + 20, inside.y() + 20);
        desk.event(Event::Wheel(middle, -120 * 100, PLAIN));
        let (first, last) = (desk.place(0, Part::Answer), desk.place(39, Part::Answer));
        assert!(is_seen(first) && !is_seen(last));
    }
}
