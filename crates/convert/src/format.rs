//! The formats: their names, how each is recognised, and which can be written.

use paranoid_pixels::Channels;

use crate::gzip;

/// A format of pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
    Avif,
    Heic,
    Jxl,
    Tiff,
    Bmp,
    Ico,
    Tga,
    Pnm,
    Pam,
    Qoi,
    Dds,
    Exr,
    Hdr,
    Psd,
    Xcf,
    Raw,
    Svg,
}

/// What is known of a format.
pub(crate) struct Facts {
    pub(crate) format: Format,
    pub(crate) name: &'static str,
    /// The first is the one given to a file that is written.
    pub(crate) extensions: &'static [&'static str],
    pub(crate) is_written: bool,
}

const fn read(format: Format, name: &'static str, extensions: &'static [&'static str]) -> Facts {
    Facts { format, name, extensions, is_written: false }
}

const fn written(format: Format, name: &'static str, extensions: &'static [&'static str]) -> Facts {
    Facts { format, name, extensions, is_written: true }
}

/// Every format, once: its name in a request, and the extensions it goes by.
pub(crate) static FORMATS: [Facts; 21] = [
    written(Format::Png, "png", &["png", "apng"]),
    written(Format::Jpeg, "jpeg", &["jpg", "jpeg", "jpe", "jfif"]),
    written(Format::Gif, "gif", &["gif"]),
    read(Format::Webp, "webp", &["webp"]),
    read(Format::Avif, "avif", &["avif", "avifs"]),
    read(Format::Heic, "heic", &["heic", "heif", "heics", "hif"]),
    read(Format::Jxl, "jxl", &["jxl"]),
    read(Format::Tiff, "tiff", &["tif", "tiff"]),
    read(Format::Bmp, "bmp", &["bmp", "dib"]),
    read(Format::Ico, "ico", &["ico", "cur"]),
    read(Format::Tga, "tga", &["tga", "tpic", "icb", "vda", "vst"]),
    written(Format::Pnm, "pnm", &["pnm", "ppm", "pgm"]),
    written(Format::Pam, "pam", &["pam"]),
    read(Format::Qoi, "qoi", &["qoi"]),
    read(Format::Dds, "dds", &["dds"]),
    read(Format::Exr, "exr", &["exr"]),
    read(Format::Hdr, "hdr", &["hdr", "rgbe", "pic"]),
    read(Format::Psd, "psd", &["psd", "psb"]),
    read(Format::Xcf, "xcf", &["xcf"]),
    read(
        Format::Raw,
        "raw",
        &[
            "dng", "cr2", "cr3", "crw", "raf", "nef", "nrw", "orf", "rw2", "pef", "srw", "arw",
            "sr2",
        ],
    ),
    read(Format::Svg, "svg", &["svg", "svgz"]),
];

impl Format {
    pub(crate) fn facts(self) -> Option<&'static Facts> {
        FORMATS.iter().find(|facts| facts.format == self)
    }

    pub(crate) fn name(self) -> &'static str {
        self.facts().map_or("", |facts| facts.name)
    }

    pub(crate) fn is_written(self) -> bool {
        self.facts().is_some_and(|facts| facts.is_written)
    }

    /// By name or by extension, in letters of either case.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        FORMATS
            .iter()
            .find(|facts| facts.name == name || facts.extensions.contains(&name.as_str()))
            .map(|facts| facts.format)
    }

    /// Whether a file of this format, which is written, can hold alpha.
    pub(crate) fn holds_alpha(self) -> bool {
        matches!(self, Self::Png | Self::Gif | Self::Pam)
    }

    /// Whether a file of this format, which is written, can hold an animation.
    pub(crate) fn holds_films(self) -> bool {
        matches!(self, Self::Png | Self::Gif)
    }

    /// Whether a file of this format, which is written, can hold samples of 16 bits.
    pub(crate) fn holds_depth(self) -> bool {
        matches!(self, Self::Png | Self::Pnm | Self::Pam)
    }

    /// The format of `data`, by what it holds. TGA has no mark of its own, and is never found so.
    pub(crate) fn of(data: &[u8]) -> Option<Self> {
        /// Where each of these files begins with a mark that no other does.
        const MARKS: [(&[u8], Format); 13] = [
            (b"\x89PNG\r\n\x1a\n", Format::Png),
            (b"\xff\xd8\xff", Format::Jpeg),
            (b"GIF87a", Format::Gif),
            (b"GIF89a", Format::Gif),
            (b"qoif", Format::Qoi),
            (b"8BPS", Format::Psd),
            (b"gimp xcf ", Format::Xcf),
            (b"DDS ", Format::Dds),
            (b"\x76\x2f\x31\x01", Format::Exr),
            (b"#?", Format::Hdr),
            (b"\xff\x0a", Format::Jxl),
            (b"\0\0\0\x0cJXL \r\n\x87\n", Format::Jxl),
            (b"BM", Format::Bmp),
        ];
        // Many camera raw files are TIFF files by their form, so these are asked first.
        if is_raw(data) {
            return Some(Self::Raw);
        }
        if let Some((_, format)) = MARKS.iter().find(|(mark, _)| data.starts_with(mark)) {
            return Some(*format);
        }
        match data {
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(Self::Webp),
            [b'I', b'I', b'*' | b'+', 0, ..] | [b'M', b'M', 0, b'*' | b'+', ..] => Some(Self::Tiff),
            [b'P', b'7', b'\n' | b'\r', ..] => Some(Self::Pam),
            [b'P', b'1'..=b'6', space, ..] if space.is_ascii_whitespace() => Some(Self::Pnm),
            // Gzip: of all that is read here, only drawings are packed so.
            _ if data.starts_with(gzip::MARK) => Some(Self::Svg),
            [0, 0, 1 | 2, 0, ..] if is_icon(data) => Some(Self::Ico),
            _ => of_brands(data).or_else(|| is_svg(data).then_some(Self::Svg)),
        }
    }
}

/// Whether an icon's list of pictures makes sense. Its first four bytes are also those of a TGA.
fn is_icon(data: &[u8]) -> bool {
    let Some(count) = data.get(4..).and_then(<[u8]>::first_chunk::<2>) else { return false };
    let Some(place) = data.get(18..).and_then(<[u8]>::first_chunk::<4>) else { return false };
    let list = u32::from(u16::from_le_bytes(*count)).saturating_mul(16).saturating_add(6);
    // The first picture lies behind the list. (A byte that should be 0 is 255 in some programs' icons.)
    list > 6 && u32::from_le_bytes(*place) >= list
}

fn is_raw(data: &[u8]) -> bool {
    /// Enough to tell a raw file from a TIFF file, which is all that is asked here.
    const TELLING: paranoid_raw::Limits =
        paranoid_raw::Limits { max_side: u32::MAX, max_pixels: u64::MAX, max_work: 1 << 24 };
    !matches!(paranoid_raw::probe(data, TELLING), Err(paranoid_raw::Error::NotRaw))
}

/// The format that an ISO media file says it is compatible with.
fn of_brands(data: &[u8]) -> Option<Format> {
    let (size, rest) = data.split_first_chunk::<4>()?;
    let brands = rest.strip_prefix(b"ftyp")?;
    let length = usize::try_from(u32::from_be_bytes(*size)).ok()?.checked_sub(8)?;
    let brands = brands.get(..length).unwrap_or(brands).as_chunks::<4>().0;
    let has = |wanted: &[&[u8; 4]]| brands.iter().any(|brand| wanted.contains(&brand));
    if has(&[b"avif", b"avis"]) {
        Some(Format::Avif)
    } else if has(&[b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1"]) {
        Some(Format::Heic)
    } else {
        None
    }
}

/// Whether the first element is `svg`, with any prefix.
fn is_svg(data: &[u8]) -> bool {
    /// How far the first element may be: comments and declarations come before it.
    const FAR: usize = 1 << 16;
    let window = data.get(..FAR).unwrap_or(data);
    let mut rest = window.strip_prefix(b"\xef\xbb\xbf").unwrap_or(window);
    loop {
        rest = rest.trim_ascii_start();
        let end: &[u8] = if rest.starts_with(b"<?") {
            b"?>"
        } else if rest.starts_with(b"<!--") {
            b"-->"
        } else if rest.starts_with(b"<!") {
            // With declarations of its own in brackets, or without.
            let inside = rest.iter().position(|byte| *byte == b'[');
            let close = rest.iter().position(|byte| *byte == b'>');
            if inside.is_some() && inside < close { b"]>" } else { b">" }
        } else {
            break;
        };
        let Some(at) = rest.windows(end.len()).position(|window| window == end) else {
            return false;
        };
        rest = rest.get(at.saturating_add(end.len())..).unwrap_or_default();
    }
    let Some(name) = rest.strip_prefix(b"<") else { return false };
    let name = name
        .split(|byte| byte.is_ascii_whitespace() || matches!(byte, b'>' | b'/'))
        .next()
        .unwrap_or_default();
    name.rsplit(|byte| *byte == b':').next() == Some(b"svg")
}

/// Whether the last of four channels is ink, and not alpha.
pub(crate) fn is_inks(channels: Channels) -> bool {
    channels.count() == 4 && !channels.alpha()
}
