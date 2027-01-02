//! Curves that one number goes through.

/// From 0 to 1, to 0 to 1.
#[derive(Debug)]
pub(crate) enum Curve {
    /// Values at even distances, with straight lines between them. Two at least.
    Points(Vec<f32>),
    /// `(a x + b) ^ g + e` from `d` on, and `c x + f` below.
    Power { g: f64, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64 },
}

/// What is left alone.
pub(crate) const STRAIGHT: Curve = power(1.0);

pub(crate) const fn power(g: f64) -> Curve {
    Curve::Power { g, a: 1.0, b: 0.0, c: 0.0, d: 0.0, e: 0.0, f: 0.0 }
}

/// From sRGB's samples to light (IEC 61966-2-1, as ICC's own profiles of it have it).
pub(crate) const SRGB: Curve = Curve::Power {
    g: 2.4,
    a: 1.0 / 1.055,
    b: 0.055 / 1.055,
    c: 1.0 / 12.92,
    d: 0.040_45,
    e: 0.0,
    f: 0.0,
};

impl Curve {
    pub(crate) fn at(&self, x: f64) -> f64 {
        let x = within(x);
        within(match self {
            Self::Points(points) => {
                let steps = points.len().saturating_sub(1);
                let (place, part) = split(x, steps);
                let point = |at: usize| points.get(at).copied().map_or(0.0, f64::from);
                let (own, next) = (point(place), point(place.saturating_add(1)));
                own + (next - own) * part
            }
            Self::Power { g, a, b, c, d, e, f } => {
                if x >= *d {
                    (a * x + b).max(0.0).powf(*g) + e
                } else {
                    c * x + f
                }
            }
        })
    }
}

/// From 0 to 1. What is no number is 0.
pub(crate) fn within(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// In which of so many steps `x` is, which is from 0 to 1, and how far in it. 1 is at the end of the last.
pub(crate) fn split(x: f64, steps: usize) -> (usize, f64) {
    let steps_as_u32 = u32::try_from(steps).unwrap_or(u32::MAX);
    let place = within(x) * f64::from(steps_as_u32);
    let whole = floor(place).min(steps_as_u32.saturating_sub(1));
    (usize::try_from(whole).unwrap_or(0), place - f64::from(whole))
}

/// The whole part of a number that is not below 0.
pub(crate) fn floor(x: f64) -> u32 {
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cut off is what is wanted, and `as` takes what is too large for the most and what is no number for 0"
    )]
    let whole = x as u32;
    whole
}

/// A number in half the bits, for tables that are large.
pub(crate) fn short(x: f64) -> f32 {
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "to the nearest there is, and its error, a part in 16 million, is far below a level of 16 bits"
    )]
    let own = x as f32;
    own
}
