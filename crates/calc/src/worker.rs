//! The thread that calculates, so that the window never waits.

use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use para_number::{Value, Work};

use crate::history::{Change, History, Row};
use crate::{Answer, Fault, answer};

/// Formulas nest at most 100 deep and values 400, which takes a tenth of this. Only what is used is taken from the system.
const STACK: usize = 16 << 20;

#[derive(Clone, Debug)]
enum Ask {
    /// What the line holds while it is typed. Only the newest matters.
    Preview(u64, String),
    Enter(String),
    Change(Change),
}

/// What the thread has to say.
#[derive(Clone, Debug)]
pub enum News {
    /// To the preview with this number: what it comes to, if anything.
    Preview(u64, Option<Row>),
    /// What was entered, and its row, or what is wrong with it.
    Entered(String, Result<Row, Fault>),
    /// All rows, after anything changed.
    Rows(Vec<Row>),
    /// The history is not in its file, and why.
    Unsaved(String),
}

#[derive(Debug, Default)]
struct Queue {
    asks: VecDeque<Ask>,
    /// Of the preview that is being worked out.
    stop: Option<Arc<AtomicBool>>,
    is_over: bool,
}

#[derive(Debug, Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

/// For how long the end of the program waits for what was entered last: longer than one answer may take.
const LAST_WAIT: Duration = Duration::from_secs(5);

/// How often it looks.
const LOOK: Duration = Duration::from_millis(1);

/// What a formula of an earlier run may cost: a tenth of a second or so, as the first answer waits for it.
const REMEMBERED: u64 = 1 << 26;

/// When it is dropped, what was entered is still worked out and written, and its thread ends.
#[derive(Debug)]
pub struct Worker {
    shared: Arc<Shared>,
    thread: JoinHandle<()>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.queue().end();
        self.shared.changed.notify_one();
        // The window is gone by now. The end of the program would end the thread as well, whatever it does.
        let start = Instant::now();
        while !self.thread.is_finished() && start.elapsed() < LAST_WAIT {
            thread::sleep(LOOK);
        }
    }
}

impl Queue {
    fn forget_previews(&mut self) {
        self.asks.retain(|ask| !matches!(ask, Ask::Preview(..)));
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Relaxed);
        }
    }

    fn end(&mut self) {
        self.forget_previews();
        self.is_over = true;
    }
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        // Nothing that holds it can fail half way.
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next thing to do, and what stops it. What was entered is still done when the window is gone: it belongs into the history.
    fn next(&self) -> Option<(Ask, Arc<AtomicBool>)> {
        let mut queue = self.queue();
        loop {
            if let Some(ask) = queue.asks.pop_front() {
                let stop = Arc::default();
                queue.stop = matches!(ask, Ask::Preview(..)).then(|| Arc::clone(&stop));
                return Some((ask, stop));
            }
            if queue.is_over {
                return None;
            }
            queue = self.changed.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Worker {
    /// `tell` is called on the thread.
    ///
    /// # Errors
    /// When the system gives no thread.
    pub fn start(history: History, tell: impl Fn(News) + Send + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let ours = Arc::clone(&shared);
        let builder = thread::Builder::new().name("calculator".to_owned()).stack_size(STACK);
        let thread = builder.spawn(move || Calculator { history, last: None, tell }.run(&ours))?;
        Ok(Self { shared, thread })
    }

    /// Asks what a line comes to that is still typed, in place of the one before.
    pub fn preview(&self, number: u64, formula: String) {
        self.ask(Ask::Preview(number, formula));
    }

    pub fn enter(&self, formula: String) {
        self.ask(Ask::Enter(formula));
    }

    pub fn change(&self, change: Change) {
        self.ask(Ask::Change(change));
    }

    fn ask(&self, ask: Ask) {
        let mut queue = self.shared.queue();
        queue.forget_previews();
        queue.asks.push_back(ask);
        drop(queue);
        self.shared.changed.notify_one();
    }
}

struct Calculator<T> {
    history: History,
    last: Option<Value>,
    tell: T,
}

impl<T: Fn(News)> Calculator<T> {
    fn run(mut self, shared: &Shared) {
        (self.tell)(News::Rows(self.history.rows().to_vec()));
        self.last = self.history.rows().last().and_then(remembered);
        while let Some((ask, stop)) = shared.next() {
            match ask {
                Ask::Preview(number, formula) => {
                    let row = match answered(
                        &formula,
                        self.last.as_ref(),
                        Work::default().stopped_by(stop),
                    ) {
                        Ok(answer) => Some(row(&answer)),
                        Err(fault) if fault.is_stopped => continue,
                        Err(_) => None,
                    };
                    (self.tell)(News::Preview(number, row));
                }
                Ask::Enter(formula) => {
                    let result = answered(&formula, self.last.as_ref(), Work::default());
                    let result = result.map(|answer| {
                        let row = row(&answer);
                        self.last = Some(answer.value);
                        row
                    });
                    (self.tell)(News::Entered(formula, result.clone()));
                    if let Ok(row) = result {
                        self.change(&Change::Add(row));
                    }
                }
                Ask::Change(change) => {
                    if change == Change::Clear {
                        self.last = None;
                    }
                    self.change(&change);
                }
            }
        }
    }

    fn change(&mut self, change: &Change) {
        let result = self.history.change(change);
        (self.tell)(News::Rows(self.history.rows().to_vec()));
        if let Err(error) = result {
            (self.tell)(News::Unsaved(error.to_string()));
        }
    }
}

fn row(answer: &Answer) -> Row {
    Row { formula: answer.formula.clone(), answer: answer.text.clone(), is_exact: answer.is_exact }
}

/// What a row of an earlier run came to: worked out again, unless that gives something else, as with `ans` in it. Then it is what was
/// shown.
fn remembered(row: &Row) -> Option<Value> {
    let again = answered(&row.formula, None, Work::new(REMEMBERED)).ok();
    let same = again.filter(|answer| answer.text == row.answer);
    same.or_else(|| answered(&row.answer, None, Work::new(REMEMBERED)).ok())
        .map(|answer| answer.value)
}

/// A fault of ours ends one answer, and not the calculator.
fn answered(formula: &str, last: Option<&Value>, mut work: Work) -> Result<Answer, Fault> {
    catch_unwind(AssertUnwindSafe(|| answer(formula, last, &mut work))).unwrap_or_else(|_| {
        Err(Fault::new("para-calc failed at this: that is a bug in it".to_owned(), 0..0))
    })
}
