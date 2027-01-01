//! A picture between two formats, and what is done to it there.

use std::collections::BTreeSet;

use paranoid_pixels::{Channels, Raster, Size};

use crate::fault::{Code, Fault};
use crate::format::is_inks;
use crate::notes::Notes;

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

/// What was read, and all that is known of it.
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) raster: Raster,
    /// How it is to be turned, as EXIF numbers it: 1 is upright.
    pub(crate) orientation: u8,
    pub(crate) missing: Missing,
    /// How many pictures the file has.
    pub(crate) count: u32,
    /// Something finer than 8 bits a sample was there.
    pub(crate) is_deeper: bool,
    /// Its colours were made from inks by a rule of thumb.
    pub(crate) is_from_inks: bool,
    pub(crate) notes: Notes,
    /// Whether the decoder can tell if there is EXIF or XMP.
    pub(crate) tells_notes: bool,
}

impl Picture {
    pub(crate) fn new(raster: Raster) -> Self {
        Self {
            raster,
            orientation: 1,
            missing: Missing::default(),
            count: 1,
            is_deeper: false,
            is_from_inks: false,
            notes: Notes::default(),
            tells_notes: true,
        }
    }
}

fn no_memory() -> Fault {
    Fault::new(Code::OutOfMemory, "there is not enough memory for the picture")
}

/// Room for `length` bytes, or an error.
pub(crate) fn room(length: usize) -> Result<Vec<u8>, Fault> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_too_much| no_memory())?;
    Ok(bytes)
}

/// `raster` with each pixel made into another kind by `make`, which appends its samples.
fn each(
    raster: &Raster,
    channels: Channels,
    mut make: impl FnMut(&[u8], &mut Vec<u8>),
) -> Result<Raster, Fault> {
    let length = paranoid_pixels::sample_len(raster.size(), channels);
    let mut samples = room(length.map_err(|_too_large| no_memory())?)?;
    for pixel in raster.samples().chunks_exact(raster.channels().count()) {
        make(pixel, &mut samples);
    }
    whole(raster.size(), channels, samples)
}

/// A raster of samples that were made here. That they are too few or too many would be a fault of ours.
pub(crate) fn whole(size: Size, channels: Channels, samples: Vec<u8>) -> Result<Raster, Fault> {
    Raster::new(size, channels, samples)
        .map_err(|error| Fault::new(Code::ConverterCrashed, format!("a fault of ours: {error}")))
}

/// `a × b / 255`, to the nearest.
fn scaled(a: u8, b: u8) -> u8 {
    let product = u32::from(a).saturating_mul(u32::from(b)).saturating_add(127);
    u8::try_from(product / 255).unwrap_or(u8::MAX)
}

/// RGB of a picture in inks (0 is none): the light that each ink leaves, and that black leaves of it.
pub(crate) fn without_inks(raster: Raster) -> Result<Raster, Fault> {
    if !is_inks(raster.channels()) {
        return Ok(raster);
    }
    each(&raster, Channels::RGB, |pixel, samples| {
        if let [inks @ .., black] = pixel {
            samples.extend(inks.iter().map(|ink| scaled(!ink, !black)));
        }
    })
}

/// Grey as RGB, for a profile that is of RGB.
pub(crate) fn coloured(raster: Raster) -> Result<Raster, Fault> {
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

/// RGB with alpha that came by itself, a byte for each pixel.
pub(crate) fn with_alpha(raster: &Raster, alpha: &[u8]) -> Result<Raster, Fault> {
    let mut alpha = alpha.iter();
    each(raster, Channels::RGBA, |pixel, samples| {
        samples.extend_from_slice(pixel);
        // One that is missing makes the raster too short, which is refused.
        samples.extend(alpha.next());
    })
}

/// Whether any pixel is neither opaque nor clear.
pub(crate) fn is_half_transparent(raster: &Raster) -> bool {
    raster.channels().alpha()
        && raster
            .samples()
            .chunks_exact(raster.channels().count())
            .any(|pixel| !matches!(pixel.last(), Some(&(0 | u8::MAX))))
}

/// Whether there are more colours than a GIF has, what is clear being one of them.
pub(crate) fn is_colourful(raster: &Raster) -> bool {
    /// A GIF's colours.
    const MOST: usize = 256;
    let has_alpha = raster.channels().alpha();
    let mut colours: BTreeSet<&[u8]> = BTreeSet::new();
    let mut last: &[u8] = &[];
    for pixel in raster.samples().chunks_exact(raster.channels().count()) {
        // Most pixels are as the one before.
        if pixel == last {
            continue;
        }
        last = pixel;
        let colour = match pixel {
            // Less than half opaque is clear, whatever its colour: paranoid-togif has it so.
            [_, .., 0..=127] if has_alpha => &[],
            [colour @ .., _] if has_alpha => colour,
            colour => colour,
        };
        colours.insert(colour);
        if colours.len() > MOST {
            return true;
        }
    }
    false
}

/// Whether any pixel lets something through.
pub(crate) fn is_transparent(raster: &Raster) -> bool {
    raster.channels().alpha()
        && raster
            .samples()
            .chunks_exact(raster.channels().count())
            .any(|pixel| pixel.last() != Some(&u8::MAX))
}

/// The picture on a colour, without alpha. One that is opaque loses only the alpha, and stays grey if it
/// was; one that is grey becomes RGB where the colour shows.
pub(crate) fn flattened(raster: Raster, background: [u8; 3]) -> Result<Raster, Fault> {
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
            samples.extend(colours.map(|(own, behind)| blended(*own, behind, *alpha)));
        }
    })
}

/// `own` over `behind`, rounded once.
fn blended(own: u8, behind: u8, alpha: u8) -> u8 {
    let (own, behind, alpha) = (u32::from(own), u32::from(behind), u32::from(alpha));
    let over = own.saturating_mul(alpha);
    let through = behind.saturating_mul(255_u32.saturating_sub(alpha));
    u8::try_from(over.saturating_add(through).saturating_add(127) / 255).unwrap_or(u8::MAX)
}

/// The picture turned upright. `orientation` is EXIF's; any it does not know is upright.
pub(crate) fn upright(raster: Raster, orientation: u8) -> Result<Raster, Fault> {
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
    let place = |at: u32, length: u32, is_reversed: bool| {
        if is_reversed { length.saturating_sub(at).saturating_sub(1) } else { at }
    };
    for row in 0..high {
        for column in 0..wide {
            let (x, y) = if is_across { (row, column) } else { (column, row) };
            let (x, y) = (place(x, width, from_right), place(y, height, from_bottom));
            let at = usize::try_from(x).ok().and_then(|x| x.checked_mul(count));
            let pixel =
                at.zip(raster.row(y)).and_then(|(at, line)| line.get(at..at.checked_add(count)?));
            samples.extend_from_slice(pixel.unwrap_or_default());
        }
    }
    whole(size, raster.channels(), samples)
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Raster, Size};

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
        assert!(!is_colourful(&more([9, 0, 0, 128])));
        assert!(is_colourful(&more([9, 0, 1, 128])));
        // What is clear takes a place, once.
        assert!(is_colourful(&more([9, 0, 0, 127])));
        assert!(!is_half_transparent(&more([1, 2, 3, 0])));
        assert!(is_half_transparent(&more([1, 2, 3, 254])));
    }
}
