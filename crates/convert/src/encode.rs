//! A picture to bytes. The two formats here are a few words and then the samples as they are; whatever
//! has to be worked out is for paranoid-codecs.

use paranoid_pixels::{Channels, Raster};

use crate::fault::{Code, Fault};
use crate::format::Format;

/// A file in two pieces, so that the samples are not copied.
pub(crate) struct Encoded<'a> {
    pub(crate) head: String,
    pub(crate) body: &'a [u8],
}

impl Encoded<'_> {
    pub(crate) fn length(&self) -> u64 {
        u64::try_from(self.head.len().saturating_add(self.body.len())).unwrap_or(u64::MAX)
    }
}

/// PNM has grey and RGB, PAM these with alpha too (Netpbm's `pgm(5)`, `ppm(5)` and `pam(5)`).
pub(crate) fn encode(raster: &Raster, to: Format) -> Result<Encoded<'_>, Fault> {
    let (size, channels) = (raster.size(), raster.channels());
    let (width, height) = (size.width(), size.height());
    let grey_alpha = Channels::new(2, true);
    let head = if to == Format::Pnm && channels == Channels::GREY {
        format!("P5\n{width} {height}\n255\n")
    } else if to == Format::Pnm && channels == Channels::RGB {
        format!("P6\n{width} {height}\n255\n")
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
            "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {depth}\nMAXVAL 255\nTUPLTYPE {kind}\nENDHDR\n"
        )
    } else {
        return Err(cannot(to));
    };
    Ok(Encoded { head, body: raster.samples() })
}

fn cannot(to: Format) -> Fault {
    Fault::new(Code::Format, format!("{} cannot be written", to.name()))
}
