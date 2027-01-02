//! Whole numbers from zero up, of any length: limbs of 32 bits, the lowest first, the highest never zero.
//!
//! Sums of two products of limbs fit 64 bits, so `wrapping_` below never wraps: it is how the lints are told.

use std::cmp::Ordering;

use crate::work::{DIVISION, Error, STEP, Work};

/// Half of what the processor multiplies into, so that no product is lost.
const LIMB_BITS: u64 = 32;

/// No number gets longer, in bits: 2 MB. Every other limit is far below; this one is for what they forget.
const MOST_BITS: u64 = 1 << 24;

/// Nine digits are the most that fit a limb.
const DIGITS_A_LIMB: usize = 9;
const BILLION: u32 = 1_000_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Natural(Vec<u32>);

fn low(wide: u64) -> u32 {
    let [a, b, c, d, ..] = wide.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

fn high(wide: u64) -> u32 {
    low(wide >> LIMB_BITS)
}

fn wide(high: u32, low: u32) -> u64 {
    (u64::from(high) << LIMB_BITS) | u64::from(low)
}

fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

/// How many limbs `bits` fill, and how many bits are over.
fn limbs(bits: u64) -> (usize, u32) {
    (usize::try_from(bits / LIMB_BITS).unwrap_or(usize::MAX), low(bits % LIMB_BITS))
}

impl From<u64> for Natural {
    fn from(value: u64) -> Self {
        Self(vec![low(value), high(value)]).trimmed()
    }
}

impl Ord for Natural {
    fn cmp(&self, other: &Self) -> Ordering {
        let longer = self.0.len().cmp(&other.0.len());
        longer.then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

impl PartialOrd for Natural {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Natural {
    fn trimmed(mut self) -> Self {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
        self
    }

    pub(crate) fn one() -> Self {
        Self(vec![1])
    }

    /// 2 to the power of `exponent`.
    pub(crate) fn bit(exponent: u64) -> Result<Self, Error> {
        Self::one().shifted_up(exponent)
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn is_one(&self) -> bool {
        self.0 == [1]
    }

    pub(crate) fn is_odd(&self) -> bool {
        self.0.first().is_some_and(|limb| limb & 1 == 1)
    }

    pub(crate) fn to_u64(&self) -> Option<u64> {
        match *self.0.as_slice() {
            [] => Some(0),
            [only] => Some(u64::from(only)),
            [first, second] => Some(wide(second, first)),
            _ => None,
        }
    }

    /// Its last `many` bits, 31 at most.
    pub(crate) fn bits_below(&self, many: u32) -> u32 {
        let mask = 1_u32.checked_shl(many).unwrap_or_default().wrapping_sub(1);
        self.0.first().map_or(0, |limb| limb & mask)
    }

    /// How many bits it has without leading zeros.
    pub(crate) fn bits(&self) -> u64 {
        let empty = self.0.last().map_or(0, |limb| limb.leading_zeros());
        count(self.0.len()).saturating_mul(LIMB_BITS).saturating_sub(u64::from(empty))
    }

    /// How many zeros its bits end in.
    pub(crate) fn even_bits(&self) -> u64 {
        let zeros = self.0.iter().take_while(|&&limb| limb == 0).count();
        let rest = self.0.get(zeros).map_or(0, |limb| limb.trailing_zeros());
        count(zeros).saturating_mul(LIMB_BITS).saturating_add(u64::from(rest))
    }

    pub(crate) fn plus(&self, other: &Self) -> Self {
        let (long, short) =
            if self.0.len() < other.0.len() { (other, self) } else { (self, other) };
        let mut carry = 0;
        let others = short.0.iter().copied().chain(std::iter::repeat(0));
        let mut sum: Vec<u32> = long
            .0
            .iter()
            .zip(others)
            .map(|(&a, b)| {
                let sum = u64::from(a).wrapping_add(u64::from(b)).wrapping_add(carry);
                carry = sum >> LIMB_BITS;
                low(sum)
            })
            .collect();
        sum.push(low(carry));
        Self(sum).trimmed()
    }

    /// The difference, and whether `other` was the larger.
    pub(crate) fn minus(&self, other: &Self) -> (Self, bool) {
        let is_less = self < other;
        let (large, small) = if is_less { (other, self) } else { (self, other) };
        let mut borrow = false;
        let others = small.0.iter().copied().chain(std::iter::repeat(0));
        let rest = large
            .0
            .iter()
            .zip(others)
            .map(|(&a, b)| {
                let (rest, first) = a.overflowing_sub(b);
                let (rest, second) = rest.overflowing_sub(u32::from(borrow));
                borrow = first || second;
                rest
            })
            .collect();
        (Self(rest).trimmed(), is_less)
    }

    pub(crate) fn shifted_up(&self, by: u64) -> Result<Self, Error> {
        if self.is_zero() {
            return Ok(Self::default());
        }
        if self.bits().saturating_add(by) > MOST_BITS {
            return Err(Error::TooLarge);
        }
        let (whole, rest) = limbs(by);
        let mut shifted = vec![0; whole];
        let mut carry = 0;
        for &limb in &self.0 {
            let moved = u64::from(limb) << rest;
            shifted.push(low(moved) | carry);
            carry = high(moved);
        }
        shifted.push(carry);
        Ok(Self(shifted).trimmed())
    }

    /// Divided by 2 to the power of `by`, and whether anything was lost.
    pub(crate) fn shifted_down(&self, by: u64) -> (Self, bool) {
        let (whole, rest) = limbs(by);
        let lost = self.even_bits() < by && !self.is_zero();
        let kept = self.0.get(whole..).unwrap_or_default();
        let above = kept.iter().skip(1).copied().chain(std::iter::once(0));
        let shifted = kept.iter().zip(above).map(|(&limb, next)| low(wide(next, limb) >> rest));
        (Self(shifted.collect()).trimmed(), lost)
    }

    pub(crate) fn times_small(&self, factor: u32) -> Self {
        let mut carry = 0;
        let mut product: Vec<u32> = self
            .0
            .iter()
            .map(|&limb| {
                let product =
                    u64::from(limb).wrapping_mul(u64::from(factor)).wrapping_add(u64::from(carry));
                carry = high(product);
                low(product)
            })
            .collect();
        product.push(carry);
        Self(product).trimmed()
    }

    pub(crate) fn times(&self, other: &Self, work: &mut Work) -> Result<Self, Error> {
        let (ours, others) = (count(self.0.len()), count(other.0.len()));
        work.spend(ours.saturating_mul(others).saturating_add(STEP))?;
        if self.bits().saturating_add(other.bits()) > MOST_BITS {
            return Err(Error::TooLarge);
        }
        let mut product = vec![0_u32; self.0.len().saturating_add(other.0.len())];
        for (at, &factor) in self.0.iter().enumerate() {
            let mut carry = 0;
            let places = product.iter_mut().skip(at);
            for (place, &limb) in places.zip(other.0.iter().chain(std::iter::once(&0))) {
                let sum = u64::from(limb)
                    .wrapping_mul(u64::from(factor))
                    .wrapping_add(u64::from(*place))
                    .wrapping_add(u64::from(carry));
                *place = low(sum);
                carry = high(sum);
            }
        }
        Ok(Self(product).trimmed())
    }

    /// The quotient and the remainder. By zero they are zero and the number itself: callers look before.
    pub(crate) fn divided_by_small(&self, divisor: u32) -> (Self, u32) {
        let mut rest = 0;
        let mut quotient: Vec<u32> = self
            .0
            .iter()
            .rev()
            .map(|&limb| {
                let part = wide(rest, limb);
                rest = low(part.checked_rem(u64::from(divisor)).unwrap_or_default());
                low(part.checked_div(u64::from(divisor)).unwrap_or_default())
            })
            .collect();
        quotient.reverse();
        (Self(quotient).trimmed(), rest)
    }

    /// The quotient and the remainder: Knuth's algorithm D (The Art of Computer Programming, 4.3.1).
    pub(crate) fn divided_by(
        &self,
        divisor: &Self,
        work: &mut Work,
    ) -> Result<(Self, Self), Error> {
        if divisor.is_zero() {
            return Err(Error::DivisionByZero);
        }
        work.spend(STEP)?;
        if self < divisor {
            return Ok((Self::default(), self.clone()));
        }
        if let [only] = *divisor.0.as_slice() {
            work.spend(count(self.0.len()).saturating_mul(DIVISION))?;
            let (quotient, rest) = self.divided_by_small(only);
            return Ok((quotient, Self::from(u64::from(rest))));
        }
        let (ours, others) = (count(self.0.len()), count(divisor.0.len()));
        let rounds = ours.saturating_sub(others).saturating_add(1);
        // Each limb of the quotient takes two divisions, and both numbers are shifted twice.
        let each = others.saturating_add(DIVISION.saturating_mul(2));
        let shifts = ours.saturating_add(others).saturating_mul(2);
        work.spend(rounds.saturating_mul(each).saturating_add(shifts))?;
        // So that the divisor's first bit is set: then a guess from its first two limbs is at most one too high.
        let up = divisor.0.last().map_or(0, |limb| u64::from(limb.leading_zeros()));
        let divisor = divisor.shifted_up(up)?;
        let mut rest = self.shifted_up(up)?.0;
        rest.resize(self.0.len().saturating_add(1), 0);
        let length = divisor.0.len();
        let mut quotient = Vec::new();
        for at in (0..rest.len().saturating_sub(length)).rev() {
            let part = rest.get_mut(at..=at.saturating_add(length)).unwrap_or_default();
            quotient.push(reduce(part, &divisor.0));
        }
        quotient.reverse();
        let (rest, _) = Self(rest).trimmed().shifted_down(up);
        Ok((Self(quotient).trimmed(), rest))
    }

    pub(crate) fn greatest_common_divisor(
        &self,
        other: &Self,
        work: &mut Work,
    ) -> Result<Self, Error> {
        let (mut a, mut b) = (self.clone(), other.clone());
        while !b.is_zero() {
            let (_, rest) = a.divided_by(&b, work)?;
            a = std::mem::replace(&mut b, rest);
        }
        Ok(a)
    }

    pub(crate) fn to_the(&self, mut exponent: u64, work: &mut Work) -> Result<Self, Error> {
        let mut square = self.clone();
        let mut power = Self::one();
        loop {
            if exponent & 1 == 1 {
                power = power.times(&square, work)?;
            }
            exponent >>= 1;
            if exponent == 0 {
                return Ok(power);
            }
            square = square.times(&square, work)?;
        }
    }

    /// The largest number whose `degree`th power is no larger than this, and whether it is the root itself.
    pub(crate) fn root(&self, degree: u32, work: &mut Work) -> Result<(Self, bool), Error> {
        if self.is_zero() || self.is_one() || degree <= 1 {
            return Ok((self.clone(), true));
        }
        let less = degree.saturating_sub(1);
        // Newton's method, from above: it only falls until it is there.
        let mut root = Self::bit(self.bits().div_ceil(u64::from(degree)))?;
        loop {
            let (part, _) = self.divided_by(&root.to_the(u64::from(less), work)?, work)?;
            let (next, _) = root.times_small(less).plus(&part).divided_by_small(degree);
            if next >= root {
                break;
            }
            root = next;
        }
        let is_exact = root.to_the(u64::from(degree), work)? == *self;
        Ok((root, is_exact))
    }

    /// From digits of a base up to 36; anything else among them is left out.
    pub(crate) fn from_digits(digits: &str, base: u32) -> Self {
        // `to_digit` knows no others.
        let base = base.clamp(2, 36);
        let mut number = Self::default();
        for digit in digits.chars().filter_map(|c| c.to_digit(base)) {
            number = number.times_small(base).plus(&Self::from(u64::from(digit)));
        }
        number
    }

    pub(crate) fn to_digits(&self) -> String {
        let mut parts = Vec::new();
        let mut rest = self.clone();
        while !rest.is_zero() {
            let (quotient, part) = rest.divided_by_small(BILLION);
            parts.push(format!("{part:0DIGITS_A_LIMB$}"));
            rest = quotient;
        }
        parts.reverse();
        let digits = parts.concat();
        let trimmed = digits.trim_start_matches('0');
        if trimmed.is_empty() { "0".to_owned() } else { trimmed.to_owned() }
    }
}

/// Takes `divisor` from `part`, one limb longer, as often as it goes, and says how often: less than 2^32 times. The
/// divisor's first bit is set, and it has two limbs or more.
fn reduce(part: &mut [u32], divisor: &[u32]) -> u32 {
    let ([.., third, second, first], [.., after, top]) = (&*part, divisor) else { return 0 };
    let (ahead, top) = (wide(*first, *second), u64::from(*top));
    let mut guess = ahead.checked_div(top).unwrap_or_default();
    let mut over = ahead.checked_rem(top).unwrap_or_default();
    while over >> LIMB_BITS == 0
        && (guess >> LIMB_BITS != 0
            || guess.wrapping_mul(u64::from(*after)) > wide(low(over), *third))
    {
        guess = guess.wrapping_sub(1);
        over = over.wrapping_add(top);
    }
    let mut carry = 0;
    let mut borrow = false;
    for (place, limb) in part.iter_mut().zip(divisor.iter().chain(std::iter::once(&0))) {
        let product = guess.wrapping_mul(u64::from(*limb)).wrapping_add(u64::from(carry));
        carry = high(product);
        let (rest, first) = place.overflowing_sub(low(product));
        let (rest, second) = rest.overflowing_sub(u32::from(borrow));
        borrow = first || second;
        *place = rest;
    }
    if borrow {
        // One too many: once in some two thousand million times.
        guess = guess.wrapping_sub(1);
        let mut carry = 0;
        for (place, limb) in part.iter_mut().zip(divisor.iter().chain(std::iter::once(&0))) {
            let sum = u64::from(*place).wrapping_add(u64::from(*limb)).wrapping_add(carry);
            *place = low(sum);
            carry = sum >> LIMB_BITS;
        }
    }
    low(guess)
}

#[cfg(test)]
#[expect(clippy::arithmetic_side_effects, reason = "helpers of tests, whose failure is the test's")]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    /// Limbs as they are where carries and guesses go wrong, and others.
    fn limb() -> impl Strategy<Value = u32> {
        prop_oneof![Just(0), Just(1), Just(u32::MAX), Just(1 << 31), any::<u32>()]
    }

    fn natural() -> impl Strategy<Value = Natural> {
        vec(limb(), 0..9).prop_map(|limbs| Natural(limbs).trimmed())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4000))]

        #[test]
        fn a_quotient_times_the_divisor_and_the_rest_is_the_number(a in natural(), b in natural()) {
            let work = &mut Work::default();
            prop_assume!(!b.is_zero());
            let (quotient, rest) = a.divided_by(&b, work).unwrap();
            prop_assert!(rest < b);
            prop_assert_eq!(quotient.times(&b, work).unwrap().plus(&rest), a);
        }

        #[test]
        fn short_numbers_are_as_the_processor_has_them(a in any::<u64>(), b in any::<u64>()) {
            let work = &mut Work::default();
            let (x, y) = (Natural::from(a), Natural::from(b));
            let product = u128::from(a) * u128::from(b);
            prop_assert_eq!(x.times(&y, work).unwrap().to_digits(), product.to_string());
            let sum = u128::from(a) + u128::from(b);
            prop_assert_eq!(x.plus(&y).to_digits(), sum.to_string());
            prop_assert_eq!(x.minus(&y), (Natural::from(a.abs_diff(b)), a < b));
            prop_assert_eq!(x.cmp(&y), a.cmp(&b));
            prop_assert_eq!(x.bits(), u64::from(64 - a.leading_zeros()));
            prop_assert_eq!(x.to_u64(), Some(a));
        }

        #[test]
        fn shifts_multiply_and_divide(a in natural(), by in 0_u64..200) {
            let work = &mut Work::default();
            let up = a.shifted_up(by).unwrap();
            prop_assert_eq!(&up, &a.times(&Natural::bit(by).unwrap(), work).unwrap());
            prop_assert_eq!(up.shifted_down(by), (a.clone(), false));
            let (down, lost) = a.shifted_down(by);
            let (quotient, rest) = a.divided_by(&Natural::bit(by).unwrap(), work).unwrap();
            prop_assert_eq!((down, lost), (quotient, !rest.is_zero()));
        }

        #[test]
        fn a_root_is_the_largest_that_fits(a in natural(), degree in 2_u32..9) {
            let work = &mut Work::default();
            let (root, is_exact) = a.root(degree, work).unwrap();
            let power = root.to_the(u64::from(degree), work).unwrap();
            let next = root.plus(&Natural::one()).to_the(u64::from(degree), work).unwrap();
            prop_assert!(power <= a && a < next);
            prop_assert_eq!(is_exact, power == a);
        }

        #[test]
        fn digits_read_back(a in natural()) {
            prop_assert_eq!(Natural::from_digits(&a.to_digits(), 10), a);
        }
    }

    #[test]
    fn a_guess_that_is_one_too_high_is_put_right() {
        // From Hacker's Delight, 9-2: the divisor has to be added back.
        let (a, b) = (Natural(vec![0, 0, 0x8000, 0x7fff]), Natural(vec![1, 0, 0x8000]));
        let (quotient, rest) = a.divided_by(&b, &mut Work::default()).unwrap();
        assert_eq!(quotient, Natural(vec![0xfffe_0000]));
        assert_eq!(rest, Natural(vec![0x0002_0000, 0xffff_ffff, 0x7fff]));
    }

    #[test]
    fn nothing_grows_without_end() {
        assert_eq!(Natural::bit(MOST_BITS), Err(Error::TooLarge));
        let large = Natural::bit(MOST_BITS / 2).unwrap();
        assert_eq!(large.times(&large, &mut Work::new(u64::MAX)), Err(Error::TooLarge));
        assert_eq!(large.times(&large, &mut Work::new(1000)), Err(Error::TooMuchWork));
    }
}
