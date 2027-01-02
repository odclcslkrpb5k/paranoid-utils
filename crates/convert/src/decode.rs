//! Bytes to a picture: the one place that knows the decoders.

use std::borrow::Cow;

use paranoid_pixels::{Channels, Raster, Size};

use crate::colours::inks_seen;
use crate::fault::{Code, Fault};
use crate::format::{Format, is_inks};
use crate::gzip;
use crate::notes::{Notes, has_any, orientation};
use crate::picture::{Inks, Missing, Picture, Pixels, room, whole};
use crate::talk::Asked;
use crate::tiff::{EXIF, Tiff};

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

fn seen((own, inks): (impl Into<Pixels>, Inks)) -> (Pixels, Inks) {
    (own.into(), inks)
}

fn no_such_frame(count: u32) -> Fault {
    Fault::new(Code::NoSuchFrame, format!("the file has {count}, counted from 1"))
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

fn png(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    use paranoid_png::{Blend, Dispose};
    let own = limits!(paranoid_png, limits);
    let info = paranoid_png::probe(data, own)?;
    let count = info.animation.as_ref().map_or(1, |animation| animation.frames);
    let mut is_deep = false;
    let (pixels, missing): (Pixels, _) = match frame {
        Some(frame) if count > 1 => {
            let mut frames = paranoid_png::Frames::new(data, own)?;
            let (raster, missing) = composed((info.width, info.height), frame, count, || {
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
                }))
            })?;
            (raster.into(), missing)
        }
        Some(frame) if frame != 1 => return Err(no_such_frame(count)),
        _ if limits.is_deep && info.bit_depth > 8 => {
            is_deep = true;
            let image = paranoid_png::decode_deep(data, own, &mut 0)?;
            (image.deep.into(), cut(image.complete))
        }
        _ => {
            let image = paranoid_png::decode(data, own)?;
            (image.raster.into(), cut(image.complete))
        }
    };
    Ok(Picture {
        missing,
        count,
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

fn gif(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    use paranoid_gif::Dispose;
    let own = limits!(paranoid_gif, limits);
    let info = paranoid_gif::probe(data, own)?;
    let count = u32::try_from(info.images).unwrap_or(u32::MAX);
    let mut frames = paranoid_gif::Frames::new(data, own)?;
    let size = (u32::from(info.width), u32::from(info.height));
    let (raster, missing) = composed(size, frame.unwrap_or(1), count, || {
        let Some(frame) = frames.next_frame()? else { return Ok(None) };
        Ok(Some(Layer {
            at: (frame.rect.left.into(), frame.rect.top.into()),
            is_whole: frame.complete(),
            raster: frame.rgba()?,
            is_over: true,
            after: match frame.dispose {
                Dispose::Unspecified | Dispose::Keep | Dispose::Reserved(_) => After::Stays,
                Dispose::Background => After::Cleared,
                Dispose::Previous => After::PutBack,
            },
        }))
    })?;
    // An extension of this name holds XMP.
    let tells_notes = !has_any(data, &[b"XMP DataXMP"]);
    Ok(Picture { missing, count, tells_notes, ..Picture::new(raster) })
}

fn webp(data: &[u8], frame: Option<u32>, limits: Limits) -> Result<Picture, Fault> {
    use paranoid_webp::{Blend, Dispose};
    let own = limits!(paranoid_webp, limits);
    let info = paranoid_webp::probe(data, own)?;
    let count = info.animation.as_ref().map_or(1, |animation| animation.frames);
    let (raster, missing) = if count > 1 {
        let mut frames = paranoid_webp::Frames::new(data, own)?;
        composed((info.width, info.height), frame.unwrap_or(1), count, || {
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
            }))
        })?
    } else {
        if frame.is_some_and(|frame| frame != 1) {
            return Err(no_such_frame(count));
        }
        let image = paranoid_webp::decode(data, own)?;
        (image.raster, cut(image.complete))
    };
    Ok(Picture {
        missing,
        count,
        orientation: info.exif.as_deref().and_then(orientation).unwrap_or(1),
        notes: Notes { icc: info.icc, exif: info.exif, xmp: info.xmp, ..Notes::default() },
        ..Picture::new(raster)
    })
}

/// A format whose decoder gives each picture of a film whole.
macro_rules! film {
    ($name:ident, $codec:ident, $decode:expr, $exif:expr, $xmp:expr, $is_from_inks:expr) => {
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
    };
}

/// What the list of items of a file like HEIC calls EXIF.
const EXIF_ITEM: &[&[u8]] = &[b"Exif"];
/// And XMP.
const XMP_ITEM: &[&[u8]] = &[b"rdf+xml"];

film!(avif, paranoid_avif, paranoid_avif::decode, EXIF_ITEM, XMP_ITEM, |_| false);
film!(heic, paranoid_heic, paranoid_heic::decode, EXIF_ITEM, XMP_ITEM, |_| false);
film!(
    jxl,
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

/// One picture of an animation, which is drawn onto what the ones before it left.
struct Layer {
    at: (u32, u32),
    raster: Raster,
    is_whole: bool,
    /// Over what is there, by its alpha; else in its place.
    is_over: bool,
    after: After,
}

/// What becomes of a picture's place once it was shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Stays,
    Cleared,
    PutBack,
}

/// What is to be seen at picture `frame` of `count`, on a canvas of `size` that is clear at first. Every
/// one before it has to be drawn, and a damaged one leaves its mark on those after it.
fn composed(
    size: (u32, u32),
    frame: u32,
    count: u32,
    mut next: impl FnMut() -> Result<Option<Layer>, Fault>,
) -> Result<(Raster, Missing), Fault> {
    if frame == 0 || frame > count {
        return Err(no_such_frame(count));
    }
    let size = Size::new(size.0, size.1)
        .ok_or_else(|| Fault::new(Code::Corrupt, "a picture of no pixels"))?;
    let length = paranoid_pixels::sample_len(size, Channels::RGBA)
        .map_err(|error| Fault::new(Code::TooLarge, error.to_string()))?;
    let mut canvas = room(length)?;
    canvas.resize(length, 0);
    let mut is_whole = true;
    for number in 1..=frame {
        let Some(layer) = next()? else {
            return Err(Fault::new(Code::Corrupt, "the file ends before this picture"));
        };
        is_whole &= layer.is_whole;
        let is_last = number == frame;
        let before = if !is_last && layer.after == After::PutBack {
            Some(place_of(&canvas, size, &layer)?)
        } else {
            None
        };
        draw(&mut canvas, size, &layer, false);
        if let Some(raster) = before {
            let (at, is_whole, after) = (layer.at, true, After::Stays);
            draw(&mut canvas, size, &Layer { at, raster, is_whole, is_over: false, after }, false);
        } else if !is_last && layer.after == After::Cleared {
            draw(&mut canvas, size, &layer, true);
        }
    }
    Ok((whole(size, Channels::RGBA, canvas)?, cut(is_whole)))
}

/// What is on the canvas where a layer is to be. What of it lies outside is clear, and is never drawn.
fn place_of(canvas: &[u8], size: Size, layer: &Layer) -> Result<Raster, Fault> {
    let own = layer.raster.size();
    let length = paranoid_pixels::sample_len(own, Channels::RGBA)
        .map_err(|error| Fault::new(Code::TooLarge, error.to_string()))?;
    let mut samples = room(length)?;
    let bytes = |pixels: u32| usize::try_from(pixels).unwrap_or(usize::MAX).saturating_mul(4);
    let (stride, left, wide) = (bytes(size.width()), bytes(layer.at.0), bytes(own.width()));
    let top = usize::try_from(layer.at.1).unwrap_or(usize::MAX);
    for line in canvas.chunks_exact(stride).skip(top).zip(0..own.height()).map(|(line, _)| line) {
        let line = line.get(left..).unwrap_or_default();
        let line = line.get(..wide).unwrap_or(line);
        samples.extend_from_slice(line);
        samples.resize(samples.len().saturating_add(wide.saturating_sub(line.len())), 0);
    }
    samples.resize(length, 0);
    whole(own, Channels::RGBA, samples)
}

/// Draws a layer, or clears its place. What lies outside the canvas is not drawn.
fn draw(canvas: &mut [u8], size: Size, layer: &Layer, is_clearing: bool) {
    /// Samples a pixel of the canvas: RGBA.
    const SAMPLES: usize = 4;
    let count = layer.raster.channels().count();
    let has_alpha = layer.raster.channels().alpha();
    let usize_of = |number: u32| usize::try_from(number).unwrap_or(usize::MAX);
    let stride = usize_of(size.width()).saturating_mul(SAMPLES);
    let left = usize_of(layer.at.0).saturating_mul(SAMPLES);
    let lines = canvas.chunks_exact_mut(stride).skip(usize_of(layer.at.1));
    for (line, own) in lines.zip(0..layer.raster.size().height()) {
        let own = layer.raster.row(own).unwrap_or_default().chunks_exact(count);
        let places = line.get_mut(left..).unwrap_or_default().as_chunks_mut::<SAMPLES>().0;
        for (place, pixel) in places.iter_mut().zip(own) {
            if is_clearing {
                *place = [0; SAMPLES];
                continue;
            }
            let (colour, alpha) = match pixel {
                [colour @ .., alpha] if has_alpha => (colour, *alpha),
                colour => (colour, u8::MAX),
            };
            let [r, g, b] = match colour {
                [r, g, b] => [*r, *g, *b],
                [grey, ..] => [*grey; 3],
                [] => [0; 3],
            };
            *place = if layer.is_over { over([r, g, b, alpha], *place) } else { [r, g, b, alpha] };
        }
    }
}

/// One pixel over another, both with straight alpha.
fn over(own: [u8; 4], below: [u8; 4]) -> [u8; 4] {
    let ([r, g, b, alpha], [below_r, below_g, below_b, below_alpha]) = (own, below);
    if alpha == u8::MAX || below_alpha == 0 {
        return own;
    }
    // In 255ths of 255ths, so that nothing is rounded before the end.
    let mine = u32::from(alpha).saturating_mul(255);
    let theirs = u32::from(below_alpha).saturating_mul(255_u32.saturating_sub(alpha.into()));
    let all = mine.saturating_add(theirs);
    let half = all / 2;
    let mix = |own: u8, below: u8| {
        let sum = u32::from(own).saturating_mul(mine);
        let sum = sum.saturating_add(u32::from(below).saturating_mul(theirs)).saturating_add(half);
        u8::try_from(sum.checked_div(all).unwrap_or(0)).unwrap_or(u8::MAX)
    };
    let alpha = u8::try_from(all.saturating_add(127) / 255).unwrap_or(u8::MAX);
    [mix(r, below_r), mix(g, below_g), mix(b, below_b), alpha]
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Raster, Size};

    use super::{After, Layer, composed, over, whole_side};
    use crate::fault::{Code, Fault};

    fn layer(at: (u32, u32), pixel: [u8; 4], width: u32, is_over: bool, after: After) -> Layer {
        let samples = pixel.repeat(usize::try_from(width).unwrap());
        let raster = Raster::new(Size::new(width, 1).unwrap(), Channels::RGBA, samples).unwrap();
        Layer { at, raster, is_whole: pixel != DAMAGED, is_over, after }
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR: [u8; 4] = [0; 4];
    /// Stands for a picture that is not whole.
    const DAMAGED: [u8; 4] = [1, 2, 3, 255];

    /// What is seen at each picture of an animation three pixels wide.
    fn seen(layers: impl Fn() -> Vec<Layer>, frame: u32) -> (Vec<u8>, bool) {
        let mut all = layers().into_iter();
        let count = u32::try_from(layers().len()).unwrap();
        let (raster, missing) =
            composed((3, 1), frame, count, || Ok::<_, Fault>(all.next())).unwrap();
        (raster.into_samples(), missing.is_damaged)
    }

    #[test]
    fn an_animation_is_drawn_up_to_the_picture_asked_for() {
        let layers = || {
            vec![
                layer((0, 0), RED, 2, true, After::Stays),
                layer((1, 0), BLUE, 1, true, After::PutBack),
                layer((2, 0), BLUE, 9, true, After::Cleared),
                layer((0, 0), CLEAR, 1, true, After::Stays),
                layer((0, 0), CLEAR, 1, false, After::Stays),
            ]
        };
        assert_eq!(seen(layers, 1).0, [RED, RED, CLEAR].concat());
        assert_eq!(seen(layers, 2).0, [RED, BLUE, CLEAR].concat());
        assert_eq!(seen(layers, 3).0, [RED, RED, BLUE].concat());
        assert_eq!(seen(layers, 4).0, [RED, RED, CLEAR].concat());
        assert_eq!(seen(layers, 5).0, [CLEAR, RED, CLEAR].concat());
    }

    #[test]
    fn damage_is_told_of_every_later_picture() {
        let layers = || {
            vec![
                layer((0, 0), RED, 3, true, After::Stays),
                layer((0, 0), DAMAGED, 1, true, After::Stays),
                layer((0, 0), BLUE, 1, true, After::Stays),
            ]
        };
        assert_eq!([1, 2, 3].map(|frame| seen(layers, frame).1), [false, true, true]);
    }

    #[test]
    fn a_picture_that_is_not_there_is_an_error() {
        for (frame, code) in [(0, Code::NoSuchFrame), (3, Code::NoSuchFrame), (2, Code::Corrupt)] {
            let mut one = Some(layer((0, 0), RED, 1, true, After::Stays));
            let error = composed((1, 1), frame, 2, || Ok(one.take())).unwrap_err();
            assert_eq!(error.code, code);
        }
    }

    #[test]
    fn alpha_over_alpha() {
        // By hand, in 255ths of 255ths: the upper has a share of 128 · 255 = 32640, the lower 128 · 127 =
        // 16256, together 48896. 200 · 32640 / 48896 = 133.5, 100 · 16256 / 48896 = 33.2, 48896 / 255 = 191.7.
        assert_eq!(over([200, 0, 0, 128], [0, 100, 0, 128]), [134, 33, 0, 192]);
        assert_eq!(over([1, 2, 3, 0], RED), RED);
        assert_eq!(over([1, 2, 3, 7], CLEAR), [1, 2, 3, 7]);
    }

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
