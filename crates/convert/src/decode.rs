//! Bytes to a picture: the one place that knows the decoders.

use std::borrow::Cow;

use paranoid_pixels::{Channels, Raster, Size};

use crate::animate::chunks;
use crate::colours::inks_seen;
use crate::fault::{Code, Fault};
use crate::film::{Film, Shown};
use crate::format::{Format, is_inks};
use crate::gzip;
use crate::layers::{After, Canvas, Layer, Layers, Time, composed, no_such_frame};
use crate::notes::{Notes, has_any, orientation};
use crate::picture::{Inks, Missing, Picture, Pixels, greyed, no_memory, whole};
use crate::talk::Asked;
use crate::tiff::{EXIF, Tiff};
use crate::track::{Track, has_film};

/// What one picture may cost.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub(crate) pixels: u64,
    /// In the decoders' units, of about a nanosecond.
    pub(crate) work: u64,
    /// Whether samples of 16 bits are of use, where a file has them.
    pub(crate) is_deep: bool,
}

/// The longest side of a picture: the largest that libpng takes unasked, and more than any format here
/// but PNG, BMP, TIFF and a few like them can say.
const MAX_SIDE: u32 = 1_000_000;

/// The decoder's own limits. All of them have these three.
macro_rules! limits {
    ($codec:ident, $limits:expr) => {
        $codec::Limits { max_side: MAX_SIDE, max_pixels: $limits.pixels, max_work: $limits.work }
    };
}

/// Makes the decoders' errors, which are alike and of a type each, faults of ours. After a name come the
/// variants that not all of them have.
macro_rules! faults {
    ($($codec:ident: $($own:ident $(($what:ident))? => $code:ident),*;)*) => {
        $(impl From<$codec::Error> for Fault {
            fn from(error: $codec::Error) -> Self {
                let code = match error {
                    $($codec::Error::$own $(($what))? => {
                        $(let _: &str = $what;)?
                        Code::$code
                    })*
                    $codec::Error::TooLarge { .. } => Code::TooLarge,
                    $codec::Error::WorkLimit => Code::TooMuchWork,
                    $codec::Error::OutOfMemory => Code::OutOfMemory,
                };
                Self::new(code, error.to_string())
            }
        })*
    };
}

faults! {
    paranoid_png: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_jpeg: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_gif: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_webp: Truncated => Corrupt, Corrupt(what) => Corrupt;
    paranoid_avif: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_heic: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_jxl: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_tiff: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_bmp: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_ico: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_tga: Truncated => Corrupt, Corrupt(what) => Corrupt;
    paranoid_pnm: Truncated => Corrupt, Corrupt(what) => Corrupt;
    paranoid_qoi: Truncated => Corrupt, Corrupt(what) => Corrupt;
    paranoid_dds: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_exr: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_hdr: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_psd: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported,
        NoPicture => Unsupported;
    paranoid_xcf: Truncated => Corrupt, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_raw: NotRaw => Corrupt, NoPreview => Unsupported, Preview(what) => Corrupt;
    paranoid_svg: NotSvg => Corrupt, NoSize => Unsupported, Encoding => Unsupported,
        NoFont => Unsupported;
}

fn cut(is_complete: bool) -> Missing {
    Missing { is_damaged: !is_complete, ..Missing::default() }
}

/// A decoder's account of what is missing, which four of them give in a type each.
macro_rules! missing {
    ($own:expr) => {
        Missing { is_damaged: $own.damaged, is_limited: $own.limited, is_left_out: $own.left_out }
    };
}

/// Reads `data`. `frame` counts from 1; without it the picture that a program for still pictures shows.
pub(crate) fn decode(
    data: &[u8],
    format: Format,
    frame: Option<u32>,
    limits: Limits,
    fonts: &Asked,
) -> Result<Picture, Fault> {
    let mut picture = match format {
        Format::Png => png(data, frame, limits),
        Format::Gif => gif(data, frame, limits),
        Format::Webp => webp(data, frame, limits),
        Format::Avif => avif(data, frame, limits),
        Format::Heic => heic(data, frame, limits),
        Format::Jxl => jxl(data, frame, limits),
        Format::Ico => ico(data, frame, limits),
        Format::Jpeg
        | Format::Tiff
        | Format::Bmp
        | Format::Tga
        | Format::Pnm
        | Format::Pam
        | Format::Qoi
        | Format::Dds
        | Format::Exr
        | Format::Hdr
        | Format::Psd
        | Format::Xcf
        | Format::Raw
        | Format::Svg => {
            if frame.is_some_and(|frame| frame != 1) {
                let message = "of this format only the first picture can be read";
                return Err(Fault::new(Code::NoSuchFrame, message));
            }
            still(data, format, limits, fonts)
        }
    }?;
    if picture.pixels.size().pixels() > limits.pixels {
        return Err(Fault::new(Code::TooLarge, "the picture is larger than the limit allows"));
    }
    if is_inks(picture.pixels.channels()) {
        let icc = picture.notes.icc.as_deref();
        (picture.pixels, picture.inks) = match picture.pixels {
            Pixels::Eight(own) => seen(inks_seen(own, None, icc)?),
            Pixels::Sixteen(own) => seen(inks_seen(own, None, icc)?),
        };
    }
    Ok(picture)
}

/// An animation's first picture with all that is known of the file, and all its pictures.
type Opened<'a> = (Picture, Film<'a>);

/// All pictures of an animation, if `data` is one: of two pictures or more, that are shown in turn.
pub(crate) fn film(
    data: &[u8],
    format: Format,
    limits: Limits,
) -> Result<Option<Opened<'_>>, Fault> {
    let film = match format {
        Format::Png => png_film(data, limits),
        Format::Gif => gif_film(data, limits),
        Format::Webp => webp_film(data, limits),
        Format::Avif => avif_film(data, limits),
        Format::Heic => heic_film(data, limits),
        Format::Jxl => jxl_film(data, limits),
        Format::Jpeg
        | Format::Tiff
        | Format::Bmp
        | Format::Ico
        | Format::Tga
        | Format::Pnm
        | Format::Pam
        | Format::Qoi
        | Format::Dds
        | Format::Exr
        | Format::Hdr
        | Format::Psd
        | Format::Xcf
        | Format::Raw
        | Format::Svg => Ok(None),
    }?;
    Ok(film.filter(|(about, film)| about.count > 1 || film.has_cover))
}

/// How a file that [`film`] finds no animation in lost one: some of it is missing, or nothing can be made of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    /// None, by all that can be told.
    Nothing,
    /// There may have been one: a GIF of one picture, without an end.
    Perhaps,
    Film,
}

/// Whether `data`, in which [`film`] finds none, has or had an animation.
pub(crate) fn lost(data: &[u8], format: Format, limits: Limits) -> Result<Lost, Fault> {
    let is_lost = match format {
        Format::Png => {
            let is_still = |own: &paranoid_png::Animation| own.frames == 1 && own.default_is_first;
            let info = paranoid_png::probe(data, limits!(paranoid_png, limits))?;
            let is_still = info.animation.as_ref().is_some_and(is_still);
            // What tells of an animation, and the pixels of each of its pictures but the first.
            chunks(data).any(|(name, _)| name == *b"fdAT" || (name == *b"acTL" && !is_still))
        }
        Format::Gif if !has_end(data) => return Ok(Lost::Perhaps),
        Format::Webp => {
            let info = paranoid_webp::probe(data, limits!(paranoid_webp, limits))?;
            info.animation.is_some() && is_cut_webp(data)
        }
        Format::Avif | Format::Heic => {
            has_film(data) && Track::of(data).is_none_or(|track| track.count != 1)
        }
        Format::Jxl => {
            let own = limits!(paranoid_jxl, limits);
            if paranoid_jxl::probe(data, own)?.plays.is_none() {
                return Ok(Lost::Nothing);
            }
            // Each picture tells whether it is the last. After one that is not, another has to come.
            let mut frames = paranoid_jxl::Frames::new(data, paranoid_jxl::Way::default(), own)?;
            frames.next_frame()?;
            frames.next_frame().is_err()
        }
        Format::Gif
        | Format::Jpeg
        | Format::Tiff
        | Format::Bmp
        | Format::Ico
        | Format::Tga
        | Format::Pnm
        | Format::Pam
        | Format::Qoi
        | Format::Dds
        | Format::Exr
        | Format::Hdr
        | Format::Psd
        | Format::Xcf
        | Format::Raw
        | Format::Svg => false,
    };
    Ok(if is_lost { Lost::Film } else { Lost::Nothing })
}

/// A film of layers, each of which is drawn onto what was there.
fn layered(
    about: Picture,
    plays: u32,
    limits: Limits,
    mut layers: Layers<'_>,
) -> Result<Opened<'_>, Fault> {
    let size = about.pixels.size();
    let is_grey = about.pixels.channels().count() < 3;
    let mut canvas = Canvas::new((size.width(), size.height()))?;
    let source = move || {
        let Some(layer) = layers()? else { return Ok(None) };
        canvas.add(&layer)?;
        let raster = canvas.seen()?;
        let raster = if is_grey { greyed(raster)? } else { raster };
        Ok(Some(Shown { raster, time: layer.time, missing: cut(layer.is_whole) }))
    };
    let film = Film::new(&about, about.count, plays, limits.pixels, Box::new(source));
    Ok((about, film))
}

fn png_film(data: &[u8], limits: Limits) -> Result<Option<Opened<'_>>, Fault> {
    let info = paranoid_png::probe(data, limits!(paranoid_png, limits))?;
    // One picture beside another for programs that show none is an animation too.
    let is_film = |own: &paranoid_png::Animation| own.frames > 1 || !own.default_is_first;
    let Some(animation) = info.animation.filter(is_film) else { return Ok(None) };
    let layers = match png_layers(data, limits) {
        Ok(layers) => layers,
        // What it says of its pictures makes no sense. Then it is a still one, as browsers have it.
        Err(fault) if fault.code == Code::Corrupt => return Ok(None),
        Err(fault) => return Err(fault),
    };
    let (about, mut film) = layered(png(data, Some(1), limits)?, animation.plays, limits, layers)?;
    film.has_cover = !animation.default_is_first;
    Ok(Some((about, film)))
}

fn gif_film(data: &[u8], limits: Limits) -> Result<Option<Opened<'_>>, Fault> {
    let info = paranoid_gif::probe(data, limits!(paranoid_gif, limits))?;
    if info.images < 2 {
        return Ok(None);
    }
    // A GIF says how often it is played again, where the others say how often it is played.
    let plays = match info.loops {
        None => 1,
        Some(0) => 0,
        Some(again) => u32::from(again).saturating_add(1),
    };
    let (about, mut film) =
        layered(gif(data, Some(1), limits)?, plays, limits, gif_layers(data, limits)?)?;
    film.is_cut = !has_end(data);
    Ok(Some((about, film)))
}

/// Whether a GIF has its last byte. Without it there may have been more pictures: a file cut short between two of them looks whole
/// otherwise.
fn has_end(data: &[u8]) -> bool {
    /// The signature, and what is said of all pictures.
    const HEAD: usize = 13;
    /// An image's place and size, and its flags.
    const IMAGE: usize = 9;
    let colours = |flags: u8| {
        // Three bytes for each of 2 to 256 colours, if there are any.
        if flags & 0x80 == 0 { 0 } else { 6_usize << (flags & 7) }
    };
    let skip = |own: &mut &[u8], count: usize| {
        let rest = own.get(count..).unwrap_or_default();
        *own = rest;
    };
    let mut rest = data;
    let flags = rest.get(10).copied().unwrap_or(0);
    skip(&mut rest, HEAD.saturating_add(colours(flags)));
    while let Some((kind, after)) = rest.split_first() {
        rest = after;
        match kind {
            b';' => return true,
            // An extension: its kind, and blocks.
            b'!' => skip(&mut rest, 1),
            // An image: its place, perhaps colours, how long codes are, and blocks.
            b',' => {
                let flags = rest.get(IMAGE.saturating_sub(1)).copied().unwrap_or(0);
                skip(&mut rest, IMAGE.saturating_add(colours(flags)).saturating_add(1));
            }
            // (So is an empty block, where the decoder stops too.)
            _ => return false,
        }
        while let Some((length, after)) = rest.split_first() {
            rest = after;
            if *length == 0 {
                break;
            }
            skip(&mut rest, usize::from(*length));
        }
    }
    false
}

/// Whether a WebP is shorter than it says.
fn is_cut_webp(data: &[u8]) -> bool {
    /// A name and a length, which are not counted; and a byte that some programs count and do not write.
    const REST: usize = 8 + 1;
    let length = data.get(4..).and_then(<[u8]>::first_chunk::<4>);
    let length = length.and_then(|own| usize::try_from(u32::from_le_bytes(*own)).ok());
    length.is_some_and(|own| own > data.len().saturating_sub(8).saturating_add(REST - 8))
}

fn webp_film(data: &[u8], limits: Limits) -> Result<Option<Opened<'_>>, Fault> {
    let info = paranoid_webp::probe(data, limits!(paranoid_webp, limits))?;
    let Some(animation) = info.animation.filter(|own| own.frames > 1) else { return Ok(None) };
    let about = webp(data, Some(1), limits)?;
    let (about, mut film) =
        layered(about, animation.plays.into(), limits, webp_layers(data, limits)?)?;
    film.missing.is_damaged = is_cut_webp(data);
    Ok(Some((about, film)))
}

fn seen((own, inks): (impl Into<Pixels>, Inks)) -> (Pixels, Inks) {
    (own.into(), inks)
}

/// The formats that have one picture a file.
fn still(data: &[u8], format: Format, limits: Limits, fonts: &Asked) -> Result<Picture, Fault> {
    /// The image of a simple decoder.
    macro_rules! simple {
        ($codec:ident, $is_deeper:expr) => {{
            let image = $codec::decode(data, limits!($codec, limits))?;
            let (missing, is_deeper) = (cut(image.complete), $is_deeper);
            Ok(Picture { missing, is_deeper, ..Picture::new(image.raster) })
        }};
    }
    match format {
        Format::Jpeg => jpeg(data, limits),
        Format::Tiff => tiff(data, limits),
        Format::Psd => psd(data, limits),
        Format::Raw => raw(data, limits),
        Format::Svg => svg(data, limits, fonts),
        Format::Tga => simple!(paranoid_tga, false),
        Format::Qoi => simple!(paranoid_qoi, false),
        // All three are of light, in numbers with a point.
        Format::Exr => simple!(paranoid_exr, true),
        Format::Hdr => simple!(paranoid_hdr, true),
        Format::Dds => {
            simple!(paranoid_dds, paranoid_dds::probe(data, limits!(paranoid_dds, limits))?.light)
        }
        Format::Pnm | Format::Pam => {
            let info = paranoid_pnm::probe(data, limits!(paranoid_pnm, limits))?;
            simple!(paranoid_pnm, info.most > u16::from(u8::MAX))
        }
        Format::Bmp => {
            let info = paranoid_bmp::probe(data, limits!(paranoid_bmp, limits))?;
            let picture: Result<Picture, Fault> = simple!(paranoid_bmp, false);
            Ok(Picture { notes: Notes::of_profile(info.icc), ..picture? })
        }
        Format::Xcf => {
            let own = limits!(paranoid_xcf, limits);
            let info = paranoid_xcf::probe(data, own)?;
            let image = paranoid_xcf::decode(data, own)?;
            let missing = missing!(image.missing);
            let (is_deeper, notes) = (info.depth > 8, Notes::of_profile(info.icc));
            // What GIMP calls them.
            let tells_notes =
                !has_any(data, &[b"gimp-metadata", b"exif-data", b"gimp-image-metadata"]);
            Ok(Picture { missing, is_deeper, notes, tells_notes, ..Picture::new(image.raster) })
        }
        Format::Png
        | Format::Gif
        | Format::Webp
        | Format::Avif
        | Format::Heic
        | Format::Jxl
        | Format::Ico => decode(data, format, None, limits, fonts),
    }
}

/// A JPEG's density, in pixels for each metre. Without a unit it is none.
fn per_metre(x: u32, y: u32, unit: u8) -> Option<(u32, u32)> {
    // To the nearest: an inch is 0.0254 metres.
    let inches = |own: u32| own.saturating_mul(10_000).saturating_add(127) / 254;
    match unit {
        1 => Some((inches(x), inches(y))),
        2 => Some((x.saturating_mul(100), y.saturating_mul(100))),
        _ => None,
    }
}

fn jpeg(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
    use paranoid_jpeg::{Scale, Transform};
    let own = limits!(paranoid_jpeg, limits);
    let info = paranoid_jpeg::probe(data, own)?;
    // Inks are stored upside down, whether or not a marker says so, as every program takes them.
    let image = paranoid_jpeg::decode(data, Scale::Full, Transform::Auto, true, own)?;
    let orientation = info.exif.as_deref().and_then(orientation).unwrap_or(1);
    Ok(Picture {
        orientation,
        missing: cut(image.complete),
        notes: Notes {
            icc: info.icc,
            exif: info.exif,
            xmp: info.xmp,
            density: info.density.and_then(|own| per_metre(own.x.into(), own.y.into(), own.unit)),
            ..Notes::default()
        },
        ..Picture::new(image.raster)
    })
}

/// A TIFF's density, in pixels for each metre.
fn page_density(own: paranoid_tiff::Resolution) -> Option<(u32, u32)> {
    // Metres of a unit, as a fraction: centimetres, or inches, which are meant where nothing is said.
    let (units, metres) = match own.unit {
        Some(3) => (100, 1),
        None | Some(2) => (10_000, 254),
        Some(_) => return None,
    };
    let of = |(above, below): (u32, u32)| {
        let below = u64::from(below).saturating_mul(metres);
        let above = u64::from(above).saturating_mul(units).saturating_add(below / 2);
        above.checked_div(below).and_then(|own| u32::try_from(own).ok()).filter(|own| *own > 0)
    };
    of(own.x).zip(of(own.y))
}

fn tiff(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
    let tiff = Tiff::new(data);
    let own = limits!(paranoid_tiff, limits);
    let info = paranoid_tiff::probe(data, own)?;
    let is_deep = limits.is_deep && info.bits > 8;
    let (pixels, inks, is_complete): (Pixels, _, _) = if is_deep {
        let image = paranoid_tiff::decode_deep(data, own, &mut 0)?;
        let (own, inks) = inks_seen(image.deep, image.alpha.as_deref(), info.icc.as_deref())?;
        (own.into(), inks, image.complete)
    } else {
        let image = paranoid_tiff::decode(data, own)?;
        let (own, inks) = inks_seen(image.raster, image.alpha.as_deref(), info.icc.as_deref())?;
        (own.into(), inks, image.complete)
    };
    let exif = paranoid_tiff::exif(data, own)?;
    // A directory of EXIF that is there and damaged the decoder gives as none.
    let has_exif = tiff.is_some_and(|own| own.first().and_then(|at| own.find(at, EXIF)).is_some());
    Ok(Picture {
        tells_notes: exif.is_some() || !has_exif,
        inks,
        orientation: info.orientation,
        missing: cut(is_complete),
        // Those of 32 are numbers with a point.
        is_deeper: info.bits > if is_deep { 16 } else { 8 },
        count: tiff.map_or(1, Tiff::pages),
        notes: Notes {
            icc: info.icc,
            exif,
            xmp: info.xmp,
            density: info.resolution.and_then(page_density),
            ..Notes::default()
        },
        ..Picture::new(pixels)
    })
}

fn psd(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
    use paranoid_psd::Mode;
    let own = limits!(paranoid_psd, limits);
    let info = paranoid_psd::probe(data, own)?;
    let image = paranoid_psd::decode(data, own)?;
    Ok(Picture {
        missing: cut(image.complete),
        is_deeper: info.depth > 8,
        // The decoder makes colours of them itself.
        inks: if matches!(info.mode, Mode::Cmyk | Mode::Multichannel | Mode::Duotone) {
            Inks::ByRule
        } else {
            Inks::None
        },
        notes: Notes::of_profile(info.icc),
        // The numbers of these in Photoshop's list of things beside the picture: 1058 and 1060.
        tells_notes: !has_any(data, &[b"8BIM\x04\x22", b"8BIM\x04\x24"]),
        ..Picture::new(image.raster)
    })
}

/// The largest picture a camera put into its raw file, which the raw data itself is finer than.
fn raw(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
    let image = paranoid_raw::decode(data, None, limits!(paranoid_raw, limits))?;
    Ok(Picture {
        orientation: image.orientation,
        missing: cut(image.complete),
        is_deeper: true,
        tells_notes: false,
        ..Picture::new(image.raster)
    })
}

/// A drawing at the size it says itself, to the next whole pixel.
fn svg(data: &[u8], limits: Limits, fonts: &Asked) -> Result<Picture, Fault> {
    let unpacked = gzip::unpacked(data, limits.work);
    let (data, of_packing) = match &unpacked {
        Some((own, missing)) => (own.as_slice(), *missing),
        None => (data, Missing::default()),
    };
    let own = paranoid_svg::Limits {
        max_side: MAX_SIDE,
        max_pixels: limits.pixels,
        max_work: limits.work,
        ..paranoid_svg::Limits::default()
    };
    let mut work = 0;
    let info = paranoid_svg::probe(data, own, &mut work)?;
    let too_large = || Fault::new(Code::TooLarge, "the drawing is larger than the limit allows");
    let size = Size::new(
        whole_side(info.width).ok_or_else(too_large)?,
        whole_side(info.height).ok_or_else(too_large)?,
    );
    let size = size.filter(|size| size.pixels() <= limits.pixels).ok_or_else(too_large)?;
    let image = paranoid_svg::render(data, size, fonts, own, &mut work)?;
    let own = missing!(image.missing);
    let missing = Missing {
        is_damaged: own.is_damaged || of_packing.is_damaged,
        is_limited: own.is_limited || of_packing.is_limited,
        is_left_out: own.is_left_out,
    };
    Ok(Picture { missing, is_font_other: fonts.is_other(), ..Picture::new(image.raster) })
}

/// The next whole number, where it can be a side.
fn whole_side(length: f64) -> Option<u32> {
    let length = length.ceil().max(1.0);
    (length <= f64::from(MAX_SIDE)).then(|| {
        #[expect(
            clippy::as_conversions,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "whole, and from 1 to MAX_SIDE: no other conversion from f64 is to be had"
        )]
        let side = length as u32;
        side
    })
}

/// The pictures of an animated PNG.
fn png_layers(data: &[u8], limits: Limits) -> Result<Layers<'_>, Fault> {
    use paranoid_png::{Blend, Dispose};
    let mut frames = paranoid_png::Frames::new(data, limits!(paranoid_png, limits))?;
    Ok(Box::new(move || {
        let Some(frame) = frames.next_frame()? else { return Ok(None) };
        Ok(Some(Layer {
            at: (frame.x, frame.y),
            is_whole: frame.image.complete,
            raster: frame.image.raster,
            is_over: frame.blend == Blend::Over,
            after: match frame.dispose {
                Dispose::None => After::Stays,
                Dispose::Background => After::Cleared,
                Dispose::Previous => After::PutBack,
            },
            time: Time {
                above: frame.delay_num.into(),
                // Nothing below means hundredths (PNG, third edition, 11.3.6.2).
                below: if frame.delay_den == 0 { 100 } else { frame.delay_den.into() },
            },
        }))
    }))
}

/// Whether a PNG's pixels are grey, and so its profile.
fn is_grey_png(info: &paranoid_png::Info) -> bool {
    info.channels().count() < 3
}

fn png(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    let own = limits!(paranoid_png, limits);
    let info = paranoid_png::probe(data, own)?;
    let count = info.animation.as_ref().map_or(1, |animation| animation.frames);
    let has_cover =
        info.animation.as_ref().is_some_and(|own| own.frames > 0 && !own.default_is_first);
    let mut is_deep = false;
    let (pixels, is_whole): (Pixels, _) = match frame {
        Some(frame) if count > 1 || has_cover => {
            let size = (info.width, info.height);
            let (raster, is_whole) = composed(size, frame, count, png_layers(data, limits)?)?;
            (if is_grey_png(&info) { greyed(raster)? } else { raster }.into(), is_whole)
        }
        Some(frame) if frame != 1 => return Err(no_such_frame(count)),
        _ if limits.is_deep && info.bit_depth > 8 => {
            is_deep = true;
            let image = paranoid_png::decode_deep(data, own, &mut 0)?;
            (image.deep.into(), image.complete)
        }
        _ => {
            let image = paranoid_png::decode(data, own)?;
            (image.raster.into(), image.complete)
        }
    };
    Ok(Picture {
        missing: cut(is_whole),
        // The cover is one more.
        count: if has_cover && frame.is_none() { count.saturating_add(1) } else { count },
        is_deeper: info.bit_depth > 8 && !is_deep,
        orientation: info.exif.as_deref().and_then(orientation).unwrap_or(1),
        notes: Notes {
            icc: info.icc,
            exif: info.exif,
            xmp: info.xmp,
            // Its unit is a metre already.
            density: info.density.filter(|own| own.unit == 1).map(|own| (own.x, own.y)),
            srgb: info.srgb,
            gamma: info.gamma,
            chromaticities: info.chromaticities,
            cicp: info.cicp,
        },
        ..Picture::new(pixels)
    })
}

/// The pictures of a GIF.
fn gif_layers(data: &[u8], limits: Limits) -> Result<Layers<'_>, Fault> {
    use paranoid_gif::Dispose;
    let mut frames = paranoid_gif::Frames::new(data, limits!(paranoid_gif, limits))?;
    Ok(Box::new(move || {
        let Some(frame) = frames.next_frame()? else { return Ok(None) };
        // One of no pixels changes nothing, and is shown for its time.
        let is_empty = frame.rect.width == 0 || frame.rect.height == 0;
        let raster = if is_empty { nothing()? } else { frame.rgba()? };
        Ok(Some(Layer {
            at: (frame.rect.left.into(), frame.rect.top.into()),
            is_whole: frame.complete(),
            raster,
            is_over: true,
            after: match frame.dispose {
                _ if is_empty => After::Stays,
                Dispose::Unspecified | Dispose::Keep | Dispose::Reserved(_) => After::Stays,
                Dispose::Background => After::Cleared,
                Dispose::Previous => After::PutBack,
            },
            time: Time { above: frame.delay.into(), below: 100 },
        }))
    }))
}

/// One clear pixel.
fn nothing() -> Result<Raster, Fault> {
    let size = Size::new(1, 1).ok_or_else(no_memory)?;
    whole(size, Channels::RGBA, vec![0; 4])
}

fn gif(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    let info = paranoid_gif::probe(data, limits!(paranoid_gif, limits))?;
    let count = u32::try_from(info.images).unwrap_or(u32::MAX);
    if count == 0 {
        return Err(Fault::new(Code::Corrupt, "the file has no picture"));
    }
    let size = (u32::from(info.width), u32::from(info.height));
    let (raster, is_whole) = composed(size, frame.unwrap_or(1), count, gif_layers(data, limits)?)?;
    // An extension of this name holds XMP.
    let tells_notes = !has_any(data, &[b"XMP DataXMP"]);
    Ok(Picture { missing: cut(is_whole), count, tells_notes, ..Picture::new(raster) })
}

/// The pictures of an animated WebP.
fn webp_layers(data: &[u8], limits: Limits) -> Result<Layers<'_>, Fault> {
    use paranoid_webp::{Blend, Dispose};
    let mut frames = paranoid_webp::Frames::new(data, limits!(paranoid_webp, limits))?;
    Ok(Box::new(move || {
        let Some(frame) = frames.next_frame()? else { return Ok(None) };
        Ok(Some(Layer {
            at: (frame.x, frame.y),
            is_whole: frame.image.complete,
            raster: frame.image.raster,
            is_over: frame.blend == Blend::Over,
            after: match frame.dispose {
                Dispose::Keep => After::Stays,
                Dispose::Background => After::Cleared,
            },
            time: Time::milliseconds(frame.duration),
        }))
    }))
}

fn webp(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    let own = limits!(paranoid_webp, limits);
    let info = paranoid_webp::probe(data, own)?;
    let count = info.animation.as_ref().map_or(1, |animation| animation.frames);
    let (raster, is_whole) = if count > 1 {
        let size = (info.width, info.height);
        composed(size, frame.unwrap_or(1), count, webp_layers(data, limits)?)?
    } else {
        if frame.is_some_and(|frame| frame != 1) {
            return Err(no_such_frame(count));
        }
        let image = paranoid_webp::decode(data, own)?;
        (image.raster, image.complete)
    };
    Ok(Picture {
        missing: cut(is_whole),
        count,
        orientation: info.exif.as_deref().and_then(orientation).unwrap_or(1),
        notes: Notes { icc: info.icc, exif: info.exif, xmp: info.xmp, ..Notes::default() },
        ..Picture::new(raster)
    })
}

/// A format whose decoder gives each picture of a film whole.
macro_rules! film {
    ($name:ident, $film:ident, $track:expr, $codec:ident, $decode:expr, $exif:expr, $xmp:expr, $is_from_inks:expr) => {
        fn $name(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
            let own = limits!($codec, limits);
            let info = $codec::probe(data, own)?;
            let count = if info.plays.is_some() { $codec::count(data, own)? } else { 1 };
            let image = match frame {
                Some(frame) if frame == 0 || frame > count => return Err(no_such_frame(count)),
                Some(frame) if count > 1 => {
                    let mut frames = $codec::Frames::new(data, $codec::Way::default(), own)?;
                    let mut last = None;
                    for _ in 0..frame {
                        last = frames.next_frame()?;
                    }
                    last.ok_or_else(|| no_such_frame(count))?.image
                }
                _ => $decode(data, own)?,
            };
            let notes = $codec::metadata(data, own)?;
            let kept = |own: Option<Cow<'_, [u8]>>| own.map(Cow::into_owned);
            // What is there and damaged the decoder gives as none.
            let tells_notes = (notes.exif.is_some() || !has_any(data, $exif))
                && (notes.xmp.is_some() || !has_any(data, $xmp));
            Ok(Picture {
                missing: missing!(image.missing),
                count,
                is_deeper: info.depth > 8 || info.bright,
                inks: if $is_from_inks(&info) { Inks::ByRule } else { Inks::None },
                notes: Notes {
                    icc: $codec::profile(data, own)?.map(Into::into),
                    exif: kept(notes.exif),
                    xmp: kept(notes.xmp),
                    ..Notes::default()
                },
                is_turned: true,
                is_made_srgb: true,
                tells_notes,
                ..Picture::new(image.raster)
            })
        }

        fn $film(data: &[u8], limits: Limits) -> Result<Option<Opened<'_>>, Fault> {
            let own = limits!($codec, limits);
            let Some(plays) = $codec::probe(data, own)?.plays else { return Ok(None) };
            if $codec::count(data, own)? < 2 {
                return Ok(None);
            }
            let mut frames = $codec::Frames::new(data, $codec::Way::default(), own)?;
            let about = $name(data, Some(1), limits)?;
            let mut track = $track(data);
            let count = track.as_ref().map_or(about.count, |own: &Track<'_>| own.count);
            let source = move || {
                let Some(frame) = frames.next_frame()? else { return Ok(None) };
                Ok(Some(Shown {
                    missing: missing!(frame.image.missing),
                    raster: frame.image.raster,
                    time: match &mut track {
                        Some(track) => track.time(frame.duration),
                        None => Time::milliseconds(frame.duration),
                    },
                }))
            };
            let film = Film::new(&about, count, plays, limits.pixels, Box::new(source));
            Ok(Some((about, film)))
        }
    };
}

/// What the list of items of a file like HEIC calls EXIF.
const EXIF_ITEM: &[&[u8]] = &[b"Exif"];
/// And XMP.
const XMP_ITEM: &[&[u8]] = &[b"rdf+xml"];

film!(
    avif,
    avif_film,
    Track::of,
    paranoid_avif,
    paranoid_avif::decode,
    EXIF_ITEM,
    XMP_ITEM,
    |_| false
);
film!(
    heic,
    heic_film,
    Track::of,
    paranoid_heic,
    paranoid_heic::decode,
    EXIF_ITEM,
    XMP_ITEM,
    |_| false
);
film!(
    jxl,
    jxl_film,
    |_| None,
    paranoid_jxl,
    |data, own| paranoid_jxl::decode(data, None, own),
    &[b"Exif"],
    &[b"xml "],
    |info: &paranoid_jxl::Info| info.inks
);

/// The best picture of an icon, or one by its place in the file.
fn ico(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    let own = limits!(paranoid_ico, limits);
    let info = paranoid_ico::probe(data, own)?;
    let count = u32::try_from(info.entries.len()).unwrap_or(u32::MAX);
    let image = match frame {
        None => paranoid_ico::decode(data, None, own)?,
        Some(frame) => {
            let at = usize::try_from(frame).ok().and_then(|frame| frame.checked_sub(1));
            let entry = at.and_then(|at| info.entries.get(at));
            let entry = entry.ok_or_else(|| no_such_frame(count))?;
            paranoid_ico::decode_entry(data, entry, own, &mut 0)?
        }
    };
    Ok(Picture { missing: cut(image.complete), count, ..Picture::new(image.raster) })
}

#[cfg(test)]
mod tests {
    use super::whole_side;

    #[test]
    fn a_drawing_has_whole_sides() {
        for (length, side) in [
            (0.2, Some(1)),
            (10.0, Some(10)),
            (10.1, Some(11)),
            (1e6, Some(1_000_000)),
            (1e6 + 0.5, None),
            (f64::INFINITY, None),
        ] {
            assert_eq!(whole_side(length), side, "{length}");
        }
    }
}
