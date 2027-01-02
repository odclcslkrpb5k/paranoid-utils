//! A picture between two formats, and what is done to it there.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use paranoid_pixels::{Channels, Deep, Raster, Size};

use crate::fault::{Code, Fault};
use crate::format::is_inks;
use crate::notes::Notes;

/// A sample: 8 bits or 16, where the most is white or wholly opaque.
pub(crate) trait Sample: Copy + Ord + Default + Into<u32> + 'static {
    /// The most there is.
    const MOST: NonZeroU32;
    /// What a sample of 8 bits is multiplied by to be one of these, so that the most stays the most.
    const WIDER: u32;

    /// `own`, or the most if it is more.
    fn of(own: u32) -> Self;

    /// What is left to the most.
    fn rest(self) -> u32 {
        Self::MOST.get().saturating_sub(self.into())
    }

    /// This for a sample of 8 bits.
    fn from_byte(own: u8) -> Self {
        Self::of(u32::from(own).saturating_mul(Self::WIDER))
    }
}

impl Sample for u8 {
    /// All eight bits.
    const MOST: NonZeroU32 = NonZeroU32::new(0xff).unwrap();
    /// It is one already.
    const WIDER: u32 = 1;

    fn of(own: u32) -> Self {
        Self::try_from(own).unwrap_or(Self::MAX)
    }
}

impl Sample for u16 {
    /// All sixteen bits.
    const MOST: NonZeroU32 = NonZeroU32::new(0xffff).unwrap();
    /// 65535 / 255.
    const WIDER: u32 = 0x101;

    fn of(own: u32) -> Self {
        Self::try_from(own).unwrap_or(Self::MAX)
    }
}

/// Pixels of either kind of sample, for what is done to both alike.
pub(crate) trait Pixmap: Sized {
    type Sample: Sample;

    fn size(&self) -> Size;
    fn channels(&self) -> Channels;
    fn samples(&self) -> &[Self::Sample];
    fn make(
        size: Size,
        channels: Channels,
        samples: Vec<Self::Sample>,
    ) -> Result<Self, paranoid_pixels::Error>;

    /// The samples of each pixel.
    fn pixels(&self) -> std::slice::ChunksExact<'_, Self::Sample> {
        self.samples().chunks_exact(self.channels().count())
    }
}

impl Pixmap for Raster {
    type Sample = u8;

    fn size(&self) -> Size {
        self.size()
    }

    fn channels(&self) -> Channels {
        self.channels()
    }

    fn samples(&self) -> &[u8] {
        self.samples()
    }

    fn make(
        size: Size,
        channels: Channels,
        samples: Vec<u8>,
    ) -> Result<Self, paranoid_pixels::Error> {
        Self::new(size, channels, samples)
    }
}

impl Pixmap for Deep {
    type Sample = u16;

    fn size(&self) -> Size {
        self.size()
    }

    fn channels(&self) -> Channels {
        self.channels()
    }

    fn samples(&self) -> &[u16] {
        self.samples()
    }

    fn make(
        size: Size,
        channels: Channels,
        samples: Vec<u16>,
    ) -> Result<Self, paranoid_pixels::Error> {
        Self::new(size, channels, samples)
    }
}

/// A picture's pixels, of 8 bits a sample or of 16.
#[derive(Debug)]
pub(crate) enum Pixels {
    Eight(Raster),
    Sixteen(Deep),
}

impl Pixels {
    pub(crate) fn size(&self) -> Size {
        match self {
            Self::Eight(own) => own.size(),
            Self::Sixteen(own) => own.size(),
        }
    }

    pub(crate) fn channels(&self) -> Channels {
        match self {
            Self::Eight(own) => own.channels(),
            Self::Sixteen(own) => own.channels(),
        }
    }
}

impl From<Raster> for Pixels {
    fn from(own: Raster) -> Self {
        Self::Eight(own)
    }
}

impl From<Deep> for Pixels {
    fn from(own: Deep) -> Self {
        Self::Sixteen(own)
    }
}

/// Why there is not all of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Missing {
    /// The file is damaged or cut short.
    pub(crate) is_damaged: bool,
    /// The rest is over the limits.
    pub(crate) is_limited: bool,
    /// The file may be sound, and has something that the decoder does not do.
    pub(crate) is_left_out: bool,
}

/// How colours were made from inks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Inks {
    /// There were none.
    None,
    ByProfile {
        /// Some were colours that sRGB does not reach.
        is_clipped: bool,
    },
    /// By a rule of thumb.
    ByRule,
}

/// What was read, and all that is known of it.
#[expect(clippy::struct_excessive_bools, reason = "facts that have nothing to do with each other")]
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) pixels: Pixels,
    /// How it is to be turned, as EXIF numbers it: 1 is upright.
    pub(crate) orientation: u8,
    /// The decoder turned it already, whatever EXIF and XMP say.
    pub(crate) is_turned: bool,
    pub(crate) missing: Missing,
    /// How many pictures the file has.
    pub(crate) count: u32,
    /// Something finer was there than the samples are.
    pub(crate) is_deeper: bool,
    pub(crate) inks: Inks,
    /// The decoder made the colours sRGB's, by what the file says, where it has no profile.
    pub(crate) is_made_srgb: bool,
    /// Its text is in another font than it names.
    pub(crate) is_font_other: bool,
    pub(crate) notes: Notes,
    /// Whether the decoder can tell if there is EXIF or XMP.
    pub(crate) tells_notes: bool,
}

impl Picture {
    pub(crate) fn new(pixels: impl Into<Pixels>) -> Self {
        Self {
            pixels: pixels.into(),
            orientation: 1,
            is_turned: false,
            missing: Missing::default(),
            count: 1,
            is_deeper: false,
            inks: Inks::None,
            is_made_srgb: false,
            is_font_other: false,
            notes: Notes::default(),
            tells_notes: true,
        }
    }
}

pub(crate) fn no_memory() -> Fault {
    Fault::new(Code::OutOfMemory, "there is not enough memory for the picture")
}

/// Room for so many samples, or an error.
pub(crate) fn room<S>(length: usize) -> Result<Vec<S>, Fault> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_too_much| no_memory())?;
    Ok(bytes)
}

/// `raster` with each pixel made into another kind by `make`, which appends its samples.
pub(crate) fn each<P: Pixmap>(
    raster: &P,
    channels: Channels,
    mut make: impl FnMut(&[P::Sample], &mut Vec<P::Sample>),
) -> Result<P, Fault> {
    let length = paranoid_pixels::sample_len(raster.size(), channels);
    let mut samples = room(length.map_err(|_too_large| no_memory())?)?;
    for pixel in raster.pixels() {
        make(pixel, &mut samples);
    }
    whole(raster.size(), channels, samples)
}

/// Pixels of samples that were made here. That they are too few or too many would be a fault of ours.
pub(crate) fn whole<P: Pixmap>(
    size: Size,
    channels: Channels,
    samples: Vec<P::Sample>,
) -> Result<P, Fault> {
    P::make(size, channels, samples)
        .map_err(|error| Fault::new(Code::ConverterCrashed, format!("a fault of ours: {error}")))
}

/// `own` over `behind`, rounded once, where both and `alpha` are of the kind `S`. Nothing is beyond 32
/// bits: the sum is at most the square of the most, and half of it is added once.
fn blended<S: Sample>(own: u32, behind: u32, alpha: S) -> S {
    let over = own.saturating_mul(alpha.into());
    let through = behind.saturating_mul(alpha.rest());
    S::of(over.saturating_add(through).saturating_add(S::MOST.get() / 2) / S::MOST)
}

/// RGB of a picture in inks (0 is none): the light that each ink leaves, and that black leaves of it.
pub(crate) fn without_inks<P: Pixmap>(raster: P) -> Result<P, Fault> {
    if !is_inks(raster.channels()) {
        return Ok(raster);
    }
    each(&raster, Channels::RGB, |pixel, samples| {
        if let [inks @ .., black] = pixel {
            // Light over black, as thin as the black ink is thick.
            samples
                .extend(inks.iter().map(|ink| blended(ink.rest(), 0, P::Sample::of(black.rest()))));
        }
    })
}

/// Grey as RGB, for a profile that is of RGB.
pub(crate) fn coloured<P: Pixmap>(raster: P) -> Result<P, Fault> {
    let channels = match raster.channels().count() {
        1 => Channels::RGB,
        2 => Channels::RGBA,
        _ => return Ok(raster),
    };
    each(&raster, channels, |pixel, samples| {
        if let [grey, alpha @ ..] = pixel {
            samples.extend_from_slice(&[*grey; 3]);
            samples.extend_from_slice(alpha);
        }
    })
}

/// Grey and alpha of RGBA that is all grey. Red stands for all three.
pub(crate) fn greyed(raster: Raster) -> Result<Raster, Fault> {
    let Some(channels) = Channels::new(2, true).filter(|_| raster.channels() == Channels::RGBA)
    else {
        return Ok(raster);
    };
    each(&raster, channels, |pixel, samples| {
        if let [grey, _, _, alpha] = pixel {
            samples.extend_from_slice(&[*grey, *alpha]);
        }
    })
}

/// RGB with alpha that came by itself, a byte for each pixel.
pub(crate) fn with_alpha<P: Pixmap>(raster: &P, alpha: &[P::Sample]) -> Result<P, Fault> {
    let mut alpha = alpha.iter();
    each(raster, Channels::RGBA, |pixel, samples| {
        samples.extend_from_slice(pixel);
        // One that is missing makes the raster too short, which is refused.
        samples.extend(alpha.next());
    })
}

/// Whether any pixel is neither opaque nor clear.
pub(crate) fn is_half_transparent<P: Pixmap>(raster: &P) -> bool {
    raster.channels().alpha()
        && raster
            .pixels()
            .filter_map(|pixel| pixel.last())
            .any(|alpha| (1..P::Sample::MOST.get()).contains(&(*alpha).into()))
}

/// What is clear, as [`in_a_gif`] numbers it. No colour has this number: three samples of 16 bits are less.
const CLEAR: u64 = u64::MAX;

/// The colour that a GIF has of a pixel, as one number. What is less than half opaque is clear, whatever its colour: paranoid-togif
/// has it so.
fn in_a_gif<S: Sample>(pixel: &[S], has_alpha: bool) -> u64 {
    let colour = match pixel {
        [_, .., alpha] if has_alpha && (*alpha).into() < alpha.rest() => return CLEAR,
        [colour @ .., _] if has_alpha => colour,
        colour => colour,
    };
    colour.iter().fold(0, |all, own| all << u16::BITS | u64::from((*own).into()))
}

/// Whether two pictures of one kind are the same in a GIF, where all that is clear is alike.
pub(crate) fn is_same_in_a_gif<P: Pixmap>(own: &P, other: &P) -> bool {
    let has_alpha = own.channels().alpha();
    own.samples() == other.samples()
        || own
            .pixels()
            .zip(other.pixels())
            .all(|(own, other)| in_a_gif(own, has_alpha) == in_a_gif(other, has_alpha))
}

/// Whether there are more colours than a picture of a GIF has, what is clear being one of them. Of a picture that comes after another,
/// only what is new counts: the rest is clear there.
pub(crate) fn is_colourful<P: Pixmap>(raster: &P, before: Option<&P>) -> bool {
    /// A GIF's colours.
    const MOST: usize = 256;
    fn colours<P: Pixmap>(own: &P) -> impl Iterator<Item = u64> + '_ {
        let has_alpha = own.channels().alpha();
        own.pixels().map(move |pixel| in_a_gif(pixel, has_alpha))
    }
    // Where something becomes clear, all is cleared and drawn anew.
    let is_cleared = |before: &&P| {
        colours(raster).zip(colours(*before)).any(|(own, old)| own == CLEAR && old != CLEAR)
    };
    let before = before.filter(|before| !is_cleared(before));
    let mut old = before.map(colours);
    // (A `HashSet` would ask the system for random numbers, which the confined child may not do.)
    let mut all = BTreeSet::new();
    let mut last = None;
    for own in colours(raster) {
        let old = old.as_mut().and_then(Iterator::next);
        let own = if old == Some(own) { CLEAR } else { own };
        // Most pixels are as the one before.
        if last == Some(own) {
            continue;
        }
        last = Some(own);
        all.insert(own);
        if all.len() > MOST {
            return true;
        }
    }
    false
}

/// Whether any pixel lets something through.
pub(crate) fn is_transparent<P: Pixmap>(raster: &P) -> bool {
    raster.channels().alpha()
        && raster.pixels().filter_map(|pixel| pixel.last()).any(|alpha| alpha.rest() > 0)
}

/// The picture on a colour, without alpha. One that is opaque loses only the alpha, and stays grey if it
/// was; one that is grey becomes RGB where the colour shows.
pub(crate) fn flattened<P: Pixmap>(raster: P, background: [u8; 3]) -> Result<P, Fault> {
    let is_grey = raster.channels().count() == 2;
    if !raster.channels().alpha() {
        return Ok(raster);
    }
    if !is_transparent(&raster) {
        let channels = if is_grey { Channels::GREY } else { Channels::RGB };
        return each(&raster, channels, |pixel, samples| {
            if let [colour @ .., _opaque] = pixel {
                samples.extend_from_slice(colour);
            }
        });
    }
    each(&raster, Channels::RGB, |pixel, samples| {
        if let [colour @ .., alpha] = pixel {
            // One grey is all three colours.
            let colours = colour.iter().cycle().zip(background);
            samples.extend(colours.map(|(own, behind)| {
                let behind = P::Sample::from_byte(behind);
                blended((*own).into(), behind.into(), *alpha)
            }));
        }
    })
}

/// The picture turned upright. `orientation` is EXIF's; any it does not know is upright.
pub(crate) fn upright<P: Pixmap>(raster: P, orientation: u8) -> Result<P, Fault> {
    // Where the sides change places, whether a row runs from the far end of the stored side, and whether
    // the rows do (the EXIF standard's table of the tag 0x0112).
    let (is_across, from_right, from_bottom) = match orientation {
        2 => (false, true, false),
        3 => (false, true, true),
        4 => (false, false, true),
        5 => (true, false, false),
        6 => (true, false, true),
        7 => (true, true, true),
        8 => (true, true, false),
        _ => return Ok(raster),
    };
    let (width, height) = (raster.size().width(), raster.size().height());
    let (wide, high) = if is_across { (height, width) } else { (width, height) };
    let size = Size::new(wide, high).ok_or_else(no_memory)?;
    let count = raster.channels().count();
    let mut samples = room(raster.samples().len())?;
    let stride = usize::try_from(width).ok().and_then(|own| own.checked_mul(count));
    let stride = stride.ok_or_else(no_memory)?;
    let place = |at: u32, length: u32, is_reversed: bool| {
        if is_reversed { length.saturating_sub(at).saturating_sub(1) } else { at }
    };
    for row in 0..high {
        for column in 0..wide {
            let (x, y) = if is_across { (row, column) } else { (column, row) };
            let (x, y) = (place(x, width, from_right), place(y, height, from_bottom));
            let at = |x, y| {
                let row = usize::try_from(y).ok()?.checked_mul(stride)?;
                let first = row.checked_add(usize::try_from(x).ok()?.checked_mul(count)?)?;
                raster.samples().get(first..first.checked_add(count)?)
            };
            let pixel = at(x, y);
            samples.extend_from_slice(pixel.unwrap_or_default());
        }
    }
    whole(size, raster.channels(), samples)
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Deep, Raster, Size};

    use super::{
        coloured, flattened, is_colourful, is_half_transparent, is_transparent, upright,
        without_inks,
    };

    fn raster(width: u32, height: u32, channels: Channels, samples: &[u8]) -> Raster {
        Raster::new(Size::new(width, height).unwrap(), channels, samples.to_vec()).unwrap()
    }

    /// The letter F, as the picture that explains the tag has it, stored in each of the eight ways.
    #[test]
    fn each_orientation_is_turned_upright() {
        let upright_f = [1, 1, 1, 0, 1, 0]; // ## / #. / #.
        for (orientation, width, stored) in [
            (1, 2, upright_f),
            (2, 2, [1, 1, 0, 1, 0, 1]),
            (3, 2, [0, 1, 0, 1, 1, 1]),
            (4, 2, [1, 0, 1, 0, 1, 1]),
            (5, 3, [1, 1, 1, 1, 0, 0]),
            (6, 3, [1, 0, 0, 1, 1, 1]),
            (7, 3, [0, 0, 1, 1, 1, 1]),
            (8, 3, [1, 1, 1, 0, 0, 1]),
        ] {
            let height = 6 / width;
            let turned = upright(raster(width, height, Channels::GREY, &stored), orientation);
            assert_eq!(
                turned.unwrap(),
                raster(2, 3, Channels::GREY, &upright_f),
                "orientation {orientation}"
            );
        }
    }

    #[test]
    fn pixels_of_more_than_one_sample_are_turned_whole() {
        let stored = raster(2, 1, Channels::RGB, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(upright(stored, 6).unwrap(), raster(1, 2, Channels::RGB, &[1, 2, 3, 4, 5, 6]));
    }

    #[test]
    fn transparency_is_put_on_the_background() {
        let half = raster(3, 1, Channels::RGBA, &[9, 9, 9, 255, 0, 0, 0, 0, 255, 0, 100, 128]);
        assert!(is_transparent(&half));
        // 128/255 of 255, 0 and 100 over 127/255 of 10, 20 and 30, worked out by hand.
        let wanted = [9, 9, 9, 10, 20, 30, 133, 10, 65];
        assert_eq!(flattened(half, [10, 20, 30]).unwrap(), raster(3, 1, Channels::RGB, &wanted));
        let grey = Channels::new(2, true).unwrap();
        let through = raster(1, 1, grey, &[7, 0]);
        assert_eq!(flattened(through, [1, 2, 3]).unwrap(), raster(1, 1, Channels::RGB, &[1, 2, 3]));
        let opaque = raster(1, 1, grey, &[7, 255]);
        assert!(!is_transparent(&opaque));
        assert_eq!(flattened(opaque, [1, 2, 3]).unwrap(), raster(1, 1, Channels::GREY, &[7]));
    }

    #[test]
    fn inks_become_the_light_they_leave() {
        let inks = raster(2, 1, Channels::FOUR, &[55, 0, 55, 155, 0, 255, 0, 0]);
        assert_eq!(
            without_inks(inks).unwrap(),
            raster(2, 1, Channels::RGB, &[78, 100, 78, 255, 0, 255])
        );
    }

    #[test]
    fn grey_is_given_three_colours() {
        let grey = raster(2, 1, Channels::new(2, true).unwrap(), &[7, 1, 8, 2]);
        let wanted = raster(2, 1, Channels::RGBA, &[7, 7, 7, 1, 8, 8, 8, 2]);
        assert_eq!(coloured(grey).unwrap(), wanted);
        assert_eq!(coloured(wanted.clone()).unwrap(), wanted);
    }

    #[test]
    fn colours_are_counted_as_a_gif_has_them() {
        let all: Vec<u8> = (0..=255).flat_map(|grey| [grey, 0, 0, 255]).collect();
        let more = |pixel: [u8; 4]| raster(257, 1, Channels::RGBA, &[&all[..], &pixel].concat());
        assert!(!is_colourful(&more([9, 0, 0, 128]), None));
        assert!(is_colourful(&more([9, 0, 1, 128]), None));
        // What is clear takes a place, once.
        assert!(is_colourful(&more([9, 0, 0, 127]), None));
        assert!(!is_half_transparent(&more([1, 2, 3, 0])));
        assert!(is_half_transparent(&more([1, 2, 3, 254])));
    }

    /// The same work on samples of 16 bits: each number here is that of 8 bits times 257, or finer.
    #[test]
    fn sixteen_bits_are_worked_on_as_eight_are() {
        let deep = |width: u32, channels: Channels, samples: &[u16]| {
            Deep::new(Size::new(width, 1).unwrap(), channels, samples.to_vec()).unwrap()
        };
        let half = deep(2, Channels::RGBA, &[65_535, 1, 0, 32_768, 5, 6, 7, 65_535]);
        assert!(is_transparent(&half));
        // 65535 · 32768 / 65535 = 32768, and 2570 · 32767 / 65535 = 1285 behind it; 0.5 + 2570; 7710 / 2.
        let wanted = [34_053, 2_570, 3_855, 5, 6, 7];
        assert_eq!(flattened(half, [10, 20, 30]).unwrap(), deep(2, Channels::RGB, &wanted));
        let inks = deep(1, Channels::FOUR, &[0, 65_535, 257, 0]);
        assert_eq!(without_inks(inks).unwrap(), deep(1, Channels::RGB, &[65_535, 0, 65_278]));
        let turned = upright(deep(2, Channels::GREY, &[300, 301]), 3).unwrap();
        assert_eq!(turned, deep(2, Channels::GREY, &[301, 300]));
    }
}
