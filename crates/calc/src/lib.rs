//! What para-calc understands, and what it answers.
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::string_slice,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod evaluate;
pub mod history;
mod read;
mod scan;
mod tape;
pub mod window;
pub mod worker;

use std::ops::Range;

use para_number::{Error, Value, Work};

use crate::evaluate::Evaluator;
use crate::read::{Form, Node};

/// The longest formula, in bytes: some fifty lines. It bounds the length of a number that is typed, too.
pub const MOST_BYTES: usize = 4096;

/// Why a formula has no answer, in words for people, and which part of it is to blame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub message: String,
    /// In bytes. Empty where something is missing.
    pub at: Range<usize>,
    /// Whether nobody waits for it any more.
    pub is_stopped: bool,
}

impl Fault {
    pub(crate) const fn new(message: String, at: Range<usize>) -> Self {
        Self { message, at, is_stopped: false }
    }

    pub(crate) fn from_error(error: Error, at: Range<usize>) -> Self {
        Self { message: error.to_string(), at, is_stopped: error == Error::Stopped }
    }
}

/// What a formula comes to.
#[derive(Clone, Debug)]
pub struct Answer {
    /// The formula as it was understood: `sin(30)` is `sin(30°)`.
    pub formula: String,
    /// Digits that can be put into another formula.
    pub text: String,
    pub is_exact: bool,
    /// For `ans`: nothing of it is rounded.
    pub value: Value,
}

/// # Errors
/// When the formula can't be read, or has no answer.
pub fn answer(formula: &str, last: Option<&Value>, work: &mut Work) -> Result<Answer, Fault> {
    if formula.len() > MOST_BYTES {
        return Err(Fault::new("this is too long".to_owned(), 0..formula.len()));
    }
    let skipped = formula.len().saturating_sub(formula.trim_start().len());
    let moved = |mut fault: Fault| {
        let at = |place: usize| place.saturating_add(skipped).min(formula.len());
        fault.at = at(fault.at.start)..at(fault.at.end);
        fault
    };
    let tree = read::read(formula).map_err(moved)?;
    let value = Evaluator { last, work: &mut *work }.value(&tree.root).map_err(moved)?;
    let whole = tree.root.at.clone();
    let shown = value.decimal_text(work).map_err(|error| moved(Fault::from_error(error, whole)))?;
    let unit = if is_angle(&tree.root) { "°" } else { "" };
    let text = [&shown.text, unit].concat();
    Ok(Answer { formula: tree.text, text, is_exact: shown.is_exact, value })
}

/// Whether what it comes to is an angle and nothing else.
fn is_angle(node: &Node) -> bool {
    match &node.form {
        Form::Call(function, _) => function.gives_angle(),
        Form::Radians(_) | Form::Degrees(_) => true,
        Form::Group(of) => is_angle(of),
        Form::Number(_)
        | Form::Constant(_)
        | Form::Sum(_)
        | Form::Product(_)
        | Form::Negative(_)
        | Form::Power(..)
        | Form::Factorial(_)
        | Form::Percent(_) => false,
    }
}
