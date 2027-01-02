//! The other kind of profile: tables measured from a printer or a scanner.

use crate::curve::{Curve, split};
use crate::matrix::{D50, Matrix, times};

/// The most numbers that a pixel here has: four inks.
pub(crate) const MOST: usize = 4;

/// Colours at the crossings of a grid, with one direction for each number of a pixel.
#[derive(Debug)]
pub(crate) struct Grid {
    /// For each direction how many steps there are between crossings, and how far the next crossing is in the list.
    ways: Vec<(usize, usize)>,
    /// Three numbers for each, those of the last direction side by side.
    colours: Vec<f32>,
}

/// How far the next crossing in a direction is in the list, and how near a place is to it: from 0 to 1.
type Way = (usize, f64);

impl Grid {
    /// `sides` is how many crossings there are in each direction, two at least. `None` if the colours are not as many.
    pub(crate) fn new(sides: &[usize], colours: Vec<f32>) -> Option<Self> {
        let mut left = colours.len();
        let mut ways = Vec::new();
        ways.try_reserve_exact(sides.len()).ok()?;
        for side in sides {
            left = left.checked_div(*side)?;
            ways.push((side.checked_sub(1).filter(|steps| *steps > 0)?, left));
        }
        (left == 3).then_some(Self { ways, colours })
    }

    /// The colour at a place, whose numbers are from 0 to 1. Between the crossings it is mixed of those around: of four inks the
    /// first is taken by itself, and in the other three directions, of the four crossings that are corners of the same tetrahedron.
    /// That is how the colour engines in use do it, and greys stay grey.
    fn at(&self, place: [f64; MOST]) -> [f64; 3] {
        // A direction that there is not leads nowhere.
        let mut ways: [Way; MOST] = [(0, 0.0); MOST];
        let mut start = 0_usize;
        for ((way, x), (steps, stride)) in ways.iter_mut().zip(place).zip(&self.ways) {
            let (step, part) = split(x, *steps);
            start = start.saturating_add(step.saturating_mul(*stride));
            *way = (*stride, part);
        }
        let [one, two, three, four] = ways;
        if self.ways.len() < MOST {
            return self.mixed(start, one, two, three);
        }
        let (far, part) = one;
        let [a, b, c] = self.mixed(start, two, three, four);
        let [x, y, z] = self.mixed(start.saturating_add(far), two, three, four);
        [a + (x - a) * part, b + (y - b) * part, c + (z - c) * part]
    }

    /// Goes from a crossing to the next in one direction after the other, the one with the nearest first.
    fn mixed(&self, start: usize, one: Way, two: Way, three: Way) -> [f64; 3] {
        let in_order = |a: Way, b: Way| if b.1 > a.1 { (b, a) } else { (a, b) };
        let (one, two) = in_order(one, two);
        let (two, three) = in_order(two, three);
        let (one, two) = in_order(one, two);
        let (mut at, mut left, mut sum) = (start, 1.0, [0.0; 3]);
        let mut add = |at: usize, share: f64| {
            let colour = self.colours.get(at..).unwrap_or_default();
            for (sum, own) in sum.iter_mut().zip(colour) {
                *sum += f64::from(*own) * share;
            }
        };
        for (stride, part) in [one, two, three] {
            add(at, left - part);
            left = part;
            at = at.saturating_add(stride);
        }
        add(at, left);
        sum
    }
}

/// How the numbers of a colour that a table gives are meant (ICC.1:2022, 6.3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    Xyz,
    Lab,
    /// As in tables of 16 bits of the older kind, where 0xFF00 is the most.
    OldLab,
}

/// What a pixel goes through, in this order.
#[derive(Debug)]
pub(crate) struct Table {
    pub(crate) first: Vec<Curve>,
    pub(crate) grid: Option<Grid>,
    /// Curves, a matrix, and what is added.
    pub(crate) middle: Option<([Curve; 3], Matrix, [f64; 3])>,
    pub(crate) last: [Curve; 3],
    pub(crate) meaning: Meaning,
    /// Its black, as X, Y and Z: the darkest that the printer or scanner has, which becomes the screen's.
    pub(crate) black: [f64; 3],
}

/// X, Y and Z of a colour, from the lightness, and how far it is from green to red and from blue to yellow (ICC.1:2022, annex A).
pub(crate) fn from_lab([l, a, b]: [f64; 3]) -> [f64; 3] {
    /// Where a straight line takes the place of the cube, near black.
    const KNEE: f64 = 6.0 / 29.0;
    let y = (l + 16.0) / 116.0;
    let light = |t: f64| {
        if t > KNEE { t * t * t } else { 3.0 * KNEE * KNEE * (t - 4.0 / 29.0) }
    };
    let [x_white, y_white, z_white] = D50;
    [light(y + a / 500.0) * x_white, light(y) * y_white, light(y - b / 200.0) * z_white]
}

impl Table {
    /// X, Y and Z under D50 of a pixel whose numbers went through the first curves already.
    pub(crate) fn at(&self, place: [f64; MOST]) -> [f64; 3] {
        let [x, y, z, _] = place;
        let mut colour = self.grid.as_ref().map_or([x, y, z], |grid| grid.at(place));
        if let Some((curves, matrix, [a, b, c])) = &self.middle {
            let [x, y, z] = times(*matrix, through(curves, colour));
            colour = [x + a, y + b, z + c];
        }
        let [x, y, z] = through(&self.last, colour);
        let lab = |most: f64| {
            from_lab([x * 100.0 * most, y * 255.0 * most - 128.0, z * 255.0 * most - 128.0])
        };
        let colour = match self.meaning {
            // 1 is 0x8000 of 16 bits.
            Meaning::Xyz => [x, y, z].map(|own| own * (65_535.0 / 32_768.0)),
            Meaning::Lab => lab(1.0),
            Meaning::OldLab => lab(65_535.0 / 65_280.0),
        };
        lowered(colour, self.black)
    }
}

fn through([a, b, c]: &[Curve; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    [a.at(x), b.at(y), c.at(z)]
}

/// A colour with this black made none, and white left as it is.
fn lowered(colour: [f64; 3], black: [f64; 3]) -> [f64; 3] {
    let [[x, y, z], [a, b, c], [u, v, w]] = [colour, black, D50];
    let lower = |own: f64, black: f64, white: f64| (own - black) * white / (white - black);
    [lower(x, a, u), lower(y, b, v), lower(z, c, w)]
}
