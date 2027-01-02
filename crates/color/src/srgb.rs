//! Colours as sRGB has them.

use crate::curve::{floor, short, within};
use crate::matrix::{Matrix, after, diagonal, of_primaries, times, undone};
use crate::profile::{Error, Kind, Model, Profile};
use crate::table::MOST;

/// The x and y of sRGB's red, green, blue and white (IEC 61966-2-1).
pub const PRIMARIES: [[f64; 2]; 4] = [[0.64, 0.33], [0.3, 0.6], [0.15, 0.06], [0.3127, 0.329]];

/// How far light may be below none, or beyond the most, before a colour counts as one that sRGB does not reach: half a level of 8
/// bits, which is this much where the curve is steepest, and where it is flattest.
const TOLERANCE: (f64, f64) = (0.5 / 255.0 / 12.92, 0.5 / 255.0 / 0.4396);

/// Steps of light in the table for 8 bits: so many that none of them has more than one change of level in it, as the steepest part of
/// the curve has 3295 levels for all of the light.
const STEPS: u32 = 1 << 13;

/// From light to the samples of sRGB, both from 0 to 1.
fn stored(light: f64) -> f64 {
    let light = within(light);
    if light <= 0.003_130_8 { light * 12.92 } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 }
}

/// The light at which a sample is rounded up to this one rather than down to the one below.
fn light_below(sample: u32, most: f64) -> f64 {
    let stored = (f64::from(sample) - 0.5) / most;
    if stored <= 0.040_45 { stored / 12.92 } else { ((stored + 0.055) / 1.055).powf(2.4) }
}

/// What makes samples of light.
#[derive(Debug)]
enum Storing {
    /// The sample at the beginning of each of [`STEPS`], and the light at which the next one begins.
    Steps(Vec<(u16, f32)>),
    /// Worked out each time. A table would have to be as long as the picture is fine.
    Worked,
}

#[derive(Debug)]
enum Way {
    /// The sample for each grey.
    Greys(Vec<u16>),
    /// How much red, green and blue light each sample gives, for each of the three numbers of a pixel.
    /// And how much there is in any case.
    Shares([Vec<[f32; 3]>; 3], [f32; 3]),
    /// The numbers of each pixel behind the first curves, and the rest.
    Table([Vec<f32>; MOST]),
}

/// Makes the pixels of one profile into those of sRGB.
#[derive(Debug)]
pub struct Converter<'a> {
    profile: &'a Profile,
    /// The most that a sample can be.
    most: u16,
    way: Way,
    storing: Storing,
    from_xyz: Matrix,
    added: [f64; 3],
    /// The pixel before, and what became of it: most are as the one before.
    last: Option<([u16; MOST], [u16; 3])>,
    is_clipped: bool,
}

impl<'a> Converter<'a> {
    /// For pixels whose samples go up to `most`, which is 255 or 65535.
    ///
    /// # Errors
    /// [`Error::OutOfMemory`].
    pub fn new(profile: &'a Profile, most: u16) -> Result<Self, Error> {
        let from_xyz = of_primaries(PRIMARIES).and_then(undone).ok_or(Error::Unsupported)?;
        let of_srgb = from_xyz;
        let part = |sample: u16| f64::from(sample) / f64::from(most);
        let storing = if most > u16::from(u8::MAX) {
            Storing::Worked
        } else {
            let start = |step: u32| {
                let sample = rounded(stored(f64::from(step) / f64::from(STEPS)), most);
                let next = u32::from(sample).saturating_add(1);
                let is_last = sample == most;
                let begins = if is_last { f64::INFINITY } else { light_below(next, most.into()) };
                (sample, short(begins))
            };
            Storing::Steps(list(0..=STEPS, start)?)
        };
        // What is done to all of its colours, in one matrix, and what is added to light then.
        let (by, added) = profile.lowering();
        let from_xyz = after(from_xyz, diagonal(by));
        let added = times(of_srgb, added);
        let way = match &profile.model {
            Model::Light(curves, matrix) => {
                let [[a, b, c], [d, e, f], [g, h, i]] = after(from_xyz, *matrix);
                let [one, two, three] = curves;
                let shares = |curve: &crate::curve::Curve, colour: [f64; 3]| {
                    list(0..=most, |sample| {
                        let light = curve.at(part(sample));
                        colour.map(|own| short(own * light))
                    })
                };
                let shares =
                    [shares(one, [a, d, g])?, shares(two, [b, e, h])?, shares(three, [c, f, i])?];
                Way::Shares(shares, added.map(short))
            }
            model if profile.kind == Kind::Grey => Way::Greys(list(0..=most, |sample| {
                // Its Y is how light it is.
                let [_, light, _] = model.at([part(sample), 0.0, 0.0, 0.0]);
                let ([_, by, _], [_, more, _]) = profile.lowering();
                let light = light * by + more;
                rounded(stored(light), most)
            })?),
            Model::Table(table) => {
                let mut curves = table.first.iter();
                let mut next = || {
                    let curve = curves.next();
                    let at = |sample| curve.map_or(part(sample), |own| own.at(part(sample)));
                    list(0..=most, |sample| short(at(sample)))
                };
                Way::Table([next()?, next()?, next()?, next()?])
            }
            Model::Grey { .. } => return Err(Error::Unsupported),
        };
        Ok(Self { profile, most, way, storing, from_xyz, added, last: None, is_clipped: false })
    }

    /// What the numbers of a pixel are.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.profile.kind
    }

    /// Whether any colour so far was one that sRGB does not reach.
    #[must_use]
    pub fn is_clipped(&self) -> bool {
        self.is_clipped
    }

    /// A pixel's red, green and blue. It has as many samples as its [`Kind`] says, and the rest are not looked at. Of a grey all
    /// three are the same.
    pub fn convert(&mut self, pixel: [u16; MOST]) -> [u16; 3] {
        if let Some((own, colour)) = self.last
            && own == pixel
        {
            return colour;
        }
        let colour = self.converted(pixel);
        self.last = Some((pixel, colour));
        colour
    }

    /// The same of a pixel that nobody sees, whose colour does not count for [`Converter::is_clipped`].
    pub fn convert_unseen(&mut self, pixel: [u16; MOST]) -> [u16; 3] {
        let is_clipped = self.is_clipped;
        let colour = self.convert(pixel);
        self.is_clipped = is_clipped;
        // The next may be the same and be seen.
        self.last = None;
        colour
    }

    fn converted(&mut self, pixel: [u16; MOST]) -> [u16; 3] {
        let places = pixel.map(usize::from);
        let light = match &self.way {
            Way::Greys(greys) => {
                let [grey, ..] = places;
                return [greys.get(grey).copied().unwrap_or(self.most); 3];
            }
            Way::Shares(shares, added) => {
                let mut light = *added;
                for (all, place) in shares.iter().zip(places) {
                    for (sum, own) in
                        light.iter_mut().zip(all.get(place).copied().unwrap_or_default())
                    {
                        *sum += own;
                    }
                }
                light.map(f64::from)
            }
            Way::Table(curves) => {
                let Model::Table(table) = &self.profile.model else { return [0; 3] };
                let mut place = [0.0; MOST];
                for ((own, curve), sample) in place.iter_mut().zip(curves).zip(places) {
                    *own = curve.get(sample).copied().unwrap_or(1.0).into();
                }
                let ([a, b, c], [x, y, z]) = (times(self.from_xyz, table.at(place)), self.added);
                [a + x, b + y, c + z]
            }
        };
        let (below, beyond) = TOLERANCE;
        // Darker than black is black, and no colour.
        let is_black = light.iter().all(|own| *own <= below);
        self.is_clipped |=
            !is_black && light.iter().any(|own| *own < -below || *own > 1.0 + beyond);
        light.map(|own| self.sample(own))
    }

    fn sample(&self, light: f64) -> u16 {
        match &self.storing {
            Storing::Worked => rounded(stored(light), self.most),
            Storing::Steps(steps) => {
                let light = within(light);
                let step = usize::try_from(floor(light * f64::from(STEPS))).unwrap_or(0);
                let (sample, next) = steps.get(step).copied().unwrap_or((self.most, f32::INFINITY));
                sample.saturating_add(u16::from(light >= next.into()))
            }
        }
    }

    /// Whether the profile is sRGB itself but for rounding: then no sample of 8 bits changes by more than one, and the picture is
    /// best left as it is.
    ///
    /// # Errors
    /// [`Error::OutOfMemory`].
    pub fn is_srgb(profile: &Profile) -> Result<bool, Error> {
        /// How far apart the samples are that are tried in each of the three: 16 of them, and black.
        const APART: usize = 17;
        if profile.kind == Kind::Inks {
            return Ok(false);
        }
        let most = u16::from(u8::MAX);
        let mut converter = Converter::new(profile, most)?;
        let mut is_same = |pixel: [u16; MOST]| {
            converter.convert(pixel).iter().zip(pixel).all(|(new, old)| new.abs_diff(old) <= 1)
        };
        let some = || (0..=most).step_by(APART);
        Ok((0..=most).all(|own| is_same([own; MOST]))
            && (profile.kind == Kind::Grey
                || some().all(|a| some().all(|b| some().all(|c| is_same([a, b, c, 0]))))))
    }
}

/// To the nearest sample.
fn rounded(stored: f64, most: u16) -> u16 {
    u16::try_from(floor(within(stored) * f64::from(most) + 0.5)).unwrap_or(most).min(most)
}

/// A list of what `make` makes of each.
fn list<N, T>(all: impl Iterator<Item = N>, make: impl FnMut(N) -> T) -> Result<Vec<T>, Error> {
    let mut whole = Vec::new();
    let (_, most) = all.size_hint();
    whole.try_reserve_exact(most.unwrap_or(0)).map_err(|_too_much| Error::OutOfMemory)?;
    whole.extend(all.map(make));
    Ok(whole)
}
