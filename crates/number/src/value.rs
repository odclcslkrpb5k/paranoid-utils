//! What a formula comes to: a fraction or a fraction of pi where that can be, and else how to work it out to any number of digits.

use std::cmp::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use crate::bounds::{Float, Interval, Scale};
use crate::natural::Natural;
use crate::ratio::{Integer, Ratio};
use crate::work::{DIVISION, Error, STEP, Work};

/// The longest whole numbers in a fraction, in bits: 19,700 digits. What gets longer goes on as bounds, which cost no more however long
/// it is. Lowest terms take a few hundredths of a second at this length, and four times that at twice the length.
const MOST_EXACT: u64 = 1 << 16;

/// Bits for the first try: twice what 20 digits need, as most formulas lose few.
const FIRST: u64 = 128;

/// Bits for the last: 1,200 digits. What they do not settle is most likely equal.
pub(crate) const LAST: u64 = 4096;

/// Bits for what is settled, below: 600 digits, half of `LAST`, as all steps are worked out at once there.
const SETTLED: u64 = 2048;

/// How many steps a value remembers. A longer history, as of `ans` used again and again, is worked out once to `SETTLED` bits, and goes
/// on from there. It bounds the time for an answer, and how deep the calls go.
const MOST_STEPS: u32 = 400;

/// Roots up to this degree are looked for among the fractions, so that `8^(1/3)` is 2.
const MOST_DEGREE: u32 = 64;

/// The largest number whose factorial is worked out: it has 5.5 million digits, and takes some tenths of a second.
const MOST_FACTORIAL: u64 = 1_000_000;
/// Up to here it fits `MOST_EXACT`.
const MOST_EXACT_FACTORIAL: u64 = 5_900;

/// Degrees, by definition; radians have pi for it.
const HALF_TURN: i64 = 180;
/// After so many degrees every angle comes again.
const FULL_TURN: i64 = 360;

pub(crate) const OUTSIDE: &str = "only numbers from -1 to 1 have an inverse sine or cosine";
const NO_LOGARITHM: &str = "only numbers above zero have a logarithm";
const NO_ROOT: &str = "a negative number has no square root";
const NO_POWER: &str =
    "a negative number has no power with a fraction; cbrt takes the third root of one";
const NO_TANGENT: &str = "the tangent of a right angle is not defined";
const NO_FACTORIAL: &str = "only whole numbers from zero up have a factorial";

/// A number. Cloning is cheap.
#[derive(Clone, Debug)]
pub struct Value(Form);

#[derive(Clone, Debug)]
enum Form {
    Ratio(Arc<Ratio>),
    /// So many times pi. Not zero.
    Pi(Arc<Ratio>),
    Real(Arc<Node>),
}

#[derive(Debug)]
struct Node {
    step: Step,
    /// It and all it is made from, each as often as it is used.
    steps: u32,
    /// The closest bounds so far, and with how many bits: a step that is used twice, or asked again, is worked out once.
    known: Mutex<Option<(u64, Interval)>>,
}

#[derive(Debug)]
enum Step {
    Add(Value, Value),
    Multiply(Value, Value),
    Divide(Value, Value),
    /// A fraction above zero to the power of a fraction.
    Root(Arc<Ratio>, Arc<Ratio>),
    WholePower(Value, u64),
    Exp(Value),
    Log(Value),
    SquareRoot(Value),
    CubeRoot(Value),
    /// Of radians, as the inverse ones give.
    Sine(Value),
    Cosine(Value),
    Tangent(Value),
    ArcSine(Value),
    ArcTangent(Value),
    Size(Value),
    Least(Value, Value),
    Most(Value, Value),
    Factorial(u32),
    Settled(Interval),
}

impl Step {
    fn parts(&self) -> [Option<&Value>; 2] {
        match self {
            Self::Add(a, b)
            | Self::Multiply(a, b)
            | Self::Divide(a, b)
            | Self::Least(a, b)
            | Self::Most(a, b) => [Some(a), Some(b)],
            Self::WholePower(of, _)
            | Self::Exp(of)
            | Self::Log(of)
            | Self::SquareRoot(of)
            | Self::CubeRoot(of)
            | Self::Sine(of)
            | Self::Cosine(of)
            | Self::Tangent(of)
            | Self::ArcSine(of)
            | Self::ArcTangent(of)
            | Self::Size(of) => [Some(of), None],
            Self::Root(..) | Self::Factorial(_) | Self::Settled(_) => [None, None],
        }
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::exact(Ratio::from(value))
    }
}

/// Whether `error` says only that more digits, or none, would tell.
const fn is_open(error: Error) -> bool {
    matches!(error, Error::Undecided | Error::PerhapsZero)
}

impl Value {
    fn exact(ratio: Ratio) -> Self {
        Self(Form::Ratio(Arc::new(ratio)))
    }

    fn of_pi(ratio: Ratio) -> Self {
        if ratio.is_zero() { Self::exact(ratio) } else { Self(Form::Pi(Arc::new(ratio))) }
    }

    fn real(step: Step, work: &mut Work) -> Result<Self, Error> {
        let steps = step
            .parts()
            .into_iter()
            .flatten()
            .fold(1_u32, |sum, part| sum.saturating_add(part.steps()));
        // Those that are not defined everywhere, or grow beyond every limit: told here, where it is known which step it was, and
        // before 0 times it, or its power of 0, hides it.
        let is_partial =
            matches!(step, Step::Divide(..) | Step::Tangent(_) | Step::ArcSine(_) | Step::Exp(_));
        let node = Node { step, steps, known: Mutex::default() };
        if steps <= MOST_STEPS {
            let value = Self(Form::Real(Arc::new(node)));
            if is_partial {
                value.settled(work, |_, _| Ok(Some(())))?;
            }
            return Ok(value);
        }
        let bounds = Scale { precision: SETTLED, work }.node(&node)?;
        let node = Node { step: Step::Settled(bounds), steps: 1, known: Mutex::default() };
        Ok(Self(Form::Real(Arc::new(node))))
    }

    fn steps(&self) -> u32 {
        if let Form::Real(node) = &self.0 { node.steps } else { 1 }
    }

    #[must_use]
    pub fn pi() -> Self {
        Self::of_pi(Ratio::from(1))
    }

    /// The base of the natural logarithm.
    ///
    /// # Errors
    /// None, in practice.
    pub fn e(work: &mut Work) -> Result<Self, Error> {
        Self::real(Step::Exp(Self::from(1)), work)
    }

    /// From digits of `base`, 2 to 36. Anything else among them is left out.
    #[must_use]
    pub fn whole(digits: &str, base: u32) -> Self {
        Self::exact(Ratio::from(Integer::new(false, Natural::from_digits(digits, base))))
    }

    /// From a decimal number in three parts: `12.5e-3` is `12`, `5` and -3.
    ///
    /// # Errors
    /// When it is too large or too small.
    pub fn decimal(
        whole: &str,
        fraction: &str,
        exponent: i64,
        work: &mut Work,
    ) -> Result<Self, Error> {
        let digits = Self::whole(&[whole, fraction].concat(), 10);
        let places = i64::try_from(fraction.len()).unwrap_or(i64::MAX);
        let power = Self::from(10).power(&Self::from(exponent.saturating_sub(places)), work)?;
        digits.times(&power, work)
    }

    pub(crate) fn ratio(&self) -> Option<&Ratio> {
        if let Form::Ratio(ratio) = &self.0 { Some(ratio) } else { None }
    }

    /// A result as a fraction, if it is short enough.
    fn if_short(ratio: Result<Ratio, Error>) -> Result<Option<Ratio>, Error> {
        match ratio {
            Ok(ratio) if ratio.bits() <= MOST_EXACT => Ok(Some(ratio)),
            Ok(_) | Err(Error::TooLarge) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// # Errors
    /// When it is too much work.
    pub fn negated(&self, work: &mut Work) -> Result<Self, Error> {
        Ok(match &self.0 {
            Form::Ratio(ratio) => Self::exact(ratio.negated()),
            Form::Pi(ratio) => Self::of_pi(ratio.negated()),
            Form::Real(_) => Self::real(Step::Multiply(Self::from(-1), self.clone()), work)?,
        })
    }

    /// # Errors
    /// When it is too much work, as everywhere here.
    pub fn plus(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        match (&self.0, &other.0) {
            (Form::Ratio(zero), _) if zero.is_zero() => return Ok(other.clone()),
            (_, Form::Ratio(zero)) if zero.is_zero() => return Ok(self.clone()),
            (Form::Ratio(a), Form::Ratio(b)) => {
                if let Some(sum) = Self::if_short(a.plus(b, work))? {
                    return Ok(Self::exact(sum));
                }
            }
            (Form::Pi(a), Form::Pi(b)) => {
                if let Some(sum) = Self::if_short(a.plus(b, work))? {
                    return Ok(Self::of_pi(sum));
                }
            }
            (Form::Ratio(_) | Form::Pi(_) | Form::Real(_), _) => {}
        }
        Self::real(Step::Add(self.clone(), other.clone()), work)
    }

    /// # Errors
    /// When it is too much work.
    pub fn minus(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let other = other.negated(work)?;
        self.plus(&other, work)
    }

    /// # Errors
    /// When it is too much work.
    pub fn times(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        match (&self.0, &other.0) {
            (Form::Ratio(a), Form::Ratio(b)) => {
                if let Some(product) = Self::if_short(a.times(b, work))? {
                    return Ok(Self::exact(product));
                }
            }
            (Form::Ratio(a), _) if a.is_zero() => return Ok(self.clone()),
            (_, Form::Ratio(b)) if b.is_zero() => return Ok(other.clone()),
            (Form::Ratio(one), _) if **one == Ratio::from(1) => return Ok(other.clone()),
            (_, Form::Ratio(one)) if **one == Ratio::from(1) => return Ok(self.clone()),
            (Form::Ratio(a), Form::Pi(b)) | (Form::Pi(a), Form::Ratio(b)) => {
                if let Some(product) = Self::if_short(a.times(b, work))? {
                    return Ok(Self::of_pi(product));
                }
            }
            (Form::Real(a), Form::Real(b)) => {
                // Roots of one number: the root of 2 times itself is 2.
                if let (Step::Root(base, one), Step::Root(other, two)) = (&a.step, &b.step)
                    && base == other
                {
                    let exponent = Self::exact(one.plus(two, work)?);
                    return Self(Form::Ratio(Arc::clone(base))).power(&exponent, work);
                }
            }
            (Form::Ratio(_) | Form::Pi(_) | Form::Real(_), _) => {}
        }
        Self::real(Step::Multiply(self.clone(), other.clone()), work)
    }

    /// # Errors
    /// When it divides by zero, or it is too much work.
    pub fn divided_by(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        match (&self.0, &other.0) {
            (_, Form::Ratio(b)) => return self.times(&Self::exact(b.inverse()?), work),
            (Form::Pi(a), Form::Pi(b)) => {
                if let Some(quotient) = Self::if_short(a.times(&b.inverse()?, work))? {
                    return Ok(Self::exact(quotient));
                }
            }
            (Form::Ratio(zero), _) if zero.is_zero() => {
                // By something that is zero itself there would be no answer.
                return if other.sign(work)? == Ordering::Equal {
                    Err(Error::DivisionByZero)
                } else {
                    Ok(self.clone())
                };
            }
            (Form::Ratio(_) | Form::Pi(_) | Form::Real(_), _) => {}
        }
        Self::real(Step::Divide(self.clone(), other.clone()), work)
    }

    /// What is left after taking off `other` a whole number of times. It has the sign of `other`: -7 mod 3 is 2.
    ///
    /// # Errors
    /// When `other` is zero, when it can't be told how often it goes in, or it is too much work.
    pub fn modulo(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let times = self.divided_by(other, work)?.floor(work)?;
        self.minus(&times.times(other, work)?, work)
    }

    /// Calls `settle` with ever closer bounds until it has an answer.
    pub(crate) fn settled<T>(
        &self,
        work: &mut Work,
        mut settle: impl FnMut(&Interval, &mut Scale<'_>) -> Result<Option<T>, Error>,
    ) -> Result<T, Error> {
        let mut precision = FIRST;
        loop {
            let mut scale = Scale { precision, work };
            let why = match scale.value(self).and_then(|bounds| settle(&bounds, &mut scale)) {
                Ok(Some(answer)) => return Ok(answer),
                Ok(None) => Error::Undecided,
                Err(error) if is_open(error) => error,
                Err(error) => return Err(error),
            };
            precision = precision.saturating_mul(2);
            if precision > LAST {
                return Err(why);
            }
        }
    }

    /// Whether it is below, at or above zero.
    fn sign(&self, work: &mut Work) -> Result<Ordering, Error> {
        if let Form::Ratio(ratio) | Form::Pi(ratio) = &self.0 {
            return Ok(ratio.top().cmp(&Integer::default()));
        }
        self.settled(work, |bounds, _| {
            Ok(match (bounds.is_below_zero(), bounds.is_above_zero()) {
                (true, _) => Some(Ordering::Less),
                (_, true) => Some(Ordering::Greater),
                (false, false) => None,
            })
        })
    }

    /// # Errors
    /// When it is not defined, or it is too much work.
    pub fn power(&self, exponent: &Self, work: &mut Work) -> Result<Self, Error> {
        if let Some(whole) = exponent.ratio().filter(|ratio| ratio.is_whole()) {
            return self.whole_power(whole.top(), exponent, work);
        }
        match &self.0 {
            Form::Ratio(base) => {
                if base.is_zero() {
                    return match exponent.sign(work)? {
                        Ordering::Greater => Ok(self.clone()),
                        Ordering::Less | Ordering::Equal => Err(Error::DivisionByZero),
                    };
                }
                if base.is_negative() {
                    return Err(Error::Undefined(NO_POWER));
                }
                if **base == Ratio::from(1) {
                    return Ok(self.clone());
                }
                if let Some(fraction) = exponent.ratio() {
                    return Self::fraction_power(base, fraction, work);
                }
            }
            Form::Real(node) => {
                if let Some(power) = Self::power_of_power(&node.step, exponent, work)? {
                    return Ok(power);
                }
            }
            Form::Pi(_) => {}
        }
        if self.sign(work)? == Ordering::Less {
            return Err(Error::Undefined(NO_POWER));
        }
        let log = self.log(work)?;
        Self::real(Step::Exp(exponent.times(&log, work)?), work)
    }

    /// Of what is a power itself, the two exponents can be multiplied.
    fn power_of_power(
        step: &Step,
        exponent: &Self,
        work: &mut Work,
    ) -> Result<Option<Self>, Error> {
        match step {
            Step::Exp(inner) => {
                let product = inner.times(exponent, work)?;
                Self::exp(&product, work).map(Some)
            }
            Step::Root(base, inner) => {
                let product = Self(Form::Ratio(Arc::clone(inner))).times(exponent, work)?;
                Self(Form::Ratio(Arc::clone(base))).power(&product, work).map(Some)
            }
            Step::Add(..)
            | Step::Multiply(..)
            | Step::Divide(..)
            | Step::WholePower(..)
            | Step::Log(_)
            | Step::SquareRoot(_)
            | Step::CubeRoot(_)
            | Step::Sine(_)
            | Step::Cosine(_)
            | Step::Tangent(_)
            | Step::ArcSine(_)
            | Step::ArcTangent(_)
            | Step::Size(_)
            | Step::Least(..)
            | Step::Most(..)
            | Step::Factorial(_)
            | Step::Settled(_) => Ok(None),
        }
    }

    fn whole_power(
        &self,
        whole: &Integer,
        exponent: &Self,
        work: &mut Work,
    ) -> Result<Self, Error> {
        if whole.size.is_zero() {
            // 0^0 too, as in every programming language and most calculators.
            return Ok(Self::from(1));
        }
        if whole.is_negative {
            let other = self.whole_power(&whole.negated(), &exponent.negated(work)?, work);
            return match other {
                Err(Error::TooLarge) => Err(Error::TooSmall),
                Err(Error::TooSmall) => Err(Error::TooLarge),
                Ok(power) => Self::from(1).divided_by(&power, work),
                Err(error) => Err(error),
            };
        }
        let times = whole.size.to_u64();
        if let Some(base) = self.ratio() {
            if base.is_zero() || *base == Ratio::from(1) {
                return Ok(self.clone());
            }
            if base.size() == Ratio::from(1) {
                return Ok(Self::from(if whole.size.is_odd() { -1 } else { 1 }));
            }
            // A number of n bits has at least (n - 1) * times bits as a power.
            if let Some(times) = times
                && base.bits().saturating_sub(1).saturating_mul(times) <= MOST_EXACT
                && let Some(power) = Self::if_short(base.to_the(times, work))?
            {
                return Ok(Self::exact(power));
            }
        }
        if let Form::Real(node) = &self.0
            && let Some(power) = Self::power_of_power(&node.step, exponent, work)?
        {
            return Ok(power);
        }
        if let Some(times) = times {
            return if times == 1 {
                Ok(self.clone())
            } else {
                Self::real(Step::WholePower(self.clone(), times), work)
            };
        }
        // So often that only what is very near 1 stays within any bounds.
        let log = self.size(work)?.log(work)?;
        let power = Self::exp(&exponent.times(&log, work)?, work)?;
        if whole.size.is_odd() && self.sign(work)? == Ordering::Less {
            power.negated(work)
        } else {
            Ok(power)
        }
    }

    /// Of a fraction above zero to a fraction that is not whole.
    fn fraction_power(base: &Arc<Ratio>, exponent: &Ratio, work: &mut Work) -> Result<Self, Error> {
        let degree = exponent.bottom().to_u64().and_then(|degree| u32::try_from(degree).ok());
        if let Some(degree) = degree.filter(|&degree| degree <= MOST_DEGREE)
            && let Some(root) = base.root(degree, work)?
        {
            let whole = Self::exact(Ratio::from(exponent.top().clone()));
            return Self::exact(root).power(&whole, work);
        }
        Self::real(Step::Root(Arc::clone(base), Arc::new(exponent.clone())), work)
    }

    /// # Errors
    /// Of a negative number.
    pub fn square_root(&self, work: &mut Work) -> Result<Self, Error> {
        if let Some(ratio) = self.ratio() {
            return if ratio.is_negative() {
                Err(Error::Undefined(NO_ROOT))
            } else {
                self.power(&Self::exact(Ratio::of(1, 2)), work)
            };
        }
        if self.sign(work)? == Ordering::Less {
            return Err(Error::Undefined(NO_ROOT));
        }
        Self::real(Step::SquareRoot(self.clone()), work)
    }

    /// # Errors
    /// When it is too much work.
    pub fn cube_root(&self, work: &mut Work) -> Result<Self, Error> {
        if let Some(ratio) = self.ratio() {
            let root = Self::exact(ratio.size()).power(&Self::exact(Ratio::of(1, 3)), work)?;
            return if ratio.is_negative() { root.negated(work) } else { Ok(root) };
        }
        Self::real(Step::CubeRoot(self.clone()), work)
    }

    /// `e` to the power of it.
    ///
    /// # Errors
    /// When it is too large.
    pub fn exp(&self, work: &mut Work) -> Result<Self, Error> {
        match &self.0 {
            Form::Ratio(zero) if zero.is_zero() => return Ok(Self::from(1)),
            Form::Real(node) => {
                if let Step::Log(of) = &node.step {
                    return Ok(of.clone());
                }
            }
            Form::Ratio(_) | Form::Pi(_) => {}
        }
        Self::real(Step::Exp(self.clone()), work)
    }

    /// The natural logarithm.
    ///
    /// # Errors
    /// Of what is not above zero.
    pub fn log(&self, work: &mut Work) -> Result<Self, Error> {
        if self.ratio().is_some_and(|ratio| *ratio == Ratio::from(1)) {
            return Ok(Self::from(0));
        }
        if let Form::Real(node) = &self.0
            && let Step::Exp(of) = &node.step
        {
            return Ok(of.clone());
        }
        if self.sign(work)? != Ordering::Greater {
            return Err(Error::Undefined(NO_LOGARITHM));
        }
        Self::real(Step::Log(self.clone()), work)
    }

    /// The logarithm to a whole base from 2 up.
    ///
    /// # Errors
    /// Of what is not above zero.
    pub fn log_to(&self, base: u32, work: &mut Work) -> Result<Self, Error> {
        if let Some(ratio) = self.ratio().filter(|ratio| !ratio.is_zero() && !ratio.is_negative()) {
            if ratio.is_whole() {
                if let Some(power) = whole_log(&ratio.top().size, base, work)? {
                    return Ok(Self::from(power));
                }
            } else if ratio.top().size.is_one()
                && let Some(power) = whole_log(ratio.bottom(), base, work)?
            {
                return Ok(Self::from(power.saturating_neg()));
            }
        }
        if let Form::Real(node) = &self.0
            && let Step::Root(of, exponent) = &node.step
        {
            let log = Self(Form::Ratio(Arc::clone(of))).log_to(base, work)?;
            return log.times(&Self(Form::Ratio(Arc::clone(exponent))), work);
        }
        let below = Self::from(i64::from(base)).log(work)?;
        self.log(work)?.divided_by(&below, work)
    }

    /// An angle of so many radians, in degrees.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn to_degrees(&self, work: &mut Work) -> Result<Self, Error> {
        let half = Self::from(HALF_TURN).divided_by(&Self::pi(), work)?;
        if let Form::Pi(ratio) = &self.0 {
            return Self::exact((**ratio).clone()).times(&Self::from(HALF_TURN), work);
        }
        self.times(&half, work)
    }

    fn to_radians(&self, work: &mut Work) -> Result<Self, Error> {
        self.times(&Self::of_pi(Ratio::of(1, 180)), work)
    }

    /// Whole degrees from 0 up to 360, if it is that many and whole turns.
    fn whole_degrees(&self, work: &mut Work) -> Result<Option<(Self, Option<i64>)>, Error> {
        if self.ratio().is_none() {
            return Ok(None);
        }
        let rest = self.modulo(&Self::from(FULL_TURN), work)?;
        let whole = rest.ratio().filter(|ratio| ratio.is_whole());
        let whole = whole.and_then(|ratio| ratio.top().size.to_u64());
        let whole = whole.and_then(|whole| i64::try_from(whole).ok());
        Ok(Some((rest, whole)))
    }

    /// Of an angle in degrees.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn sine(&self, work: &mut Work) -> Result<Self, Error> {
        let Some((angle, whole)) = self.whole_degrees(work)? else {
            return Self::real(Step::Sine(self.to_radians(work)?), work);
        };
        match whole {
            Some(0 | 180) => Ok(Self::from(0)),
            Some(30 | 150) => Ok(Self::exact(Ratio::of(1, 2))),
            Some(90) => Ok(Self::from(1)),
            Some(210 | 330) => Ok(Self::exact(Ratio::of(-1, 2))),
            Some(270) => Ok(Self::from(-1)),
            Some(_) | None => Self::real(Step::Sine(angle.to_radians(work)?), work),
        }
    }

    /// Of an angle in degrees.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn cosine(&self, work: &mut Work) -> Result<Self, Error> {
        if self.ratio().is_none() {
            return Self::real(Step::Cosine(self.to_radians(work)?), work);
        }
        self.plus(&Self::from(90), work)?.sine(work)
    }

    /// Of an angle in degrees.
    ///
    /// # Errors
    /// Of a right angle.
    pub fn tangent(&self, work: &mut Work) -> Result<Self, Error> {
        let Some((angle, whole)) = self.whole_degrees(work)? else {
            return Self::real(Step::Tangent(self.to_radians(work)?), work);
        };
        match whole {
            Some(0 | 180) => Ok(Self::from(0)),
            Some(45 | 225) => Ok(Self::from(1)),
            Some(135 | 315) => Ok(Self::from(-1)),
            Some(90 | 270) => Err(Error::Undefined(NO_TANGENT)),
            Some(_) | None => Self::real(Step::Tangent(angle.to_radians(work)?), work),
        }
    }

    /// In degrees, from -90 to 90.
    ///
    /// # Errors
    /// Outside of -1 to 1.
    pub fn arc_sine(&self, work: &mut Work) -> Result<Self, Error> {
        if let Some(ratio) = self.ratio() {
            let twice = ratio.times(&Ratio::from(2), work)?;
            for (sine, angle) in [(-2, -90), (-1, -30), (0, 0), (1, 30), (2, 90)] {
                if twice == Ratio::from(sine) {
                    return Ok(Self::from(angle));
                }
            }
            if ratio.size().compared(&Ratio::from(1), work)? == Ordering::Greater {
                return Err(Error::Undefined(OUTSIDE));
            }
        }
        Self::real(Step::ArcSine(self.clone()), work)?.to_degrees(work)
    }

    /// In degrees, from 0 to 180.
    ///
    /// # Errors
    /// Outside of -1 to 1.
    pub fn arc_cosine(&self, work: &mut Work) -> Result<Self, Error> {
        let sine = self.arc_sine(work)?;
        Self::from(90).minus(&sine, work)
    }

    /// In degrees, between -90 and 90.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn arc_tangent(&self, work: &mut Work) -> Result<Self, Error> {
        for (tangent, angle) in [(-1, -45), (0, 0), (1, 45)] {
            if self.ratio().is_some_and(|ratio| *ratio == Ratio::from(tangent)) {
                return Ok(Self::from(angle));
            }
        }
        Self::real(Step::ArcTangent(self.clone()), work)?.to_degrees(work)
    }

    /// Without its sign.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn size(&self, work: &mut Work) -> Result<Self, Error> {
        Ok(match &self.0 {
            Form::Ratio(ratio) => Self::exact(ratio.size()),
            Form::Pi(ratio) => Self::of_pi(ratio.size()),
            Form::Real(_) => Self::real(Step::Size(self.clone()), work)?,
        })
    }

    /// The smaller of two.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn least(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        if let (Some(a), Some(b)) = (self.ratio(), other.ratio()) {
            let is_first = a.compared(b, work)? != Ordering::Greater;
            return Ok(if is_first { self.clone() } else { other.clone() });
        }
        Self::real(Step::Least(self.clone(), other.clone()), work)
    }

    /// The larger of two.
    ///
    /// # Errors
    /// When it is too much work.
    pub fn most(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        if let (Some(a), Some(b)) = (self.ratio(), other.ratio()) {
            let is_first = a.compared(b, work)? != Ordering::Less;
            return Ok(if is_first { self.clone() } else { other.clone() });
        }
        Self::real(Step::Most(self.clone(), other.clone()), work)
    }

    /// The largest whole number that is not above it.
    ///
    /// # Errors
    /// When it can't be told, or is too long.
    pub fn floor(&self, work: &mut Work) -> Result<Self, Error> {
        if let Some(ratio) = self.ratio() {
            return Ok(Self::exact(Ratio::from(ratio.floor(work)?)));
        }
        self.settled(work, |bounds, _| {
            let (low, high) = (bounds.low.floor(MOST_EXACT)?, bounds.high.floor(MOST_EXACT)?);
            Ok((low == high).then(|| Self::exact(Ratio::from(low))))
        })
    }

    /// The smallest whole number that is not below it.
    ///
    /// # Errors
    /// When it can't be told, or is too long.
    pub fn ceiling(&self, work: &mut Work) -> Result<Self, Error> {
        self.negated(work)?.floor(work)?.negated(work)
    }

    /// The nearest whole number; a half goes away from zero.
    ///
    /// # Errors
    /// When it can't be told, or is too long.
    pub fn rounded(&self, work: &mut Work) -> Result<Self, Error> {
        // As a size first, so that nothing has to be known of the sign of what becomes 0.
        let half = Self::exact(Ratio::of(1, 2));
        let size = self.size(work)?.plus(&half, work)?.floor(work)?;
        let is_nothing = size.ratio().is_some_and(Ratio::is_zero);
        if !is_nothing && self.sign(work)? == Ordering::Less {
            size.negated(work)
        } else {
            Ok(size)
        }
    }

    /// # Errors
    /// Of what is not a whole number from zero up, or is too large.
    pub fn factorial(&self, work: &mut Work) -> Result<Self, Error> {
        let whole = self.ratio().filter(|ratio| ratio.is_whole() && !ratio.is_negative());
        let Some(whole) = whole else { return Err(Error::Undefined(NO_FACTORIAL)) };
        let Some(of) = whole.top().size.to_u64().filter(|&of| of <= MOST_FACTORIAL) else {
            return Err(Error::TooLarge);
        };
        let of = u32::try_from(of).unwrap_or(u32::MAX);
        if u64::from(of) > MOST_EXACT_FACTORIAL {
            return Self::real(Step::Factorial(of), work);
        }
        let mut product = Natural::one();
        for factor in factors(of) {
            work.spend(product.bits().wrapping_shr(5).saturating_add(STEP))?;
            product = product.times_small(factor);
        }
        Ok(Self::exact(Ratio::from(Integer::new(false, product))))
    }
}

/// The numbers from 2 to `of`, multiplied with each other as far as they fit 32 bits: one long multiplication for some.
fn factors(of: u32) -> impl Iterator<Item = u32> {
    let mut next = 2_u32;
    std::iter::from_fn(move || {
        let mut factor = 1_u32;
        while next <= of
            && let Some(product) = factor.checked_mul(next)
        {
            factor = product;
            next = next.saturating_add(1);
        }
        (factor > 1).then_some(factor)
    })
}

/// The power of `base` that `of` is, if it is one.
fn whole_log(of: &Natural, base: u32, work: &mut Work) -> Result<Option<i64>, Error> {
    let mut rest = of.clone();
    let mut power = 0_i64;
    // The highest power that fits 32 bits first, as often as it goes.
    let most = u32::MAX.checked_ilog(base).unwrap_or(1);
    let mut step = base.saturating_pow(most);
    let mut each = i64::from(most);
    while !rest.is_one() {
        work.spend(rest.bits().wrapping_shr(5).saturating_mul(DIVISION).saturating_add(STEP))?;
        match rest.divided_by_small(step) {
            (quotient, 0) => {
                rest = quotient;
                power = power.saturating_add(each);
            }
            _ if step == base => return Ok(None),
            _ => (step, each) = (base, 1),
        }
    }
    Ok(Some(power))
}

impl Scale<'_> {
    pub(crate) fn value(&mut self, of: &Value) -> Result<Interval, Error> {
        match &of.0 {
            Form::Ratio(ratio) => self.ratio(ratio),
            Form::Pi(ratio) => {
                let (times, pi) = (self.ratio(ratio)?, self.pi()?);
                self.multiply(&times, &pi)
            }
            Form::Real(node) => self.node(node),
        }
    }

    /// The depth of these calls is at most `MOST_STEPS`.
    fn node(&mut self, node: &Node) -> Result<Interval, Error> {
        let known = node.known.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some((_, bounds)) = known.filter(|(precision, _)| *precision >= self.precision) {
            return self.rounded(bounds);
        }
        let bounds = self.step(node)?;
        *node.known.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((self.precision, bounds.clone()));
        Ok(bounds)
    }

    fn step(&mut self, node: &Node) -> Result<Interval, Error> {
        let mut values = Vec::new();
        for part in node.step.parts().into_iter().flatten() {
            values.push(self.value(part)?);
        }
        let absent = Interval::from(0);
        let first = values.first().unwrap_or(&absent);
        let second = values.get(1).unwrap_or(&absent);
        match &node.step {
            Step::Add(..) => self.add(first, second),
            Step::Multiply(..) => self.multiply(first, second),
            Step::Divide(..) => self.divide(first, second),
            Step::Root(base, exponent) => {
                let base = self.ratio(base)?;
                let log = self.log(&base)?;
                let exponent = self.ratio(exponent)?;
                let product = self.multiply(&log, &exponent)?;
                self.exp(&product)
            }
            Step::WholePower(_, times) => self.raise(first, *times),
            Step::Exp(_) => self.exp(first),
            Step::Log(_) => self.log(first),
            Step::SquareRoot(_) => self.root(first, 2),
            Step::CubeRoot(_) => self.root(first, 3),
            Step::Sine(_) => Ok(self.sine_and_cosine(first)?.0),
            Step::Cosine(_) => Ok(self.sine_and_cosine(first)?.1),
            Step::Tangent(_) => {
                let (sine, cosine) = self.sine_and_cosine(first)?;
                self.divide(&sine, &cosine)
            }
            Step::ArcSine(_) => self.arc_sine(first),
            Step::ArcTangent(_) => self.arc_tangent(first),
            Step::Size(_) => Ok(first.size()),
            Step::Least(..) => Ok(first.clone().least(second.clone())),
            Step::Most(..) => Ok(first.clone().most(second.clone())),
            Step::Factorial(of) => self.factorial(*of),
            Step::Settled(bounds) => Ok(bounds.clone()),
        }
    }

    fn factorial(&mut self, of: u32) -> Result<Interval, Error> {
        // Twenty more bits for a million steps, each of which loses less than one.
        let scale = self.finer(u64::from(u32::BITS));
        let mut product = Interval::from(1);
        for factor in factors(of) {
            scale.work.spend(STEP.saturating_mul(2).saturating_add(scale.precision))?;
            product = scale.times_small(&product, factor)?;
        }
        self.rounded(product)
    }

    fn times_small(&self, of: &Interval, factor: u32) -> Result<Interval, Error> {
        let times = |of: &Float| {
            let size = of.mantissa.size.times_small(factor);
            Float { mantissa: Integer::new(of.is_negative(), size), exponent: of.exponent }
        };
        self.rounded(Interval { low: times(&of.low), high: times(&of.high) })
    }
}
