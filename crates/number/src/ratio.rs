//! Fractions of whole numbers, in lowest terms: what `+ - * /` and whole powers give, without an error.

use std::cmp::Ordering;

use crate::natural::Natural;
use crate::work::{Error, Work};

/// A whole number with a sign. Zero is not negative.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Integer {
    pub(crate) is_negative: bool,
    pub(crate) size: Natural,
}

impl Integer {
    pub(crate) fn new(is_negative: bool, size: Natural) -> Self {
        Self { is_negative: is_negative && !size.is_zero(), size }
    }

    pub(crate) fn negated(&self) -> Self {
        Self::new(!self.is_negative, self.size.clone())
    }

    pub(crate) fn plus(&self, other: &Self) -> Self {
        if self.is_negative == other.is_negative {
            return Self::new(self.is_negative, self.size.plus(&other.size));
        }
        let (rest, is_less) = self.size.minus(&other.size);
        Self::new(self.is_negative != is_less, rest)
    }

    pub(crate) fn times(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let size = self.size.times(&other.size, work)?;
        Ok(Self::new(self.is_negative != other.is_negative, size))
    }
}

impl From<i64> for Integer {
    fn from(value: i64) -> Self {
        Self::new(value < 0, Natural::from(value.unsigned_abs()))
    }
}

impl Ord for Integer {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_negative, other.is_negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => self.size.cmp(&other.size),
            (true, true) => other.size.cmp(&self.size),
        }
    }
}

impl PartialOrd for Integer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// `top / bottom`, with no common divisor, and `bottom` never zero.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ratio {
    top: Integer,
    bottom: Natural,
}

impl From<i64> for Ratio {
    fn from(value: i64) -> Self {
        Self { top: Integer::from(value), bottom: Natural::one() }
    }
}

impl From<Integer> for Ratio {
    fn from(top: Integer) -> Self {
        Self { top, bottom: Natural::one() }
    }
}

impl Ratio {
    pub(crate) fn new(top: Integer, bottom: Natural, work: &mut Work) -> Result<Self, Error> {
        if bottom.is_zero() {
            return Err(Error::DivisionByZero);
        }
        if bottom.is_one() {
            return Ok(Self { top, bottom });
        }
        let common = top.size.greatest_common_divisor(&bottom, work)?;
        let (size, _) = top.size.divided_by(&common, work)?;
        let (bottom, _) = bottom.divided_by(&common, work)?;
        Ok(Self { top: Integer::new(top.is_negative, size), bottom })
    }

    /// Of two small numbers, for what is written in this crate. `bottom` is not zero and has no divisor in common with `top`.
    pub(crate) fn of(top: i64, bottom: u32) -> Self {
        Self { top: Integer::from(top), bottom: Natural::from(u64::from(bottom)) }
    }

    pub(crate) const fn top(&self) -> &Integer {
        &self.top
    }

    pub(crate) const fn bottom(&self) -> &Natural {
        &self.bottom
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.top.size.is_zero()
    }

    pub(crate) fn is_negative(&self) -> bool {
        self.top.is_negative
    }

    pub(crate) fn is_whole(&self) -> bool {
        self.bottom.is_one()
    }

    /// The bits of the longer of its two parts.
    pub(crate) fn bits(&self) -> u64 {
        self.top.size.bits().max(self.bottom.bits())
    }

    pub(crate) fn negated(&self) -> Self {
        Self { top: self.top.negated(), bottom: self.bottom.clone() }
    }

    pub(crate) fn size(&self) -> Self {
        if self.is_negative() { self.negated() } else { self.clone() }
    }

    pub(crate) fn plus(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let scaled = |of: &Self, by: &Natural, work: &mut Work| {
            of.top.size.times(by, work).map(|size| Integer::new(of.is_negative(), size))
        };
        let top = scaled(self, &other.bottom, work)?.plus(&scaled(other, &self.bottom, work)?);
        Self::new(top, self.bottom.times(&other.bottom, work)?, work)
    }

    pub(crate) fn times(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let bottom = self.bottom.times(&other.bottom, work)?;
        Self::new(self.top.times(&other.top, work)?, bottom, work)
    }

    /// 1 divided by it.
    pub(crate) fn inverse(&self) -> Result<Self, Error> {
        if self.is_zero() {
            return Err(Error::DivisionByZero);
        }
        let top = Integer::new(self.is_negative(), self.bottom.clone());
        Ok(Self { top, bottom: self.top.size.clone() })
    }

    /// To a whole power from zero up. Lowest terms stay lowest terms.
    pub(crate) fn to_the(&self, exponent: u64, work: &mut Work) -> Result<Self, Error> {
        let size = self.top.size.to_the(exponent, work)?;
        let top = Integer::new(self.is_negative() && exponent & 1 == 1, size);
        Ok(Self { top, bottom: self.bottom.to_the(exponent, work)? })
    }

    /// The root, if it is a fraction too. Of a negative number there is one of odd degree.
    pub(crate) fn root(&self, degree: u32, work: &mut Work) -> Result<Option<Self>, Error> {
        if self.is_negative() && degree & 1 == 0 {
            return Ok(None);
        }
        let (bottom, true) = self.bottom.root(degree, work)? else { return Ok(None) };
        let (top, true) = self.top.size.root(degree, work)? else { return Ok(None) };
        Ok(Some(Self { top: Integer::new(self.is_negative(), top), bottom }))
    }

    /// The largest whole number that is not above it.
    pub(crate) fn floor(&self, work: &mut Work) -> Result<Integer, Error> {
        let (whole, rest) = self.top.size.divided_by(&self.bottom, work)?;
        let whole = Integer::new(self.is_negative(), whole);
        let is_between = self.is_negative() && !rest.is_zero();
        Ok(if is_between { whole.plus(&Integer::from(-1)) } else { whole })
    }

    pub(crate) fn compared(&self, other: &Self, work: &mut Work) -> Result<Ordering, Error> {
        let (ours, others) = (Integer::new(false, other.bottom.clone()), self.bottom.clone());
        Ok(self.top.times(&ours, work)?.cmp(&other.top.times(&Integer::new(false, others), work)?))
    }
}
