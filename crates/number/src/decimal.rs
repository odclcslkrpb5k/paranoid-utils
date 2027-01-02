//! What is shown of a number: every digit of it if they are few, and else the nearest number with `DIGITS` digits.

use crate::bounds::{Float, Interval, Scale};
use crate::natural::Natural;
use crate::ratio::{Integer, Ratio};
use crate::value::{LAST, Value};
use crate::work::{Error, Work};

/// Of an exact answer this many digits are all shown: as many as a narrow window has room for.
const EXACT_DIGITS: u32 = 30;

/// Else this many, as the nearest: more than any measurement has, and beyond the 17 of ordinary programs.
const DIGITS: u32 = 20;

/// Two bounds whose difference is below 2 to this power, where the last digit shown is 1, are one number for all that is shown: a
/// tie that closer bounds won't decide either.
const NOTHING: i64 = -64;

/// Numbers below 0.000001 are written with an exponent.
const LEAST_PLACE: i64 = -6;

/// log10(2) in units of 10^-18, for the place of a first digit: right for every exponent of a `Float`.
const LOG_2: i128 = 301_029_995_663_981_195;
const LOG_UNIT: i128 = 1_000_000_000_000_000_000;

/// A number as it is shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Decimal {
    /// Digits that can be read back as a number: `-0.25`, `1.5e300`.
    pub text: String,
    /// Whether it is the number itself, and not the nearest with so many digits.
    pub is_exact: bool,
}

/// Digits without a point, and the place of the first: 0 for ones, 1 for tens.
struct Digits {
    digits: String,
    place: i64,
}

impl Value {
    /// # Errors
    /// When its digits can't be told, or it is too much work.
    pub fn decimal_text(&self, work: &mut Work) -> Result<Decimal, Error> {
        if let Some(ratio) = self.ratio() {
            return exact(ratio, work);
        }
        let nearest = self.settled(work, |bounds, scale| {
            if bounds.has_zero() {
                // Zero, as far as anyone can tell: nothing in a quarter of all the digits there are.
                let end = i64::try_from(LAST / 4).unwrap_or(i64::MAX).saturating_neg();
                let is_last = scale.precision >= LAST && bounds.height() < end;
                return Ok(is_last.then(|| Decimal { text: "0".to_owned(), is_exact: false }));
            }
            let shown = nearest(&bounds.size(), scale)?;
            Ok(shown.map(|digits| Decimal {
                text: written(&digits, bounds.is_below_zero(), i64::from(DIGITS)),
                is_exact: false,
            }))
        })?;
        Ok(nearest)
    }
}

/// The place of the first digit of 2 to the power of `exponent`.
fn place(exponent: i64) -> i64 {
    let digits = i128::from(exponent).saturating_mul(LOG_2).div_euclid(LOG_UNIT);
    i64::try_from(digits).unwrap_or(i64::MAX)
}

fn ten_to_the(exponent: u32, work: &mut Work) -> Result<Natural, Error> {
    Natural::from(10).to_the(u64::from(exponent), work)
}

/// The size of a fraction times a power of ten: the whole part, and what is over of the divisor that is given too.
fn scaled(
    ratio: &Ratio,
    exponent: i64,
    work: &mut Work,
) -> Result<(Natural, Natural, Natural), Error> {
    let power = ten_to_the(u32::try_from(exponent.unsigned_abs()).unwrap_or(u32::MAX), work)?;
    let (top, bottom) = if exponent < 0 {
        (ratio.top().size.clone(), ratio.bottom().times(&power, work)?)
    } else {
        (ratio.top().size.times(&power, work)?, ratio.bottom().clone())
    };
    let (whole, rest) = top.divided_by(&bottom, work)?;
    Ok((whole, rest, bottom))
}

/// A size of `count` digits at most: which, and whether nothing is lost.
fn with_digits(ratio: &Ratio, count: u32, work: &mut Work) -> Result<(Digits, bool), Error> {
    let signed = |bits: u64| i64::try_from(bits).unwrap_or(i64::MAX);
    let height = signed(ratio.top().size.bits()).saturating_sub(signed(ratio.bottom().bits()));
    let limit = ten_to_the(count, work)?;
    // The size is above 2^(height - 1). Only ever up from there: 0.9999 is not to be taken for 1 with a digit less.
    let mut place = place(height.saturating_sub(1));
    loop {
        let up = i64::from(count).saturating_sub(1).saturating_sub(place);
        let (whole, rest, bottom) = scaled(ratio, up, work)?;
        let is_up = rest.plus(&rest) >= bottom;
        let nearest = if is_up { whole.plus(&Natural::one()) } else { whole };
        if nearest >= limit {
            place = place.saturating_add(1);
            continue;
        }
        return Ok((Digits { digits: nearest.to_digits(), place }, rest.is_zero()));
    }
}

fn exact(ratio: &Ratio, work: &mut Work) -> Result<Decimal, Error> {
    if ratio.is_zero() {
        return Ok(Decimal { text: "0".to_owned(), is_exact: true });
    }
    let is_negative = ratio.is_negative();
    let (digits, is_exact) = with_digits(ratio, EXACT_DIGITS, work)?;
    if is_exact {
        let text = written(&digits, is_negative, i64::from(EXACT_DIGITS));
        return Ok(Decimal { text, is_exact });
    }
    let (digits, is_exact) = with_digits(ratio, DIGITS, work)?;
    Ok(Decimal { text: written(&digits, is_negative, i64::from(DIGITS)), is_exact })
}

/// The digits that both ends of `size` are nearest to, if they are the same.
fn nearest(size: &Interval, scale: &mut Scale<'_>) -> Result<Option<Digits>, Error> {
    let limit = ten_to_the(DIGITS, scale.work)?;
    // As in `with_digits`.
    let mut place = place(size.low.height().saturating_sub(1));
    loop {
        let up = i64::from(DIGITS).saturating_sub(1).saturating_sub(place);
        let power = scale.raise(&Interval::from(10), up.unsigned_abs())?;
        let moved =
            if up < 0 { scale.divide(size, &power)? } else { scale.multiply(size, &power)? };
        let half = Interval::at(Float::from(1).times_bit(-1));
        let moved = scale.add(&moved, &half)?;
        let most = u64::from(u128::BITS);
        let (low, high) = (moved.low.floor(most)?, moved.high.floor(most)?);
        if low.size >= limit {
            place = place.saturating_add(1);
            continue;
        }
        // On the last try both are as near as can be: the number lies half way between two, as far as anyone can tell, and a
        // half goes away from zero.
        let width = scale.subtract(&Interval::at(moved.high), &Interval::at(moved.low))?;
        let is_near = scale.precision >= LAST && width.height() < NOTHING;
        if low != high && !is_near {
            return Ok(None);
        }
        // 9.99 and a half is 10.0, which has its first digit one place higher.
        let place = if high.size >= limit { place.saturating_add(1) } else { place };
        return Ok(Some(Digits { digits: high.size.to_digits(), place }));
    }
}

/// As people write it. `most` is how many places there may be before the point.
fn written(number: &Digits, is_negative: bool, most: i64) -> String {
    let digits = number.digits.trim_end_matches('0');
    let sign = if is_negative { "-" } else { "" };
    let after = usize::try_from(number.place.saturating_add(1)).unwrap_or_default();
    if number.place >= most || number.place < LEAST_PLACE {
        let (first, rest) = digits.split_at_checked(1).unwrap_or((digits, ""));
        let point = if rest.is_empty() { "" } else { "." };
        return format!("{sign}{first}{point}{rest}e{}", number.place);
    }
    if number.place < 0 {
        let zeros = usize::try_from(number.place.saturating_neg().saturating_sub(1));
        return format!("{sign}0.{}{digits}", "0".repeat(zeros.unwrap_or_default()));
    }
    match digits.split_at_checked(after) {
        Some((whole, "")) => format!("{sign}{whole}"),
        Some((whole, rest)) => format!("{sign}{whole}.{rest}"),
        None => format!("{sign}{digits:0<after$}"),
    }
}
