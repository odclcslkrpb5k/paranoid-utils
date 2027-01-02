//! A picture to bytes. PNM and PAM are a few words and then the samples as they are, and are made here;
//! whatever has to be worked out is for paranoid-codecs.

use std::borrow::Cow;

use paranoid_pixels::{Channels, Raster, Size};

use crate::fault::{Code, Fault};
use crate::format::Format;
use crate::notes::Notes;
use crate::options::{Chroma, Settings};
use crate::picture::{Pixels, room};

/// A file in two pieces, so that the samples are not copied.
pub(crate) struct Encoded<'a> {
    pub(crate) head: String,
    pub(crate) body: Cow<'a, [u8]>,
}

impl Encoded<'_> {
    pub(crate) fn length(&self) -> u64 {
        u64::try_from(self.head.len().saturating_add(self.body.len())).unwrap_or(u64::MAX)
    }
}

/// `notes` are those that go along: [`Notes::fitted`].
pub(crate) fn encode<'a>(
    pixels: &'a Pixels,
    to: Format,
    notes: &Notes,
    settings: &Settings,
) -> Result<Encoded<'a>, Fault> {
    if to == Format::Png {
        return Ok(Encoded { head: String::new(), body: png(pixels, notes)?.into() });
    }
    let raster = match pixels {
        Pixels::Eight(raster) => raster,
        Pixels::Sixteen(_) => return plain(pixels, to),
    };
    let file = if to == Format::Jpeg {
        jpeg(raster, notes, settings)?
    } else if to == Format::Gif {
        gif(raster)?
    } else {
        return plain(pixels, to);
    };
    Ok(Encoded { head: String::new(), body: file.into() })
}

/// The encoders' errors. Only a size can be the picture's fault; the rest would be ours.
macro_rules! fault {
    ($codec:ident) => {
        |error: $codec::Error| {
            let code = if matches!(error, $codec::Error::BadSize) {
                Code::TooLarge
            } else if matches!(error, $codec::Error::AllocationFailed) {
                Code::OutOfMemory
            } else {
                Code::ConverterCrashed
            };
            Fault::new(code, error.to_string())
        }
    };
}

pub(crate) use fault;

pub(crate) fn count(channels: Channels) -> u8 {
    u8::try_from(channels.count()).unwrap_or(u8::MAX)
}

/// XMP as text, which is all that [`Notes::fitted`] lets through.
fn text(xmp: Option<&[u8]>) -> Option<&str> {
    xmp.and_then(|xmp| std::str::from_utf8(xmp).ok())
}

/// What a PNG tells beside its pixels.
pub(crate) fn png_facts(notes: &Notes) -> paranoid_topng::Facts<'_> {
    paranoid_topng::Facts {
        cicp: notes.cicp,
        icc: notes.icc.as_deref(),
        srgb: notes.srgb,
        gamma: notes.gamma,
        chromaticities: notes.chromaticities,
        density: notes.density.map(|(across, down)| (across, down, true)),
        exif: notes.exif.as_deref(),
        xmp: text(notes.xmp.as_deref()),
        ..paranoid_topng::Facts::default()
    }
}

fn png(pixels: &Pixels, notes: &Notes) -> Result<Vec<u8>, Fault> {
    use paranoid_topng::{Effort, Picture, Samples, encode};
    let picture = Picture {
        width: pixels.size().width(),
        height: pixels.size().height(),
        channels: count(pixels.channels()),
        samples: match pixels {
            Pixels::Eight(own) => Samples::Eight(own.samples()),
            Pixels::Sixteen(own) => Samples::Sixteen(own.samples()),
        },
    };
    encode(&picture, &png_facts(notes), Effort::Normal).map_err(fault!(paranoid_topng))
}

fn jpeg(raster: &Raster, notes: &Notes, settings: &Settings) -> Result<Vec<u8>, Fault> {
    use paranoid_tojpeg::{Colours, Facts, Picture, Ways, encode};
    let picture = Picture {
        width: raster.size().width(),
        height: raster.size().height(),
        channels: count(raster.channels()),
        samples: raster.samples(),
    };
    let colours = match settings.chroma {
        None | Some(Chroma::Full) => Colours::Full,
        Some(Chroma::Half) => Colours::Half,
    };
    let ways = Ways { quality: settings.quality(), colours, ..Ways::default() };
    // To the nearest, for each inch of 0.0254 metres.
    let an_inch = |own: u32| {
        let own = u64::from(own).saturating_mul(254).saturating_add(5_000) / 10_000;
        u16::try_from(own).ok().filter(|own| *own > 0)
    };
    let density = notes.density.and_then(|(x, y)| an_inch(x).zip(an_inch(y)));
    let facts = Facts {
        icc: notes.icc.as_deref(),
        exif: notes.exif.as_deref(),
        xmp: text(notes.xmp.as_deref()),
        density,
    };
    encode(&picture, &ways, &facts).map_err(fault!(paranoid_tojpeg))
}

fn gif(raster: &Raster) -> Result<Vec<u8>, Fault> {
    use paranoid_togif::{Picture, Ways, encode};
    let picture = Picture {
        width: raster.size().width(),
        height: raster.size().height(),
        channels: count(raster.channels()),
        samples: raster.samples(),
    };
    encode(&picture, Ways::default()).map_err(fault!(paranoid_togif))
}

/// PNM has grey and RGB, PAM these with alpha too (Netpbm's `pgm(5)`, `ppm(5)` and `pam(5)`).
fn plain(pixels: &Pixels, to: Format) -> Result<Encoded<'_>, Fault> {
    let (body, most): (Cow<'_, [u8]>, _) = match pixels {
        Pixels::Eight(own) => (own.samples().into(), u16::from(u8::MAX)),
        Pixels::Sixteen(own) => {
            let mut bytes = room(own.samples().len().saturating_mul(2))?;
            // The higher byte comes first in both formats.
            bytes.extend(own.samples().iter().flat_map(|sample| sample.to_be_bytes()));
            (bytes.into(), u16::MAX)
        }
    };
    Ok(Encoded { head: head(pixels.size(), pixels.channels(), most, to)?, body })
}

fn head(size: Size, channels: Channels, most: u16, to: Format) -> Result<String, Fault> {
    let (width, height) = (size.width(), size.height());
    let grey_alpha = Channels::new(2, true);
    let head = if to == Format::Pnm && channels == Channels::GREY {
        format!("P5\n{width} {height}\n{most}\n")
    } else if to == Format::Pnm && channels == Channels::RGB {
        format!("P6\n{width} {height}\n{most}\n")
    } else if to == Format::Pam {
        let kind = match channels {
            Channels::GREY => "GRAYSCALE",
            Channels::RGB => "RGB",
            Channels::RGBA => "RGB_ALPHA",
            own if Some(own) == grey_alpha => "GRAYSCALE_ALPHA",
            _ => return Err(cannot(to)),
        };
        let depth = channels.count();
        format!(
            "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL {most}\nTUPLTYPE {kind}\nENDHDR\n"
        )
    } else {
        return Err(cannot(to));
    };
    Ok(head)
}

fn cannot(to: Format) -> Fault {
    Fault::new(Code::Format, format!("{} cannot be written", to.name()))
}
