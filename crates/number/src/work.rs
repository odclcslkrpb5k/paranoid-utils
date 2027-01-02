//! What an answer may cost, and why there may be none.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::bounds::Interval;

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    DivisionByZero,
    /// Nothing tells whether what is divided by is zero.
    PerhapsZero,
    /// Of a negative number there is no such root or logarithm, or there is no logarithm of zero.
    Undefined(&'static str),
    /// A number is at the edge of what is defined, and no number of digits tells on which side.
    Undecided,
    TooLarge,
    /// So close to zero that no exponent holds it.
    TooSmall,
    /// It would take too long.
    TooMuchWork,
    /// Somebody wanted no answer any more.
    Stopped,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::DivisionByZero => "this divides by zero",
            Self::PerhapsZero => {
                "this divides by something that is zero, or too close to it to tell"
            }
            Self::Undefined(why) => why,
            Self::Undecided => "this is too close to a limit to tell on which side it is",
            Self::TooLarge => "this is too large to work out",
            Self::TooSmall => "this is too close to zero to work out",
            Self::TooMuchWork => "this would take too long to work out",
            Self::Stopped => "stopped",
        })
    }
}

impl std::error::Error for Error {}

/// What is left to spend on an answer. One unit is about one multiplication of two 32-bit numbers, a nanosecond or two.
#[derive(Clone, Debug)]
pub struct Work {
    left: u64,
    stop: Arc<AtomicBool>,
    /// What many steps need, with the bits it was worked out to.
    pub(crate) pi: Option<(u64, Interval)>,
    pub(crate) log_of_2: Option<(u64, Interval)>,
}

/// What a step costs beside its multiplications: memory is asked for and given back some times, whatever the length.
pub(crate) const STEP: u64 = 128;

/// Dividing 64 bits by 32 takes the processor as long as so many multiplications.
pub(crate) const DIVISION: u64 = 6;

/// Some two seconds: nobody waits longer for a calculator, and every ordinary formula takes a thousandth of it.
const USUAL: u64 = 1 << 30;

impl Default for Work {
    fn default() -> Self {
        Self::new(USUAL)
    }
}

impl Work {
    #[must_use]
    pub fn new(units: u64) -> Self {
        Self { left: units, stop: Arc::default(), pi: None, log_of_2: None }
    }

    /// The same, which ends early once `stop` is true.
    #[must_use]
    pub fn stopped_by(mut self, stop: Arc<AtomicBool>) -> Self {
        self.stop = stop;
        self
    }

    /// # Errors
    /// When nothing is left, or nobody wants the answer.
    pub(crate) fn spend(&mut self, units: u64) -> Result<(), Error> {
        self.left = self.left.checked_sub(units).ok_or(Error::TooMuchWork)?;
        if self.stop.load(Ordering::Relaxed) { Err(Error::Stopped) } else { Ok(()) }
    }
}
