//! Bytes to a picture: the one place that knows the decoders.

use paranoid_pixels::{Channels, Raster, Size};

use crate::fault::{Code, Fault};
use crate::format::Format;
use crate::picture::{Missing, Picture, room, whole};

/// What one picture may cost.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub(crate) pixels: u64,
    /// In the decoders' units, of about a nanosecond.
    pub(crate) work: u64,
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
    paranoid_png: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_jpeg: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_gif: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_webp: Truncated => Damaged, Corrupt(what) => Corrupt;
    paranoid_avif: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_heic: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_jxl: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_tiff: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_bmp: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_ico: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_tga: Truncated => Damaged, Corrupt(what) => Corrupt;
    paranoid_pnm: Truncated => Damaged, Corrupt(what) => Corrupt;
    paranoid_qoi: Truncated => Damaged, Corrupt(what) => Corrupt;
    paranoid_dds: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_exr: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_hdr: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
    paranoid_psd: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported,
        NoPicture => Unsupported;
    paranoid_xcf: Truncated => Damaged, Corrupt(what) => Corrupt, Unsupported(what) => Unsupported;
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
) -> Result<Picture, Fault> {
    let picture = match format {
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
                return Err(no_such_frame(1));
            }
            still(data, format, limits)
        }
    }?;
    if picture.raster.size().pixels() > limits.pixels {
        return Err(Fault::new(Code::TooLarge, "the picture is larger than the limit allows"));
    }
    Ok(picture)
}

fn no_such_frame(count: u32) -> Fault {
    Fault::new(Code::NoSuchFrame, format!("the file has {count}, counted from 1"))
}

/// The formats that have one picture a file.
fn still(data: &[u8], format: Format, limits: Limits) -> Result<Picture, Fault> {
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
        Format::Svg => svg(data, limits),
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
            Ok(Picture { has_profile: info.icc.is_some(), ..picture? })
        }
        Format::Xcf => {
            let own = limits!(paranoid_xcf, limits);
            let info = paranoid_xcf::probe(data, own)?;
            let image = paranoid_xcf::decode(data, own)?;
            let missing = missing!(image.missing);
            let (is_deeper, has_profile) = (info.depth > 8, info.icc.is_some());
            Ok(Picture { missing, is_deeper, has_profile, ..Picture::new(image.raster) })
        }
        Format::Png
        | Format::Gif
        | Format::Webp
        | Format::Avif
        | Format::Heic
        | Format::Jxl
        | Format::Ico => decode(data, format, None, limits),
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
        has_profile: info.icc.is_some(),
        has_exif: info.exif.is_some(),
        has_xmp: info.xmp.is_some(),
        ..Picture::new(image.raster)
    })
}

fn tiff(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
    let own = limits!(paranoid_tiff, limits);
    let info = paranoid_tiff::probe(data, own)?;
    let image = paranoid_tiff::decode(data, own)?;
    Ok(Picture {
        orientation: info.orientation,
        missing: cut(image.complete),
        is_deeper: info.bits > 8,
        has_profile: info.icc.is_some(),
        has_xmp: info.xmp.is_some(),
        ..Picture::new(image.raster)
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
        is_from_inks: matches!(info.mode, Mode::Cmyk | Mode::Multichannel | Mode::Duotone),
        has_profile: info.icc.is_some(),
        tells_notes: false,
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
fn svg(data: &[u8], limits: Limits) -> Result<Picture, Fault> {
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
    let image = paranoid_svg::render(data, size, &paranoid_svg::NoFonts, own, &mut work)?;
    Ok(Picture { missing: missing!(image.missing), ..Picture::new(image.raster) })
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
    let (raster, missing) = match frame {
        Some(frame) if count > 1 => {
            let mut frames = paranoid_png::Frames::new(data, own)?;
            composed((info.width, info.height), frame, count, || {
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
            })?
        }
        Some(frame) if frame != 1 => return Err(no_such_frame(count)),
        _ => {
            let image = paranoid_png::decode(data, own)?;
            (image.raster, cut(image.complete))
        }
    };
    Ok(Picture {
        missing,
        count,
        is_deeper: info.bit_depth > 8,
        has_profile: info.icc.is_some(),
        has_exif: info.exif.is_some(),
        has_xmp: info.xmp.is_some(),
        orientation: info.exif.as_deref().and_then(orientation).unwrap_or(1),
        ..Picture::new(raster)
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
    Ok(Picture { missing, count, ..Picture::new(raster) })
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
        has_profile: info.icc.is_some(),
        has_exif: info.exif.is_some(),
        has_xmp: info.xmp.is_some(),
        orientation: info.exif.as_deref().and_then(orientation).unwrap_or(1),
        ..Picture::new(raster)
    })
}

/// A format whose decoder gives each picture of a film whole.
macro_rules! film {
    ($name:ident, $codec:ident, $decode:expr) => {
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
            Ok(Picture {
                missing: missing!(image.missing),
                count,
                is_deeper: info.depth > 8 || info.bright,
                has_profile: $codec::profile(data, own)?.is_some(),
                tells_notes: false,
                ..Picture::new(image.raster)
            })
        }
    };
}

film!(avif, paranoid_avif, paranoid_avif::decode);
film!(heic, paranoid_heic, paranoid_heic::decode);
film!(jxl, paranoid_jxl, |data, own| paranoid_jxl::decode(data, None, own));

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
            return Err(Fault::new(Code::Damaged, "the file ends before this picture"));
        };
        is_whole &= layer.is_whole;
        let is_last = number == frame;
        let before = if !is_last && layer.after == After::PutBack {
            let mut copy = room(length)?;
            copy.extend_from_slice(&canvas);
            Some(copy)
        } else {
            None
        };
        draw(&mut canvas, size, &layer, false);
        if let Some(before) = before {
            canvas = before;
        } else if !is_last && layer.after == After::Cleared {
            draw(&mut canvas, size, &layer, true);
        }
    }
    Ok((whole(size, Channels::RGBA, canvas)?, cut(is_whole)))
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

/// The orientation an EXIF block records (tag 0x0112 of its first directory), if it is one there is.
fn orientation(exif: &[u8]) -> Option<u8> {
    /// The tag.
    const ORIENTATION: u16 = 0x0112;
    /// An entry: its tag, its type, a count, and the value or where it is.
    const ENTRY: usize = 12;
    let data = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let is_little = match data.first_chunk::<4>()? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let bytes = *data.get(at..)?.first_chunk::<2>()?;
        Some(if is_little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    };
    let place = *data.get(4..)?.first_chunk::<4>()?;
    let place = if is_little { u32::from_le_bytes(place) } else { u32::from_be_bytes(place) };
    let place = usize::try_from(place).ok()?;
    let first = place.checked_add(2)?;
    (0..usize::from(short(place)?)).find_map(|number| {
        let entry = first.checked_add(number.checked_mul(ENTRY)?)?;
        if short(entry)? != ORIENTATION || short(entry.checked_add(2)?)? != 3 {
            return None;
        }
        u8::try_from(short(entry.checked_add(8)?)?).ok().filter(|known| (1..=8).contains(known))
    })
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Raster, Size};

    use super::{After, Layer, composed, orientation, over, whole_side};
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
        for (frame, code) in [(0, Code::NoSuchFrame), (3, Code::NoSuchFrame), (2, Code::Damaged)] {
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
    fn the_orientation_is_found_in_either_byte_order() {
        let little = b"II*\0\x08\0\0\0\x02\0\x0f\x01\x02\0\x01\0\0\0\0\0\0\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        let big = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        assert_eq!(orientation(little), Some(6));
        assert_eq!(orientation(big), Some(8));
        for length in 0..big.len() - 2 {
            assert_eq!(orientation(&big[..length]), None, "{length}");
        }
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
