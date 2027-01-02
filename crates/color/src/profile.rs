//! Reading a profile (ICC.1:2022, and the versions before it). Everything in it is a stranger's: each place and count is
//! checked, and whatever is not understood makes the whole unread, since half a profile would give wrong colours.

use crate::curve::{Curve, SRGB, STRAIGHT, power};
use crate::matrix::{D50, Matrix, of_primaries};
use crate::table::{Grid, MOST, Meaning, Table, from_lab, to_lab};

/// Why a profile cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It is not as the specification has it.
    Damaged,
    /// It may be sound, and is of a kind that is not read here.
    Unsupported,
    /// There is no memory for its tables.
    OutOfMemory,
}

/// What the numbers of a pixel are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grey,
    Rgb,
    /// Cyan, magenta, yellow and black, where the most is all of the ink.
    Inks,
}

impl Kind {
    /// How many numbers a pixel has.
    #[must_use]
    pub fn count(self) -> usize {
        match self {
            Self::Grey => 1,
            Self::Rgb => 3,
            Self::Inks => 4,
        }
    }
}

#[derive(Debug)]
pub(crate) enum Model {
    /// How light each grey is.
    Grey {
        curve: Curve,
        is_lab: bool,
    },
    /// Light of three colours, and these in X, Y and Z, as columns.
    Light([Curve; 3], Matrix),
    Table(Box<Table>),
}

/// What the numbers in a picture mean.
#[derive(Debug)]
pub struct Profile {
    pub(crate) kind: Kind,
    pub(crate) model: Model,
    /// Its black, as X, Y and Z: the darkest that a printer, a scanner or a screen has, which becomes sRGB's.
    pub(crate) black: [f64; 3],
}

/// How light is stored, where a picture says so by other means than a profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    Srgb,
    /// To the power of this.
    Power(f64),
}

/// The black of every newer table that is about how things are to look (ICC.1:2022, 6.3.3).
const BEST_BLACK: [f64; 3] = [0.003_36, 0.003_473_1, 0.002_87];

/// The tags of a profile with a matrix and curves (8.3.3).
const SCREEN: [[u8; 4]; 6] = [*b"rXYZ", *b"gXYZ", *b"bXYZ", *b"rTRC", *b"gTRC", *b"bTRC"];

/// Where in the file the list of tags begins (7.2, 7.3.1).
const LIST: usize = 128;
/// An entry of that list: the tag, where it is and how long.
const ENTRY: usize = 12;
/// The most tags that are looked at. Real profiles have some dozens.
const MOST_TAGS: usize = 1024;

impl Profile {
    /// A profile of light with these colours: the x and y of red, green, blue and white. `None` if they cannot be.
    #[must_use]
    pub fn of_primaries(primaries: [[f64; 2]; 4], transfer: Transfer) -> Option<Self> {
        if matches!(transfer, Transfer::Power(own) if !own.is_finite() || own <= 0.0) {
            return None;
        }
        let curve = || match transfer {
            Transfer::Srgb => SRGB,
            Transfer::Power(own) => power(own),
        };
        let model = Model::Light([curve(), curve(), curve()], of_primaries(primaries)?);
        Some(Self { kind: Kind::Rgb, model, black: [0.0; 3] })
    }

    /// Reads an ICC profile for what is seen of a picture: how its colours are to look, and not how they measure, where it
    /// tells these apart.
    ///
    /// # Errors
    /// [`Error`], for a profile that is damaged or of another kind.
    pub fn read(data: &[u8]) -> Result<Self, Error> {
        let data = Bytes(data);
        // The header (7.2): its mark, the version, what the profile is for, and between which colours.
        if data.four(36)? != *b"acsp" {
            return Err(Error::Damaged);
        }
        let is_newer = data.byte(8)? >= 4;
        // Of a display, an input, a printer and a space of colour. The others are not about pictures.
        if !matches!(&data.four(12)?, b"mntr" | b"scnr" | b"prtr" | b"spac") {
            return Err(Error::Unsupported);
        }
        let kind = match &data.four(16)? {
            b"GRAY" => Kind::Grey,
            b"RGB " => Kind::Rgb,
            b"CMYK" => Kind::Inks,
            _ => return Err(Error::Unsupported),
        };
        let is_lab = match &data.four(20)? {
            b"Lab " => true,
            b"XYZ " => false,
            _ => return Err(Error::Unsupported),
        };
        // Tables go before curves where there are both (8.3 to 8.5), and of these the one for how things are to look.
        for (name, is_by_look) in [(b"A2B0", true), (b"A2B1", false)] {
            if let Some(tag) = data.tag(*name)? {
                let table = table(tag, kind, is_lab)?;
                // One that has curves and a matrix too is of a screen or a camera, whose black is its own: Little CMS has it so.
                let has_curves = match kind {
                    Kind::Grey => data.has(&[*b"kTRC"])?,
                    Kind::Rgb => data.has(&SCREEN)?,
                    Kind::Inks => false,
                };
                let is_best = is_by_look && is_newer && !has_curves;
                let model = Model::Table(Box::new(table));
                let black = if is_best { BEST_BLACK } else { model.darkest(kind) };
                return Ok(Self { kind, model, black });
            }
        }
        let needed = |name: &[u8; 4]| data.tag(*name)?.ok_or(Error::Damaged);
        let model = match kind {
            Kind::Grey => Model::Grey { curve: needed(b"kTRC")?.curve(0)?.0, is_lab },
            Kind::Rgb if !is_lab => {
                let curve = |name| Ok(needed(name)?.curve(0)?.0);
                let [[a, b, c], [d, e, f], [g, h, i]] =
                    [needed(b"rXYZ")?.xyz()?, needed(b"gXYZ")?.xyz()?, needed(b"bXYZ")?.xyz()?];
                let curves = [curve(b"rTRC")?, curve(b"gTRC")?, curve(b"bTRC")?];
                Model::Light(curves, [[a, d, g], [b, e, h], [c, f, i]])
            }
            Kind::Rgb | Kind::Inks => return Err(Error::Damaged),
        };
        let black = model.darkest(kind);
        Ok(Self { kind, model, black })
    }

    /// A colour in X, Y and Z with this one's black made none, and white left as it is: for each of the three by how much it is
    /// multiplied, and what is added.
    pub(crate) fn lowering(&self) -> ([f64; 3], [f64; 3]) {
        let [[a, b, c], [x, y, z]] = [D50, self.black];
        let by = |white: f64, black: f64| white / (white - black);
        let by = [by(a, x), by(b, y), by(c, z)];
        let [u, v, w] = by;
        (by, [-x * u, -y * v, -z * w])
    }

    /// What the numbers of a pixel are that this is for.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }
}

impl Model {
    /// The black: all the ink there is, or no light. Its tint goes with it, so that it becomes a black without one.
    fn darkest(&self, kind: Kind) -> [f64; 3] {
        /// The lightest that it can be, of 100, as Little CMS has it. What is lighter is no black, but an odd profile.
        const LIGHTEST: f64 = 50.0;
        let place = if kind == Kind::Inks { [1.0; MOST] } else { [0.0; MOST] };
        let [light, red, yellow] = to_lab(self.at(place));
        let black = from_lab([light.clamp(0.0, LIGHTEST), red, yellow]);
        // Far from white in each of the three, as what is between them is divided by.
        let [x, y, z] = D50;
        let within = |own: f64, white: f64| own.min(white / 2.0);
        let [a, b, c] = black;
        [within(a, x), within(b, y), within(c, z)]
    }

    /// X, Y and Z under D50.
    pub(crate) fn at(&self, place: [f64; MOST]) -> [f64; 3] {
        let [x, y, z, _] = place;
        match self {
            Self::Grey { curve, is_lab: false } => D50.map(|own| own * curve.at(x)),
            Self::Grey { curve, is_lab: true } => from_lab([curve.at(x) * 100.0, 0.0, 0.0]),
            Self::Light([a, b, c], matrix) => {
                crate::matrix::times(*matrix, [a.at(x), b.at(y), c.at(z)])
            }
            Self::Table(table) => {
                let mut place = place;
                for (own, curve) in place.iter_mut().zip(&table.first) {
                    *own = curve.at(*own);
                }
                table.at(place)
            }
        }
    }
}

/// Part of a file. Numbers in it have their highest byte first.
#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn from(self, at: usize) -> Result<Self, Error> {
        self.0.get(at..).map(Self).ok_or(Error::Damaged)
    }

    fn part(self, at: usize, length: usize) -> Result<&'a [u8], Error> {
        self.from(at)?.0.get(..length).ok_or(Error::Damaged)
    }

    fn four(self, at: usize) -> Result<[u8; 4], Error> {
        self.from(at)?.0.first_chunk().copied().ok_or(Error::Damaged)
    }

    fn byte(self, at: usize) -> Result<u8, Error> {
        self.0.get(at).copied().ok_or(Error::Damaged)
    }

    fn short(self, at: usize) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(*self.from(at)?.0.first_chunk().ok_or(Error::Damaged)?))
    }

    /// A number of 32 bits that is a place or a count.
    fn long(self, at: usize) -> Result<usize, Error> {
        usize::try_from(u32::from_be_bytes(self.four(at)?)).map_err(|_too_large| Error::Damaged)
    }

    /// A number with 16 bits behind the point.
    fn fixed(self, at: usize) -> Result<f64, Error> {
        Ok(f64::from(i32::from_be_bytes(self.four(at)?)) / 65_536.0)
    }

    fn tag(self, name: [u8; 4]) -> Result<Option<Self>, Error> {
        let count = self.long(LIST)?;
        if count > MOST_TAGS {
            return Err(Error::Unsupported);
        }
        for number in 0..count {
            let at = number.saturating_mul(ENTRY).saturating_add(LIST + 4);
            if self.four(at)? == name {
                let (start, length) =
                    (self.long(at.saturating_add(4))?, self.long(at.saturating_add(8))?);
                return self.part(start, length).map(|own| Some(Self(own)));
            }
        }
        Ok(None)
    }

    /// Whether it has all of these tags.
    fn has(self, names: &[[u8; 4]]) -> Result<bool, Error> {
        for name in names {
            if self.tag(*name)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Three numbers as `XYZType` has them (10.31).
    fn xyz(self) -> Result<[f64; 3], Error> {
        if self.four(0)? != *b"XYZ " {
            return Err(Error::Damaged);
        }
        Ok([self.fixed(8)?, self.fixed(12)?, self.fixed(16)?])
    }

    /// The curve at a place, of either type (10.6 and 10.18), and its length.
    fn curve(self, at: usize) -> Result<(Curve, usize), Error> {
        let own = self.from(at)?;
        match &own.four(0)? {
            b"curv" => {
                let count = own.long(8)?;
                let length = count.checked_mul(2).ok_or(Error::Damaged)?;
                let data = own.part(12, length)?;
                let curve = match count {
                    0 => STRAIGHT,
                    // A power, with 8 bits behind the point.
                    1 => power(f64::from(own.short(12)?) / 256.0),
                    _ => Curve::Points(numbers(data, true)?),
                };
                Ok((curve, length.saturating_add(12)))
            }
            b"para" => {
                let fixed = |number: usize| own.fixed(number.saturating_mul(4).saturating_add(12));
                let g = fixed(0)?;
                // Each with its length: twelve bytes, and four for each number.
                let (curve, length) = match own.short(8)? {
                    0 => (power(g), 16),
                    kind @ (1 | 2) => {
                        let (a, b) = (fixed(1)?, fixed(2)?);
                        // Below where the power begins, it is what is added, or nothing.
                        let e = if kind == 2 { fixed(3)? } else { 0.0 };
                        let length = if kind == 2 { 28 } else { 24 };
                        (Curve::Power { g, a, b, c: 0.0, d: -b / a, e, f: e }, length)
                    }
                    kind @ (3 | 4) => {
                        let (a, b, c, d) = (fixed(1)?, fixed(2)?, fixed(3)?, fixed(4)?);
                        let (e, f) = if kind == 4 { (fixed(5)?, fixed(6)?) } else { (0.0, 0.0) };
                        (Curve::Power { g, a, b, c, d, e, f }, if kind == 4 { 40 } else { 32 })
                    }
                    _ => return Err(Error::Unsupported),
                };
                Ok((curve, length))
            }
            _ => Err(Error::Unsupported),
        }
    }

    /// So many curves, one behind another, each beginning at a multiple of four.
    fn curves(self, at: usize, count: usize) -> Result<Vec<Curve>, Error> {
        let mut at = at;
        (0..count)
            .map(|_| {
                let (curve, length) = self.curve(at)?;
                at = at.saturating_add(length).checked_next_multiple_of(4).ok_or(Error::Damaged)?;
                Ok(curve)
            })
            .collect()
    }
}

/// Numbers of one byte or two, as parts of the most.
fn numbers(data: &[u8], is_wide: bool) -> Result<Vec<f32>, Error> {
    let mut all = Vec::new();
    let count = if is_wide { data.len() / 2 } else { data.len() };
    all.try_reserve_exact(count).map_err(|_too_much| Error::OutOfMemory)?;
    if is_wide {
        let (pairs, _) = data.as_chunks::<2>();
        all.extend(pairs.iter().map(|own| f32::from(u16::from_be_bytes(*own)) / 65_535.0));
    } else {
        all.extend(data.iter().map(|own| f32::from(*own) / 255.0));
    }
    Ok(all)
}

/// How many numbers a grid has, three for each crossing.
fn size(sides: &[usize]) -> Result<usize, Error> {
    // With one crossing there is nothing to be between.
    if sides.iter().any(|side| *side < 2) {
        return Err(Error::Damaged);
    }
    sides.iter().try_fold(3_usize, |all, side| all.checked_mul(*side)).ok_or(Error::Damaged)
}

fn three(curves: Vec<Curve>) -> Result<[Curve; 3], Error> {
    curves.try_into().map_err(|_other| Error::Damaged)
}

fn table(tag: Bytes<'_>, kind: Kind, is_lab: bool) -> Result<Table, Error> {
    let name = tag.four(0)?;
    let count = kind.count();
    // How many numbers go in, and how many come out.
    if usize::from(tag.byte(8)?) != count || tag.byte(9)? != 3 {
        return Err(Error::Damaged);
    }
    let meaning = match (is_lab, &name) {
        (false, _) => Meaning::Xyz,
        (true, b"mft2") => Meaning::OldLab,
        (true, _) => Meaning::Lab,
    };
    if name == *b"mAB " {
        return newer(tag, count, meaning);
    }
    // Both older types (10.10 and 10.11) have a matrix that is for X, Y and Z going in alone, and then curves, a grid of as
    // many crossings each way, and curves, all in numbers of one length.
    let (is_wide, start, first, last) = match &name {
        b"mft1" => (false, 48, 256, 256),
        b"mft2" => (true, 52, usize::from(tag.short(48)?), usize::from(tag.short(50)?)),
        _ => return Err(Error::Unsupported),
    };
    if first < 2 || last < 2 {
        return Err(Error::Damaged);
    }
    let sides = [usize::from(tag.byte(10)?); MOST];
    let sides = sides.get(..count).ok_or(Error::Damaged)?;
    let mut at = start;
    let mut next = |count: usize| {
        let length = if is_wide { count.checked_mul(2) } else { Some(count) };
        let length = length.ok_or(Error::Damaged)?;
        let own = numbers(tag.part(at, length)?, is_wide);
        at = at.saturating_add(length);
        own
    };
    let mut curves = |count: usize, length: usize| {
        (0..count).map(|_| next(length).map(Curve::Points)).collect::<Result<Vec<_>, _>>()
    };
    let first = curves(count, first)?;
    let colours = curves(1, size(sides)?)?;
    let last = three(curves(3, last)?)?;
    let Some(Curve::Points(colours)) = colours.into_iter().next() else {
        return Err(Error::Damaged);
    };
    let grid = Some(Grid::new(sides, colours).ok_or(Error::Damaged)?);
    Ok(Table { first, grid, middle: None, last, meaning })
}

/// The type `lutAToBType` (10.12), of which most parts may be missing.
fn newer(tag: Bytes<'_>, count: usize, meaning: Meaning) -> Result<Table, Error> {
    let place = |at: usize| tag.long(at).map(|own| Some(own).filter(|own| *own > 0));
    let last = three(tag.curves(place(12)?.ok_or(Error::Damaged)?, 3)?)?;
    let matrix = place(16)?;
    let middle = match (matrix, place(20)?) {
        (None, None) => None,
        (matrix, curves) => {
            let curves = match curves {
                Some(at) => three(tag.curves(at, 3)?)?,
                None => [STRAIGHT; 3],
            };
            let mut numbers = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
            if let Some(at) = matrix {
                for (number, own) in numbers.iter_mut().enumerate() {
                    *own = tag.fixed(number.saturating_mul(4).saturating_add(at))?;
                }
            }
            let [a, b, c, d, e, f, g, h, i, x, y, z] = numbers;
            Some((curves, [[a, b, c], [d, e, f], [g, h, i]], [x, y, z]))
        }
    };
    let Some(at) = place(24)? else {
        // Without a grid nothing makes three numbers of others.
        if count != 3 {
            return Err(Error::Damaged);
        }
        return Ok(Table { first: vec![], grid: None, middle, last, meaning });
    };
    let mut sides = [0; MOST];
    for (side, own) in sides.iter_mut().zip(tag.part(at, count)?) {
        *side = usize::from(*own);
    }
    let sides = sides.get(..count).ok_or(Error::Damaged)?;
    let is_wide = match tag.byte(at.saturating_add(16))? {
        1 => false,
        2 => true,
        _ => return Err(Error::Damaged),
    };
    let length = size(sides)?.checked_mul(if is_wide { 2 } else { 1 }).ok_or(Error::Damaged)?;
    let colours = numbers(tag.part(at.saturating_add(20), length)?, is_wide)?;
    let first = match place(28)? {
        Some(at) => tag.curves(at, count)?,
        None => vec![],
    };
    let grid = Some(Grid::new(sides, colours).ok_or(Error::Damaged)?);
    Ok(Table { first, grid, middle, last, meaning })
}
