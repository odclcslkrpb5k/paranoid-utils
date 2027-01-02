//! Roots, logarithms and angles as bounds. Each is a sum of ever smaller terms, and what is left out at the end is added to the
//! bounds: the textbooks' series, with arguments made small first.

use crate::bounds::{Float, Interval, Scale};
use crate::work::Error;

/// How much room is left for what the steps of one function lose: each loses a bit or two, and there are some hundreds of steps, whose
/// losses add up as their number does.
const SPARE: u64 = 32;

/// An argument of a series is made smaller than 2 to this power: each of its terms then gives 16 bits or more.
const SMALL: i64 = -8;

/// An exponent of `e` with more bits than this before the point is refused. The largest exponent of `Float` has 41.
const MOST_GROWTH: i64 = 48;

/// Of an angle, more bits than this before the point are refused: taking off whole turns needs as many more digits of pi.
const MOST_TURNS: i64 = 1 << 12;

impl Scale<'_> {
    /// Whether a term is too small to count.
    fn is_done(&self, term: &Interval, sum: &Interval) -> bool {
        term.height() < sum.height().max(-1).saturating_sub(signed(self.precision))
    }

    /// `sum` and anything up to twice as far from it as `term`, on both sides.
    fn with_rest(&mut self, sum: &Interval, term: &Interval) -> Result<Interval, Error> {
        let most = term.size().high.times_bit(1);
        self.add(sum, &Interval { low: most.negated(), high: most })
    }

    /// The inverse tangent of `1 / of`, or the hyperbolic one, for a whole number from 5 up.
    fn arc_of_inverse(&mut self, of: u32, is_hyperbolic: bool) -> Result<Interval, Error> {
        let square = of.saturating_mul(of);
        let mut power = self.divide_small(&Interval::from(1), of)?;
        let mut sum = power.clone();
        let mut divisor = 1_u32;
        let mut is_less = false;
        loop {
            power = self.divide_small(&power, square)?;
            divisor = divisor.saturating_add(2);
            is_less = !is_less && !is_hyperbolic;
            let term = self.divide_small(&power, divisor)?;
            if self.is_done(&term, &sum) {
                return self.with_rest(&sum, &term);
            }
            sum = if is_less { self.subtract(&sum, &term)? } else { self.add(&sum, &term)? };
        }
    }

    fn sum_of_arcs(
        &mut self,
        parts: [(i64, u32); 3],
        is_hyperbolic: bool,
    ) -> Result<Interval, Error> {
        let mut scale = self.finer(SPARE);
        let mut sum = Interval::from(0);
        for (times, of) in parts {
            let arc = scale.arc_of_inverse(of, is_hyperbolic)?;
            let part = scale.multiply(&Interval::from(times), &arc)?;
            sum = scale.add(&sum, &part)?;
        }
        self.rounded(sum)
    }

    /// Gauss: pi/4 is 12 atan(1/18) + 8 atan(1/57) - 5 atan(1/239).
    pub(crate) fn pi(&mut self) -> Result<Interval, Error> {
        if let Some((_, pi)) = self.work.pi.clone().filter(|(bits, _)| *bits >= self.precision) {
            return self.rounded(pi);
        }
        let pi = self.sum_of_arcs([(48, 18), (32, 57), (-20, 239)], false)?;
        self.work.pi = Some((self.precision, pi.clone()));
        Ok(pi)
    }

    /// The logarithm of 2 is 18 artanh(1/26) - 2 artanh(1/4801) + 8 artanh(1/8749).
    fn log_of_2(&mut self) -> Result<Interval, Error> {
        let known = self.work.log_of_2.clone();
        if let Some((_, log)) = known.filter(|(bits, _)| *bits >= self.precision) {
            return self.rounded(log);
        }
        let log = self.sum_of_arcs([(18, 26), (-2, 4801), (8, 8749)], true)?;
        self.work.log_of_2 = Some((self.precision, log.clone()));
        Ok(log)
    }

    /// `e` to the power of what is in `of`.
    pub(crate) fn exp(&mut self, of: &Interval) -> Result<Interval, Error> {
        // It only grows, so that its ends come from the ends.
        let low = self.exp_at(&of.low)?.low;
        let high = if of.low == of.high { None } else { Some(self.exp_at(&of.high)?.high) };
        match high {
            Some(high) => Ok(Interval { low, high }),
            None => self.exp_at(&of.high),
        }
    }

    fn exp_at(&mut self, of: &Float) -> Result<Interval, Error> {
        if of.is_zero() {
            return Ok(Interval::from(1));
        }
        let height = of.height();
        if height > MOST_GROWTH {
            return Err(if of.is_negative() { Error::TooSmall } else { Error::TooLarge });
        }
        let most = height.max(0).unsigned_abs();
        let mut scale = self.finer(SPARE.saturating_add(most));
        let point = Interval::at(of.clone());
        let log = scale.log_of_2()?;
        // How many times 2 is in it. Any whole number near is right, as what is left is calculated from it.
        let twos = scale.divide(&point, &log)?.low.floor(u64::from(u64::BITS))?;
        let whole = Interval::at(Float { mantissa: twos.clone(), exponent: 0 });
        let part = scale.multiply(&whole, &log)?;
        let rest = scale.subtract(&point, &part)?;
        // Halved often enough, and squared as often in the end.
        let halvings = rest.height().saturating_sub(SMALL).max(0);
        let rest = rest.times_bit(halvings.saturating_neg());
        let mut sum = Interval::from(1);
        let mut term = Interval::from(1);
        let mut divisor = 0_u32;
        let mut value = loop {
            divisor = divisor.saturating_add(1);
            let product = scale.multiply(&term, &rest)?;
            term = scale.divide_small(&product, divisor)?;
            if scale.is_done(&term, &sum) {
                break scale.with_rest(&sum, &term)?;
            }
            sum = scale.add(&sum, &term)?;
        };
        for _ in 0..halvings {
            value = scale.multiply(&value, &value)?;
        }
        let size = twos.size.to_u64().and_then(|size| i64::try_from(size).ok());
        let exponent = match (size, twos.is_negative) {
            (Some(size), false) => size,
            (Some(size), true) => size.saturating_neg(),
            (None, true) => return Err(Error::TooSmall),
            (None, false) => return Err(Error::TooLarge),
        };
        self.rounded(value.times_bit(exponent))
    }

    /// The natural logarithm.
    pub(crate) fn log(&mut self, of: &Interval) -> Result<Interval, Error> {
        if !of.is_above_zero() {
            return Err(Error::Undecided);
        }
        let low = self.log_at(&of.low)?;
        if of.low == of.high {
            return Ok(low);
        }
        Ok(Interval { low: low.low, high: self.log_at(&of.high)?.high })
    }

    fn log_at(&mut self, of: &Float) -> Result<Interval, Error> {
        let one = Float::from(1);
        if *of == one {
            return Ok(Interval::from(0));
        }
        // 2^twos times something from 3/4 up to 3/2, so that near 1 there are no twos to take off again.
        let height = of.height();
        let part = of.times_bit(height.saturating_neg());
        let three_quarters = Float::from(3).times_bit(-2);
        let (twos, part) = if part < three_quarters {
            (height.saturating_sub(1), part.times_bit(1))
        } else {
            (height, part)
        };
        let mut scale = self.finer(SPARE);
        // The logarithm of a root is half of it: near enough to 1, the series is short.
        let mut part = Interval::at(part);
        let mut roots = 0_i64;
        let one = Interval::from(1);
        let mut above = scale.subtract(&part, &one)?;
        while above.height() > SMALL {
            // What is near 1 loses a bit each time it gets nearer: fewer than SPARE in all.
            part = scale.finer(SPARE).root(&part, 2)?;
            above = scale.finer(SPARE).subtract(&part, &one)?;
            roots = roots.saturating_add(1);
        }
        let sum = scale.add(&part, &one)?;
        let ratio = scale.divide(&above, &sum)?;
        let arc = scale.arc(&ratio, true)?.times_bit(roots.saturating_add(1));
        let log = scale.log_of_2()?;
        let whole = scale.multiply(&Interval::from(twos), &log)?;
        let sum = scale.add(&whole, &arc)?;
        self.rounded(sum)
    }

    /// The inverse tangent of something small, or the hyperbolic one.
    fn arc(&mut self, of: &Interval, is_hyperbolic: bool) -> Result<Interval, Error> {
        let square = self.raise(of, 2)?;
        let mut power = of.clone();
        let mut sum = of.clone();
        let mut divisor = 1_u32;
        let mut is_less = false;
        if of.is_nothing() {
            return Ok(Interval::from(0));
        }
        // Measured against the argument itself, which may be tiny.
        let end = of.height().saturating_sub(signed(self.precision));
        loop {
            power = self.multiply(&power, &square)?;
            divisor = divisor.saturating_add(2);
            is_less = !is_less && !is_hyperbolic;
            let term = self.divide_small(&power, divisor)?;
            if term.height() < end {
                return self.with_rest(&sum, &term);
            }
            sum = if is_less { self.subtract(&sum, &term)? } else { self.add(&sum, &term)? };
        }
    }

    /// The inverse tangent, in radians.
    pub(crate) fn arc_tangent(&mut self, of: &Interval) -> Result<Interval, Error> {
        let low = self.arc_tangent_at(&of.low)?;
        if of.low == of.high {
            return Ok(low);
        }
        Ok(Interval { low: low.low, high: self.arc_tangent_at(&of.high)?.high })
    }

    fn arc_tangent_at(&mut self, of: &Float) -> Result<Interval, Error> {
        if of.is_zero() {
            return Ok(Interval::from(0));
        }
        if of.is_negative() {
            return Ok(self.arc_tangent_at(&of.negated())?.negated());
        }
        let one = Interval::from(1);
        let mut scale = self.finer(SPARE);
        let is_steep = *of > Float::from(1);
        let point = Interval::at(of.clone());
        let mut part = if is_steep { scale.divide(&one, &point)? } else { point };
        // Half the angle has the tangent t / (1 + root of (1 + t^2)).
        let mut halvings = 0_i64;
        while part.height() > SMALL {
            let square = scale.raise(&part, 2)?;
            let sum = scale.add(&square, &one)?;
            let root = scale.root(&sum, 2)?;
            let below = scale.add(&root, &one)?;
            part = scale.divide(&part, &below)?;
            halvings = halvings.saturating_add(1);
        }
        let arc = scale.arc(&part, false)?.times_bit(halvings);
        let arc = if is_steep {
            let quarter = scale.pi()?.times_bit(-1);
            scale.subtract(&quarter, &arc)?
        } else {
            arc
        };
        self.rounded(arc)
    }

    /// The inverse sine, in radians. What may be outside of -1 to 1 is undecided.
    pub(crate) fn arc_sine(&mut self, of: &Interval) -> Result<Interval, Error> {
        let (least, most) = (Float::from(-1), Float::from(1));
        if of.high < least || of.low > most {
            return Err(Error::Undefined(crate::value::OUTSIDE));
        }
        if of.low < least || of.high > most {
            return Err(Error::Undecided);
        }
        let low = self.arc_sine_at(&of.low)?;
        if of.low == of.high {
            return Ok(low);
        }
        Ok(Interval { low: low.low, high: self.arc_sine_at(&of.high)?.high })
    }

    fn arc_sine_at(&mut self, of: &Float) -> Result<Interval, Error> {
        // Twice the angle whose tangent is x / (1 + root of (1 - x^2)).
        let mut scale = self.finer(SPARE);
        let (one, point) = (Interval::from(1), Interval::at(of.clone()));
        // (1 - x)(1 + x), which keeps its bits near 1.
        let (less, more) = (scale.subtract(&one, &point)?, scale.add(&one, &point)?);
        let product = scale.multiply(&less, &more)?;
        let root = scale.root(&product, 2)?;
        let below = scale.add(&one, &root)?;
        let tangent = scale.divide(&point, &below)?;
        let angle = scale.arc_tangent(&tangent)?.times_bit(1);
        self.rounded(angle)
    }

    /// The sine and the cosine of an angle in radians.
    pub(crate) fn sine_and_cosine(&mut self, of: &Interval) -> Result<(Interval, Interval), Error> {
        let height = of.height().max(0);
        if height > MOST_TURNS {
            return Err(Error::Undecided);
        }
        let mut scale = self.finer(SPARE.saturating_add(height.unsigned_abs()));
        let quarter = scale.pi()?.times_bit(-1);
        // How many quarter turns to take off: any whole number near.
        let middle = scale.add(&of.clone(), &quarter.times_bit(-1))?;
        let quarters = scale.divide(&middle, &quarter)?.low.floor(scale.precision)?;
        let whole = Interval::at(Float { mantissa: quarters.clone(), exponent: 0 });
        let turned = scale.multiply(&whole, &quarter)?;
        let rest = scale.subtract(of, &turned)?;
        if rest.height() > 1 {
            // The bounds are too far apart to say anything.
            return Err(Error::Undecided);
        }
        let square = scale.raise(&rest, 2)?;
        let sine = scale.wave(&square, &rest, 1)?;
        let cosine = scale.wave(&square, &Interval::from(1), 0)?;
        // The last two bits of a negative number are those of its complement.
        let last_two = quarters.size.bits_below(2);
        let turn = if quarters.is_negative { 4_u32.wrapping_sub(last_two) & 3 } else { last_two };
        let (sine, cosine) = match turn {
            0 => (sine, cosine),
            1 => (cosine, sine.negated()),
            2 => (sine.negated(), cosine.negated()),
            _ => (cosine.negated(), sine),
        };
        Ok((self.rounded(sine.within(-1, 1))?, self.rounded(cosine.within(-1, 1))?))
    }

    /// The series of the sine, from the angle itself and 1, or of the cosine, from 1 and 0.
    fn wave(&mut self, square: &Interval, first: &Interval, from: u32) -> Result<Interval, Error> {
        let mut term = first.clone();
        let mut sum = first.clone();
        let mut factor = from;
        let end = first.height().saturating_sub(signed(self.precision));
        loop {
            let product = self.multiply(&term, square)?;
            let (next, last) = (factor.saturating_add(1), factor.saturating_add(2));
            term = self.divide_small(&product, next.saturating_mul(last))?.negated();
            factor = last;
            if term.is_nothing() || term.height() < end {
                return self.with_rest(&sum, &term);
            }
            sum = self.add(&sum, &term)?;
        }
    }
}

fn signed(bits: u64) -> i64 {
    i64::try_from(bits).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::Work;

    #[test]
    fn the_rest_is_as_large_as_its_last_term_twice() {
        let scale = &mut Scale { precision: 64, work: &mut Work::default() };
        let term = Interval::from(-1).times_bit(-10);
        let sum = scale.with_rest(&Interval::from(1), &term).unwrap();
        let (low, high) = (Float::from(511).times_bit(-9), Float::from(513).times_bit(-9));
        assert!(sum.low <= low && sum.high >= high);
    }

    /// With few bits and with many: the closer bounds have to lie within the wider ones, as the true value is in both.
    #[test]
    fn what_is_left_out_of_a_series_is_in_the_bounds() {
        let work = &mut Work::default();
        let third = crate::ratio::Ratio::of(1, 3);
        for bits in 20_i64..90 {
            let bounds = |precision| {
                // Nothing of a finer try may be used again.
                let scale = &mut Scale { precision, work: &mut work.clone() };
                let of = scale.ratio(&third).unwrap();
                let shifted = scale.add(&of, &Interval::from(bits)).unwrap();
                let (sine, cosine) = scale.sine_and_cosine(&shifted).unwrap();
                let small = of.times_bit(-9);
                [
                    scale.pi().unwrap(),
                    scale.exp(&shifted).unwrap(),
                    scale.log(&shifted).unwrap(),
                    scale.arc_tangent(&shifted).unwrap(),
                    scale.arc_sine(&of).unwrap(),
                    sine,
                    cosine,
                    // Without the spare bits of the functions around them.
                    scale.arc(&small, false).unwrap(),
                    scale.arc(&small, true).unwrap(),
                    scale.wave(&small, &Interval::from(1), 0).unwrap(),
                    scale.arc_of_inverse(5, false).unwrap(),
                    scale.arc_of_inverse(5, true).unwrap(),
                ]
            };
            let wide = bounds(bits.unsigned_abs());
            let close = bounds(400);
            for (at, (wide, close)) in wide.iter().zip(&close).enumerate() {
                assert!(wide.low <= close.low && close.high <= wide.high, "{at} at {bits} bits");
            }
        }
    }
}
