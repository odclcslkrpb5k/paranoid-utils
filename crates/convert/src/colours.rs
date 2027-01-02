//! What the numbers in a picture mean by all that its file says, and the picture in sRGB.

use para_color::{Converter, Error, Kind, PRIMARIES, Profile, Transfer};
use paranoid_pixels::Channels;

use crate::child::Report;
use crate::fault::Fault;
use crate::format::{Format, is_inks};
use crate::notes::Notes;
use crate::options::Settings;
use crate::picture::{Inks, Pixmap, Sample, coloured, each, no_memory, with_alpha, without_inks};

/// What is said of a picture's colours is damaged, or cannot be read yet.
#[derive(Debug)]
struct Unread;

/// What is said of a picture's colours, by the strongest word that can be read (PNG, third edition, 4.3): cICP, then a profile, then
/// sRGB, then a gamma and colours, and then EXIF. `None` if they are sRGB's, or if nothing is said, which is taken for the same.
/// What a stronger word goes against is taken away, so that it does not go along.
fn said_by(notes: &mut Notes) -> Result<Option<Profile>, Unread> {
    /// Adobe RGB (1998), as a PNG says it: to the power of 563/256, and white, red, green and blue.
    const ADOBE: (u32, [u32; 8]) =
        (45_470, [31_270, 32_900, 64_000, 33_000, 21_000, 71_000, 15_000, 6_000]);
    let by_cicp = notes.cicp.and_then(by_numbers);
    if by_cicp.is_some() {
        (notes.icc, notes.srgb, notes.gamma, notes.chromaticities) = (None, None, None, None);
    } else if notes.cicp.is_some() && notes.icc.is_none() {
        return Err(Unread);
    }
    if notes.is_adobe_by_exif() {
        (notes.gamma, notes.chromaticities) = (Some(ADOBE.0), Some(ADOBE.1));
    }
    if let Some(icc) = &notes.icc {
        return Profile::read(icc).map(Some).map_err(|_why| Unread);
    }
    if !notes.is_other_than_srgb() {
        return Ok(None);
    }
    let by_gamma = || {
        // What is stored is light to the power of this, in 100,000ths.
        let transfer = match notes.gamma {
            Some(own) => Transfer::Power(100_000.0 / f64::from(own)),
            None => Transfer::Srgb,
        };
        Profile::of_primaries(notes.chromaticities.map_or(PRIMARIES, by_chunk), transfer)
    };
    by_cicp.or_else(by_gamma).map(Some).ok_or(Unread)
}

/// A PNG's colours, in 100,000ths: of white, red, green and blue, where a profile has white last.
fn by_chunk(own: [u32; 8]) -> [[f64; 2]; 4] {
    let [white_x, white_y, red_x, red_y, green_x, green_y, blue_x, blue_y] =
        own.map(|own| f64::from(own) / 100_000.0);
    [[red_x, red_y], [green_x, green_y], [blue_x, blue_y], [white_x, white_y]]
}

/// Colours by the numbers of H.273, as PNG's chunk cICP has them: the colours, how light is stored, a matrix, and whether all
/// levels are used. Those of light far brighter than white (16 and 18) are not read: they need more than another profile.
fn by_numbers([colours, storing, matrix, is_full]: [u8; 4]) -> Option<Profile> {
    /// The white of a day's light, which most have.
    const D65: [f64; 2] = [0.3127, 0.329];
    /// The white of a cinema.
    const CINEMA: [f64; 2] = [0.314, 0.351];
    /// The red, green and blue of DCI-P3.
    const P3: [[f64; 2]; 3] = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]];
    if matrix != 0 || is_full != 1 {
        return None;
    }
    let with = |[red, green, blue]: [[f64; 2]; 3], white| [red, green, blue, white];
    let primaries = match colours {
        1 => PRIMARIES,
        5 => with([[0.64, 0.33], [0.29, 0.6], [0.15, 0.06]], D65),
        6 | 7 => with([[0.63, 0.34], [0.31, 0.595], [0.155, 0.07]], D65),
        9 => with([[0.708, 0.292], [0.17, 0.797], [0.131, 0.046]], D65),
        11 => with(P3, CINEMA),
        12 => with(P3, D65),
        _ => return None,
    };
    let transfer = match storing {
        // The curves of cameras are shown as sRGB's, as browsers and paranoid-codecs have it.
        1 | 6 | 13 | 14 | 15 => Transfer::Srgb,
        4 => Transfer::Power(2.2),
        5 => Transfer::Power(2.8),
        8 => Transfer::Power(1.0),
        _ => return None,
    };
    Profile::of_primaries(primaries, transfer)
}

/// Every pixel's colours as sRGB has them, its alpha as it was, and whether any was one that sRGB does not reach.
fn converted<P: Pixmap>(raster: &P, profile: &Profile) -> Result<(P, bool), Fault> {
    let most = u16::try_from(P::Sample::MOST.get()).unwrap_or(u16::MAX);
    let mut converter = Converter::new(profile, most).map_err(|_too_large| no_memory())?;
    let count = converter.kind().count();
    let is_grey = converter.kind() == Kind::Grey;
    let has_alpha = raster.channels().alpha();
    let channels = match (is_grey, has_alpha) {
        (true, _) => raster.channels(),
        (false, true) => Channels::RGBA,
        (false, false) => Channels::RGB,
    };
    let made = each(raster, channels, |pixel, samples| {
        let mut own = [0; 4];
        for (own, sample) in own.iter_mut().zip(pixel.iter().take(count)) {
            *own = u16::try_from((*sample).into()).unwrap_or(u16::MAX);
        }
        // What is wholly transparent has a colour that nobody sees.
        let is_seen = !has_alpha || pixel.last().is_some_and(|alpha| (*alpha).into() > 0);
        let colour = if is_seen { converter.convert(own) } else { converter.convert_unseen(own) };
        let colour = colour.map(|own| P::Sample::of(own.into()));
        samples.extend(colour.iter().take(if is_grey { 1 } else { 3 }));
        samples.extend(pixel.get(count..).unwrap_or_default());
    })?;
    Ok((made, converter.is_clipped()))
}

/// A picture in inks as it looks, with the alpha that came beside them: by its profile, or else by a rule of thumb. Any other
/// as it is.
pub(crate) fn inks_seen<P: Pixmap>(
    raster: P,
    alpha: Option<&[P::Sample]>,
    icc: Option<&[u8]>,
) -> Result<(P, Inks), Fault> {
    if !is_inks(raster.channels()) {
        return Ok((raster, Inks::None));
    }
    let profile = icc.and_then(|own| Profile::read(own).ok());
    let (raster, inks) = match profile.filter(|own| own.kind() == Kind::Inks) {
        Some(profile) => {
            let (raster, is_clipped) = converted(&raster, &profile)?;
            (raster, Inks::ByProfile { is_clipped })
        }
        None => (without_inks(raster)?, Inks::ByRule),
    };
    Ok((if let Some(alpha) = alpha { with_alpha(&raster, alpha)? } else { raster }, inks))
}

/// The picture with the colours that are to be written. They become sRGB's where that is wished for, and where the format cannot
/// tell that they are others.
pub(crate) fn settled<P: Pixmap>(
    raster: P,
    notes: &mut Notes,
    settings: &Settings,
    to: Format,
    report: &mut Report,
) -> Result<P, Fault> {
    let is_wished = settings.srgb == Some(true);
    let profile = match said_by(notes) {
        Ok(None) => return Ok(raster),
        Ok(profile) => profile,
        Err(Unread) => None,
    };
    // A profile of greys says nothing of colours, and none here is of inks any more.
    let is_grey = raster.channels().count() < 3;
    let fits = |own: &Profile| own.kind() == Kind::Rgb || (own.kind() == Kind::Grey && is_grey);
    let is_told = notes.is_told_in(to);
    let Some(profile) = profile.filter(fits) else {
        // Where it is not told either, that is the worse, and said elsewhere.
        report.warn("profile_unread", is_wished && is_told);
        return Ok(raster);
    };
    if is_told && !is_wished {
        return Ok(raster);
    }
    let is_srgb = Converter::is_srgb(&profile).map_err(|error| match error {
        Error::OutOfMemory | Error::Damaged | Error::Unsupported => no_memory(),
    })?;
    notes.set_srgb();
    if is_srgb {
        return Ok(raster);
    }
    let raster = if profile.kind() == Kind::Rgb { coloured(raster)? } else { raster };
    let (raster, is_clipped) = converted(&raster, &profile)?;
    report.warn("gamut_reduced", is_clipped);
    Ok(raster)
}
