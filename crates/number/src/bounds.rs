//! Two numbers with the true value between them, or equal to one. Every step rounds the lower one down and the upper one up, so
//! that no error has to be estimated anywhere.

use std::cmp::Ordering;

use crate::natural::Natural;
use crate::ratio::{Integer, Ratio};
use crate::work::{Error, STEP, Work};

/// The largest power of 2, and the smallest when negative: room for `9^9^9`, which has 370 million digits. What is beyond is refused,
/// as its exponent alone would need the digits that are shown.
const MOST_EXPONENT: i64 = 1 << 40;

/// `mantissa * 2^exponent`, exactly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Float {
    pub(crate) mantissa: Integer,
    pub(crate) exponent: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toward {
    Less,
    More,
}

fn signed(bits: u64) -> i64 {
    i64::try_from(bits).unwrap_or(i64::MAX)
}

impl Float {
    pub(crate) fn is_zero(&self) -> bool {
        self.mantissa.size.is_zero()
    }

    pub(crate) fn is_negative(&self) -> bool {
        self.mantissa.is_negative
    }

    pub(crate) fn negated(&self) -> Self {
        Self { mantissa: self.mantissa.negated(), exponent: self.exponent }
    }

    /// Its size is below 2 to this power, and not below half of that. Of zero it says nothing.
    pub(crate) fn height(&self) -> i64 {
        self.exponent.saturating_add(signed(self.mantissa.size.bits()))
    }

    pub(crate) fn times_bit(&self, exponent: i64) -> Self {
        let exponent = self.exponent.saturating_add(exponent);
        Self { mantissa: self.mantissa.clone(), exponent }
    }

    /// With `precision` bits at most.
    fn rounded(self, toward: Toward, precision: u64) -> Result<Self, Error> {
        if self.is_zero() {
            return Ok(Self::default());
        }
        let extra = self.mantissa.size.bits().saturating_sub(precision);
        let is_negative = self.is_negative();
        let (size, lost) = self.mantissa.size.shifted_down(extra);
        let is_away = lost && is_negative == (toward == Toward::Less);
        let size = if is_away { size.plus(&Natural::one()) } else { size };
        let exponent = self.exponent.saturating_add(signed(extra));
        let rounded = Self { mantissa: Integer::new(is_negative, size), exponent };
        match rounded.height() {
            height if height > MOST_EXPONENT => Err(Error::TooLarge),
            height if height < MOST_EXPONENT.saturating_neg() => Err(Error::TooSmall),
            _ => Ok(rounded),
        }
    }

    fn plus(&self, other: &Self, toward: Toward, precision: u64) -> Result<Self, Error> {
        if self.is_zero() {
            return other.clone().rounded(toward, precision);
        }
        if other.is_zero() {
            return self.clone().rounded(toward, precision);
        }
        let (large, small) =
            if self.height() < other.height() { (other, self) } else { (self, other) };
        // Far below the last bit that is kept, so that only its sign counts. Not lined up: a mantissa as long as the distance
        // between two exponents would fill the memory.
        let end = large.height().min(large.exponent).saturating_sub(signed(precision));
        let far = end.saturating_sub(2);
        let tiny;
        let small = if small.height() < far {
            let sign = Integer::from(if small.is_negative() { -1 } else { 1 });
            tiny = Self { mantissa: sign, exponent: far };
            &tiny
        } else {
            small
        };
        let exponent = large.exponent.min(small.exponent);
        let lined = |of: &Self| {
            let up = of.exponent.saturating_sub(exponent).unsigned_abs();
            let size = of.mantissa.size.shifted_up(up)?;
            Ok(Integer::new(of.is_negative(), size))
        };
        let mantissa = lined(large)?.plus(&lined(small)?);
        Self { mantissa, exponent }.rounded(toward, precision)
    }

    fn times(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let mantissa = self.mantissa.times(&other.mantissa, work)?;
        Ok(Self { mantissa, exponent: self.exponent.saturating_add(other.exponent) })
    }

    /// The divisor is not zero.
    fn divided_by(
        &self,
        other: &Self,
        toward: Toward,
        precision: u64,
        work: &mut Work,
    ) -> Result<Self, Error> {
        // So that the quotient has more bits than are kept.
        let bits = precision.saturating_add(other.mantissa.size.bits()).saturating_add(2);
        let up = bits.saturating_sub(self.mantissa.size.bits());
        let top = self.mantissa.size.shifted_up(up)?;
        let (quotient, rest) = top.divided_by(&other.mantissa.size, work)?;
        // A last bit stands for the rest, far below what is kept.
        let last = Natural::from(u64::from(!rest.is_zero()));
        let size = quotient.shifted_up(1)?.plus(&last);
        let exponent = self
            .exponent
            .saturating_sub(other.exponent)
            .saturating_sub(signed(up))
            .saturating_sub(1);
        let mantissa = Integer::new(self.is_negative() != other.is_negative(), size);
        Self { mantissa, exponent }.rounded(toward, precision)
    }

    /// Of a number that is not negative.
    fn root(
        &self,
        degree: u32,
        toward: Toward,
        precision: u64,
        work: &mut Work,
    ) -> Result<Self, Error> {
        let degree_bits = i64::from(degree);
        let wanted = precision.saturating_add(2).saturating_mul(u64::from(degree));
        let up = wanted.saturating_sub(self.mantissa.size.bits());
        // The exponent has to be a multiple of the degree.
        let exponent = self.exponent.saturating_sub(signed(up));
        let odd = exponent.checked_rem_euclid(degree_bits).unwrap_or_default();
        let up = up.saturating_add(odd.unsigned_abs());
        let exponent = exponent.saturating_sub(odd);
        let (root, is_exact) = self.mantissa.size.shifted_up(up)?.root(degree, work)?;
        let size = root.shifted_up(1)?.plus(&Natural::from(u64::from(!is_exact)));
        let exponent =
            exponent.checked_div_euclid(degree_bits).unwrap_or_default().saturating_sub(1);
        Self { mantissa: Integer::new(false, size), exponent }.rounded(toward, precision)
    }

    /// The largest whole number that is not above it, unless that is longer than `most` bits.
    pub(crate) fn floor(&self, most: u64) -> Result<Integer, Error> {
        if self.height() > signed(most) {
            return Err(Error::TooLarge);
        }
        let by = self.exponent.unsigned_abs();
        if self.exponent >= 0 {
            return Ok(Integer::new(self.is_negative(), self.mantissa.size.shifted_up(by)?));
        }
        let (size, lost) = self.mantissa.size.shifted_down(by);
        let whole = Integer::new(self.is_negative(), size);
        let is_between = self.is_negative() && lost;
        Ok(if is_between { whole.plus(&Integer::from(-1)) } else { whole })
    }
}

impl From<i64> for Float {
    fn from(value: i64) -> Self {
        Self { mantissa: Integer::from(value), exponent: 0 }
    }
}

impl Ord for Float {
    fn cmp(&self, other: &Self) -> Ordering {
        let sign = |of: &Self| match (of.is_zero(), of.is_negative()) {
            (true, _) => 0,
            (false, true) => -1,
            (false, false) => 1,
        };
        let order = sign(self).cmp(&sign(other));
        if order != Ordering::Equal || self.is_zero() {
            return order;
        }
        let size = self.height().cmp(&other.height()).then_with(|| {
            // Of one height, so that their exponents differ by no more than the lengths of their mantissas.
            let exponent = self.exponent.min(other.exponent);
            let lined = |of: &Self| {
                let up = of.exponent.saturating_sub(exponent).unsigned_abs();
                of.mantissa.size.shifted_up(up).unwrap_or_default()
            };
            lined(self).cmp(&lined(other))
        });
        if self.is_negative() { size.reverse() } else { size }
    }
}

impl PartialOrd for Float {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Interval {
    pub(crate) low: Float,
    pub(crate) high: Float,
}

impl From<i64> for Interval {
    fn from(value: i64) -> Self {
        Self::at(Float::from(value))
    }
}

impl Interval {
    pub(crate) fn at(point: Float) -> Self {
        Self { low: point.clone(), high: point }
    }

    pub(crate) fn has_zero(&self) -> bool {
        !self.is_above_zero() && !self.is_below_zero()
    }

    pub(crate) fn is_nothing(&self) -> bool {
        self.low.is_zero() && self.high.is_zero()
    }

    pub(crate) fn is_above_zero(&self) -> bool {
        !self.low.is_zero() && !self.low.is_negative()
    }

    pub(crate) fn is_below_zero(&self) -> bool {
        self.high.is_negative()
    }

    pub(crate) fn negated(&self) -> Self {
        Self { low: self.high.negated(), high: self.low.negated() }
    }

    pub(crate) fn times_bit(&self, exponent: i64) -> Self {
        Self { low: self.low.times_bit(exponent), high: self.high.times_bit(exponent) }
    }

    /// The size of what is in it.
    pub(crate) fn size(&self) -> Self {
        if self.is_below_zero() {
            self.negated()
        } else if self.low.is_negative() {
            Self { low: Float::default(), high: self.high.clone().max(self.low.negated()) }
        } else {
            self.clone()
        }
    }

    pub(crate) fn least(self, other: Self) -> Self {
        Self { low: self.low.min(other.low), high: self.high.min(other.high) }
    }

    pub(crate) fn most(self, other: Self) -> Self {
        Self { low: self.low.max(other.low), high: self.high.max(other.high) }
    }

    /// Everything that is in both, if the true value is in both.
    pub(crate) fn within(self, low: i64, high: i64) -> Self {
        let (low, high) = (Float::from(low), Float::from(high));
        Self { low: self.low.clamp(low.clone(), high.clone()), high: self.high.clamp(low, high) }
    }

    /// The largest exponent of its two ends.
    pub(crate) fn height(&self) -> i64 {
        let height = |of: &Float| if of.is_zero() { i64::MIN } else { of.height() };
        height(&self.low).max(height(&self.high))
    }
}

/// Where bounds are calculated: with so many bits, and at the cost of somebody's work.
#[derive(Debug)]
pub(crate) struct Scale<'a> {
    pub(crate) precision: u64,
    pub(crate) work: &'a mut Work,
}

impl Scale<'_> {
    /// The same with more bits, for what loses some on its way.
    pub(crate) fn finer(&mut self, bits: u64) -> Scale<'_> {
        Scale { precision: self.precision.saturating_add(bits), work: self.work }
    }

    fn outward(&self, low: Float, high: Float) -> Result<Interval, Error> {
        Ok(Interval {
            low: low.rounded(Toward::Less, self.precision)?,
            high: high.rounded(Toward::More, self.precision)?,
        })
    }

    pub(crate) fn rounded(&self, of: Interval) -> Result<Interval, Error> {
        self.outward(of.low, of.high)
    }

    pub(crate) fn ratio(&mut self, of: &Ratio) -> Result<Interval, Error> {
        let whole = |size: &Integer| Interval::at(Float { mantissa: size.clone(), exponent: 0 });
        let top = whole(of.top());
        if of.is_whole() {
            return self.rounded(top);
        }
        self.divide(&top, &whole(&Integer::new(false, of.bottom().clone())))
    }

    pub(crate) fn add(&mut self, a: &Interval, b: &Interval) -> Result<Interval, Error> {
        self.work.spend(STEP.saturating_mul(2).saturating_add(self.precision))?;
        Ok(Interval {
            low: a.low.plus(&b.low, Toward::Less, self.precision)?,
            high: a.high.plus(&b.high, Toward::More, self.precision)?,
        })
    }

    pub(crate) fn subtract(&mut self, a: &Interval, b: &Interval) -> Result<Interval, Error> {
        self.add(a, &b.negated())
    }

    pub(crate) fn multiply(&mut self, a: &Interval, b: &Interval) -> Result<Interval, Error> {
        if a.is_below_zero() {
            return Ok(self.multiply(&a.negated(), b)?.negated());
        }
        if b.is_below_zero() {
            return Ok(self.multiply(a, &b.negated())?.negated());
        }
        if !a.low.is_negative() && !b.low.is_negative() {
            let low = a.low.times(&b.low, self.work)?;
            let is_point = a.low == a.high && b.low == b.high;
            let high = if is_point { low.clone() } else { a.high.times(&b.high, self.work)? };
            return self.outward(low, high);
        }
        let mut ends = Vec::new();
        for one in [&a.low, &a.high] {
            for other in [&b.low, &b.high] {
                ends.push(one.times(other, self.work)?);
            }
        }
        let low = ends.iter().min().cloned().unwrap_or_default();
        let high = ends.into_iter().max().unwrap_or_default();
        self.outward(low, high)
    }

    pub(crate) fn divide(&mut self, a: &Interval, b: &Interval) -> Result<Interval, Error> {
        if b.has_zero() {
            return Err(Error::PerhapsZero);
        }
        if b.is_below_zero() {
            return self.divide(&a.negated(), &b.negated());
        }
        // Farthest from zero by the smaller divisor, nearest by the larger.
        let (near, far) = (&b.high, &b.low);
        let by = if a.low.is_negative() { far } else { near };
        let low = a.low.divided_by(by, Toward::Less, self.precision, self.work)?;
        let by = if a.high.is_negative() { near } else { far };
        let high = a.high.divided_by(by, Toward::More, self.precision, self.work)?;
        Ok(Interval { low, high })
    }

    /// By a number that is not zero.
    pub(crate) fn divide_small(&mut self, a: &Interval, by: u32) -> Result<Interval, Error> {
        self.work.spend(STEP.saturating_mul(2).saturating_add(self.precision))?;
        let bits = self.precision.saturating_add(u64::from(u32::BITS)).saturating_add(2);
        let end = |of: &Float| {
            let up = bits.saturating_sub(of.mantissa.size.bits());
            let (size, rest) = of.mantissa.size.shifted_up(up)?.divided_by_small(by);
            // As in `Float::divided_by`.
            let size = size.shifted_up(1)?.plus(&Natural::from(u64::from(rest != 0)));
            let exponent = of.exponent.saturating_sub(signed(up)).saturating_sub(1);
            Ok(Float { mantissa: Integer::new(of.is_negative(), size), exponent })
        };
        self.outward(end(&a.low)?, end(&a.high)?)
    }

    /// Of what is not negative; for odd degrees of anything.
    pub(crate) fn root(&mut self, of: &Interval, degree: u32) -> Result<Interval, Error> {
        if of.low.is_negative() && degree & 1 == 0 {
            return Err(Error::Undecided);
        }
        let precision = self.precision;
        let mut end = |of: &Float, toward| {
            if of.is_zero() {
                return Ok(Float::default());
            }
            if !of.is_negative() {
                return of.root(degree, toward, precision, self.work);
            }
            let other = if toward == Toward::Less { Toward::More } else { Toward::Less };
            Ok(of.negated().root(degree, other, precision, self.work)?.negated())
        };
        Ok(Interval { low: end(&of.low, Toward::Less)?, high: end(&of.high, Toward::More)? })
    }

    /// To a whole power from zero up.
    pub(crate) fn raise(&mut self, of: &Interval, mut exponent: u64) -> Result<Interval, Error> {
        // An even power of what may be on both sides of zero is not below it.
        let mut square = if exponent & 1 == 0 { of.size() } else { of.clone() };
        let mut power = Interval::from(1);
        loop {
            if exponent & 1 == 1 {
                power = self.multiply(&power, &square)?;
            }
            exponent >>= 1;
            if exponent == 0 {
                return Ok(power);
            }
            square = self.multiply(&square, &square)?;
        }
    }
}
