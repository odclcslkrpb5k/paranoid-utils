//! What a file tells of its picture beside the pixels, and how it goes into another.

use paranoid_pixels::Channels;

use crate::format::Format;
use crate::tiff::{EXIF, ORIENTATION, SHORT, Tiff};

/// As the file had it, but for what the decoder took off it. Profiles are not looked into beyond their kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    pub(crate) icc: Option<Vec<u8>>,
    /// As TIFF has it.
    pub(crate) exif: Option<Vec<u8>>,
    pub(crate) xmp: Option<Vec<u8>>,
    /// Pixels for each metre, across and down.
    pub(crate) density: Option<(u32, u32)>,
    // What a PNG says of its colours without a profile, in PNG's numbers.
    pub(crate) srgb: Option<u8>,
    pub(crate) gamma: Option<u32>,
    pub(crate) chromaticities: Option<[u32; 8]>,
    pub(crate) cicp: Option<[u8; 4]>,
}

/// The longest profile of a JPEG, in bytes: 255 segments.
const LONGEST_PROFILE: usize = 255 * 65_519;

/// The kind of colour a profile is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    Grey,
    Rgb,
    Other,
}

impl Notes {
    pub(crate) fn of_profile(icc: Option<Vec<u8>>) -> Self {
        Self { icc, ..Self::default() }
    }

    /// What the profile is for, which its header says at byte 16 (ICC.1:2022, 7.2.6).
    pub(crate) fn profile(&self) -> Option<Profile> {
        let kind = self.icc.as_ref()?.get(16..20);
        Some(match kind {
            Some(b"GRAY") => Profile::Grey,
            Some(b"RGB ") => Profile::Rgb,
            _ => Profile::Other,
        })
    }

    /// Whether the colours are said to be others than sRGB's, without a profile.
    pub(crate) fn is_other_than_srgb(&self) -> bool {
        /// sRGB in H.273's numbers, as a PNG has them.
        const SRGB: [u8; 4] = [1, 13, 0, 1];
        if let Some(cicp) = self.cicp {
            return cicp != SRGB;
        }
        self.icc.is_none() && self.srgb.is_none() && !self.is_nearly_srgb()
    }

    /// Whether the gamma and the colours, as far as there are any, are sRGB's but for rounding.
    pub(crate) fn is_nearly_srgb(&self) -> bool {
        /// Its gamma as PNG advises to write it, and how far off it may be: both 1/2.2 and 0.4546 are met.
        const GAMMA: (u32, u32) = (45_455, 200);
        /// Its white, red, green and blue, and how far off each number may be: old programs of Adobe's write them rounded down.
        const PRIMARIES: ([u32; 8], u32) =
            ([31_270, 32_900, 64_000, 33_000, 30_000, 60_000, 15_000, 6_000], 100);
        let is_near = |own: [u32; 8]| {
            own.iter().zip(PRIMARIES.0).all(|(own, its)| own.abs_diff(its) <= PRIMARIES.1)
        };
        self.gamma.is_none_or(|own| own.abs_diff(GAMMA.0) <= GAMMA.1)
            && self.chromaticities.is_none_or(is_near)
    }

    /// Whether nothing but EXIF says what the colours are.
    pub(crate) fn is_silent(&self) -> bool {
        self.icc.is_none()
            && self.cicp.is_none()
            && self.srgb.is_none()
            && self.gamma.is_none()
            && self.chromaticities.is_none()
    }

    /// Whether the profile, if there is one, has room in a JPEG.
    pub(crate) fn has_short_profile(&self) -> bool {
        self.icc.as_ref().is_some_and(|own| own.len() <= LONGEST_PROFILE)
    }

    /// Whether EXIF says that the colours are Adobe RGB, as many cameras do.
    pub(crate) fn is_adobe_by_exif(&self) -> bool {
        let sign = |exif: &Vec<u8>| {
            let tiff = Tiff::new(exif)?;
            // That they are sRGB's goes against the sign, which may be left over.
            let is_srgb = colours_place(tiff).and_then(|at| tiff.short(at)) == Some(EXIF_SRGB);
            let at = sign_place(tiff).filter(|_| !is_srgb)?;
            Some(exif.get(at..at.checked_add(3)?)? == b"R03")
        };
        self.exif.as_ref().and_then(sign) == Some(true)
    }

    /// Says that the colours are sRGB's, as they are now.
    pub(crate) fn set_srgb(&mut self) {
        /// A PNG's number for colours that are to look right rather than to measure right.
        const BY_LOOK: u8 = 0;
        (self.icc, self.cicp, self.gamma, self.chromaticities) = (None, None, None, None);
        self.srgb = Some(BY_LOOK);
        if let Some(exif) = &mut self.exif {
            set_srgb_in_exif(exif);
        }
    }

    /// Takes away what cannot go with pixels of these `channels` into a file of format `to`.
    pub(crate) fn fitted(self, to: Format, channels: Channels, is_stripped: bool) -> Self {
        /// The longest EXIF and XMP in one segment of a JPEG, 65,535 bytes with its length and a name.
        const LONGEST: (usize, usize) = (65_535 - 2 - 6, 65_535 - 2 - 29);
        let is_png = to == Format::Png;
        if !is_png && to != Format::Jpeg {
            return Self::default();
        }
        let wanted = if channels.count() < 3 { Profile::Grey } else { Profile::Rgb };
        let is_fitting = self.profile() == Some(wanted);
        let is_long = |own: &Vec<u8>, most: usize| !is_png && own.len() > most;
        Self {
            icc: self.icc.filter(|own| is_fitting && !is_long(own, LONGEST_PROFILE)),
            exif: self.exif.filter(|own| !is_stripped && !is_long(own, LONGEST.0)),
            xmp: self.xmp.filter(|own| {
                !is_stripped && !is_long(own, LONGEST.1) && std::str::from_utf8(own).is_ok()
            }),
            // A number in a PNG has 31 bits.
            density: self.density.filter(|(x, y)| x.max(y).leading_zeros() > 0),
            srgb: self.srgb.filter(|own| is_png && *own < 4),
            gamma: self.gamma.filter(|_| is_png),
            chromaticities: self.chromaticities.filter(|_| is_png),
            // Pixels of RGB have no matrix; the last is a flag.
            cicp: self.cicp.filter(|own| is_png && matches!(own, [_, _, 0, 0 | 1])),
        }
    }

    /// EXIF from where its TIFF data begins, as each format has words of its own before it. What does not
    /// begin so is none, and is left out.
    pub(crate) fn without_name(mut self) -> Self {
        if let Some(exif) = &mut self.exif
            && exif.starts_with(NAME)
        {
            exif.drain(..NAME.len());
        }
        self.exif = self.exif.filter(|exif| Tiff::new(exif).is_some());
        self
    }

    /// Says that the picture is upright, as it is now, so that no program turns it again.
    pub(crate) fn set_upright(&mut self) {
        if let Some(exif) = &mut self.exif
            && let Some(place) = orientation_place(exif)
            && let Some(start) = place.at.checked_sub(6)
            && let Some(entry) = place.at.checked_add(2).and_then(|end| exif.get_mut(start..end))
        {
            // Its type, its count and its value, since some programs write it in another type.
            entry.copy_from_slice(&if place.is_little {
                [3, 0, 1, 0, 0, 0, 1, 0]
            } else {
                [0, 3, 0, 0, 0, 1, 0, 1]
            });
        }
        if let Some(xmp) = &mut self.xmp {
            set_upright_in_xmp(xmp);
        }
    }
}

/// Where EXIF has the sign of the rules that a camera's file follows, of which one means Adobe's colours.
fn sign_place(exif: Tiff<'_>) -> Option<usize> {
    /// The tag of the directory where that sign is, and its own tag there.
    const SIGN: (u16, u16) = (0xA005, 1);
    let inner = exif.inside(exif.first()?, EXIF)?;
    exif.find(exif.inside(inner, SIGN.0)?, SIGN.1).map(|(_, at)| at)
}

/// EXIF's number for sRGB.
const EXIF_SRGB: u16 = 1;

/// Where EXIF has its number for the colours.
fn colours_place(exif: Tiff<'_>) -> Option<usize> {
    /// Its tag.
    const COLOURS: u16 = 0xA001;
    let inner = exif.inside(exif.first()?, EXIF)?;
    exif.find(inner, COLOURS).filter(|(kind, _)| *kind == SHORT).map(|(_, at)| at)
}

/// EXIF has a word of its own for colours: sRGB or none of those it knows, and a sign for Adobe's that cameras put beside it.
fn set_srgb_in_exif(exif: &mut [u8]) {
    /// What the sign is for sRGB.
    const SIGN: [u8; 4] = *b"R98\0";
    let Some(tiff) = Tiff::new(exif) else { return };
    let number = if tiff.is_little { EXIF_SRGB.to_le_bytes() } else { EXIF_SRGB.to_be_bytes() };
    let colours = colours_place(tiff);
    let of_sign = sign_place(tiff);
    let mut put = |at: Option<usize>, own: &[u8]| {
        let end = at.and_then(|at| at.checked_add(own.len()));
        if let Some(to) = at.zip(end).and_then(|(at, end)| exif.get_mut(at..end)) {
            to.copy_from_slice(own);
        }
    };
    put(colours, &number);
    put(of_sign, &SIGN);
}

/// Where XMP says how to turn the picture, as an attribute or an element, 1 is put for the digit.
fn set_upright_in_xmp(xmp: &mut [u8]) {
    /// The property, by the prefix that every program gives it.
    const NAME: &[u8] = b"tiff:Orientation";
    let mut from = 0_usize;
    loop {
        let rest = xmp.get(from..).unwrap_or_default();
        let Some(at) = rest.windows(NAME.len()).position(|own| own == NAME) else { return };
        from = from.saturating_add(at).saturating_add(NAME.len());
        let rest = xmp.get_mut(from..).unwrap_or_default();
        let skipped =
            |byte: &u8| !matches!(byte, b'=' | b'"' | b'\'' | b'>') && !byte.is_ascii_whitespace();
        if let Some(digit) = rest.iter_mut().find(|byte| skipped(byte))
            && matches!(digit, b'1'..=b'8')
        {
            *digit = b'1';
        }
    }
}

/// What some files have before the TIFF data.
const NAME: &[u8] = b"Exif\0\0";

/// The orientation an EXIF block records, if it is one there is.
pub(crate) fn orientation(exif: &[u8]) -> Option<u8> {
    let place = orientation_place(exif).filter(|place| place.kind == SHORT)?;
    let value = *exif.get(place.at..)?.first_chunk::<2>()?;
    let value = if place.is_little { u16::from_le_bytes(value) } else { u16::from_be_bytes(value) };
    u8::try_from(value).ok().filter(|known| (1..=8).contains(known))
}

/// Where EXIF has the orientation.
struct Place {
    /// The type of the number.
    kind: u16,
    /// Where the value is.
    at: usize,
    /// Whether the lower byte comes first.
    is_little: bool,
}

fn orientation_place(exif: &[u8]) -> Option<Place> {
    let before = if exif.starts_with(NAME) { NAME.len() } else { 0 };
    let tiff = Tiff::new(exif.get(before..)?)?;
    let (kind, at) = tiff.find(tiff.first()?, ORIENTATION)?;
    tiff.short(at)?;
    Some(Place { kind, at: at.checked_add(before)?, is_little: tiff.is_little })
}

/// Whether `data` has any of these pieces somewhere.
pub(crate) fn has_any(data: &[u8], pieces: &[&[u8]]) -> bool {
    pieces.iter().any(|piece| data.windows(piece.len()).any(|own| own == *piece))
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::Channels;

    use super::{Notes, orientation};
    use crate::format::Format;

    const LITTLE: &[u8] =
        b"II*\0\x08\0\0\0\x02\0\x0f\x01\x02\0\x01\0\0\0\0\0\0\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
    const BIG: &[u8] = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";

    #[test]
    fn the_orientation_is_found_in_either_byte_order() {
        assert_eq!(orientation(LITTLE), Some(6));
        assert_eq!(orientation(BIG), Some(8));
        for length in 0..BIG.len() - 2 {
            assert_eq!(orientation(&BIG[..length]), None, "{length}");
        }
    }

    #[test]
    fn what_was_turned_is_said_to_be_upright_and_nothing_else_changes() {
        for exif in [LITTLE, BIG] {
            let xmp = br#"<a tiff:Orientation="6"/><tiff:Orientation> 8</tiff:Orientation>"#;
            let (exif, xmp) = (Some(exif.to_vec()), Some(xmp.to_vec()));
            let mut notes = Notes { exif: exif.clone(), xmp, ..Notes::default() };
            notes.set_upright();
            let own = notes.exif.unwrap();
            assert_eq!(orientation(&own), Some(1));
            assert_eq!(own.iter().zip(exif.unwrap()).filter(|(a, b)| *a != b).count(), 1);
            let wanted = br#"<a tiff:Orientation="1"/><tiff:Orientation> 1</tiff:Orientation>"#;
            assert_eq!(notes.xmp.unwrap(), wanted);
        }
    }

    #[test]
    fn a_turn_in_a_number_of_32_bits_is_taken_back_too() {
        let mut long = LITTLE.to_vec();
        long[24] = 4;
        assert_eq!(orientation(&long), None);
        let mut notes = Notes { exif: Some(long), ..Notes::default() };
        notes.set_upright();
        assert_eq!(orientation(&notes.exif.unwrap()), Some(1));
    }

    #[test]
    fn exif_begins_with_its_tiff_data() {
        let notes = |exif: &[u8]| Notes { exif: Some(exif.to_vec()), ..Notes::default() };
        assert_eq!(notes(BIG).without_name(), notes(&BIG[6..]));
        assert_eq!(notes(LITTLE).without_name(), notes(LITTLE));
        assert_eq!(notes(b"no TIFF").without_name(), Notes::default());
    }

    #[test]
    fn only_what_fits_goes_along() {
        let profile = |kind: &[u8; 4]| Some([&[0; 16][..], kind].concat());
        let notes = Notes {
            icc: profile(b"RGB "),
            exif: Some(vec![0; 65_527]),
            xmp: Some(vec![b' '; 65_504]),
            density: Some((1, 2)),
            gamma: Some(1),
            ..Notes::default()
        };
        let png = notes.clone().fitted(Format::Png, Channels::RGBA, false);
        assert_eq!(png, notes);
        let jpeg = notes.clone().fitted(Format::Jpeg, Channels::RGB, false);
        assert_eq!(jpeg, Notes { gamma: None, ..notes.clone() });
        let long =
            Notes { exif: Some(vec![0; 65_528]), xmp: Some(vec![b' '; 65_505]), ..notes.clone() };
        let jpeg = long.fitted(Format::Jpeg, Channels::GREY, false);
        assert_eq!(jpeg, Notes { density: Some((1, 2)), ..Notes::default() });
        let stripped = notes.clone().fitted(Format::Png, Channels::RGB, true);
        assert_eq!(stripped, Notes { exif: None, xmp: None, ..notes.clone() });
        assert_eq!(notes.fitted(Format::Gif, Channels::RGB, false), Notes::default());
        let grey = Notes::of_profile(profile(b"GRAY"));
        assert_eq!(grey.clone().fitted(Format::Png, Channels::GREY, false), grey);
        let inks = Notes { xmp: Some(vec![0xff]), ..Notes::of_profile(profile(b"CMYK")) };
        assert_eq!(inks.fitted(Format::Png, Channels::RGB, false), Notes::default());
    }

    #[test]
    fn what_a_png_or_a_jpeg_cannot_say_is_left_out() {
        for cicp in [[1, 13, 1, 1], [9, 16, 0, 2]] {
            let odd = Notes {
                cicp: Some(cicp),
                srgb: Some(4),
                density: Some((1, 1 << 31)),
                ..Notes::default()
            };
            assert_eq!(odd.fitted(Format::Png, Channels::RGB, false), Notes::default());
        }
        let profile = |length: usize| {
            let mut icc = vec![0; length];
            icc[16..20].copy_from_slice(b"RGB ");
            Notes::of_profile(Some(icc)).fitted(Format::Jpeg, Channels::RGB, false).icc.is_some()
        };
        assert_eq!((profile(16_707_345), profile(16_707_346)), (true, false));
    }

    #[test]
    fn colours_other_than_srgb_are_noticed() {
        let none = Notes::default();
        for (notes, is_other) in [
            (none.clone(), false),
            (Notes { gamma: Some(45_455), ..none.clone() }, false),
            (Notes { gamma: Some(100_000), ..none.clone() }, true),
            (Notes { gamma: Some(100_000), srgb: Some(0), ..none.clone() }, false),
            (Notes { chromaticities: Some([1; 8]), ..none.clone() }, true),
            (Notes { cicp: Some([1, 13, 0, 1]), ..none.clone() }, false),
            (Notes { cicp: Some([9, 16, 0, 1]), ..none }, true),
        ] {
            assert_eq!(notes.is_other_than_srgb(), is_other, "{notes:?}");
        }
    }

    /// A camera's word for Adobe's colours would hold against those that were made.
    #[test]
    fn exif_says_srgb_where_the_colours_are() {
        // A directory with the place of another, which has the colours and the place of a third, which has the sign.
        let exif = |colours: u8, sign: &[u8; 4]| {
            [
                &b"II*\0\x08\0\0\0"[..],
                b"\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0",
                &[2, 0, 1, 0xa0, 3, 0, 1, 0, 0, 0, colours, 0, 0, 0],
                b"\x05\xa0\x04\0\x01\0\0\0\x38\0\0\0\0\0\0\0",
                b"\x01\0\x01\0\x02\0\x04\0\0\0",
                sign,
                b"\0\0\0\0",
            ]
            .concat()
        };
        let mut notes = Notes { exif: Some(exif(2, b"R03\0")), ..Notes::of_profile(Some(vec![1])) };
        notes.set_srgb();
        assert_eq!((notes.exif, notes.icc), (Some(exif(1, b"R98\0")), None));
        let mut short =
            Notes { exif: Some(b"II*\0\x08\0\0\0\x01\0\x69".to_vec()), ..Notes::default() };
        short.set_srgb();
        assert_eq!(short.srgb, Some(0));
    }
}
