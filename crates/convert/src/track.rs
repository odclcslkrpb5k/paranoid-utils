//! What an AVIF or a HEIC says of its film: how many pictures it has, and exactly for how long each is shown (ISO 14496-12). The decoders
//! give each time rounded to a thousandth of a second, which adds up, and count only the pictures that are there.

use crate::layers::Time;

/// A box: its kind, and what is in it.
type Own<'a> = ([u8; 4], &'a [u8]);

/// The boxes in some data. What a file that is cut short has of one is given as it is.
fn boxes(mut data: &[u8]) -> impl Iterator<Item = Own<'_>> {
    /// A length and a kind, and where the length is 1, another of eight bytes.
    const HEAD: (usize, usize) = (8, 16);
    std::iter::from_fn(move || {
        let (length, rest) = data.split_first_chunk::<4>()?;
        let kind = *rest.first_chunk::<4>()?;
        let (head, length) = match u32::from_be_bytes(*length) {
            // To the end.
            0 => (HEAD.0, data.len()),
            1 => {
                let length = data.get(HEAD.0..)?.first_chunk::<8>()?;
                (HEAD.1, usize::try_from(u64::from_be_bytes(*length)).unwrap_or(usize::MAX))
            }
            own => (HEAD.0, usize::try_from(own).unwrap_or(usize::MAX)),
        };
        if length < head {
            return None;
        }
        let inside = data.get(head..length).or_else(|| data.get(head..))?;
        data = data.get(length..).unwrap_or_default();
        Some((kind, inside))
    })
}

fn inside<'a>(data: &'a [u8], path: &[[u8; 4]]) -> &'a [u8] {
    path.iter().fold(data, |data, kind| {
        boxes(data).find(|own| own.0 == *kind).map_or(&[][..], |own| own.1)
    })
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..)?.first_chunk::<4>().map(|own| u32::from_be_bytes(*own))
}

/// The track of a film's colours.
#[derive(Clone, Debug)]
pub(crate) struct Track<'a> {
    /// How many pictures it is to have.
    pub(crate) count: u32,
    /// Ticks in a second.
    clock: u32,
    /// For so many pictures, so many ticks each: two numbers a row.
    times: &'a [u8],
    /// Of the first row, how many pictures had their time.
    given: u32,
}

impl<'a> Track<'a> {
    /// The first track of pictures that is not for another one, as the decoders take it.
    pub(crate) fn of(file: &'a [u8]) -> Option<Self> {
        boxes(inside(file, &[*b"moov"])).filter(|own| own.0 == *b"trak").find_map(|(_, own)| {
            if !inside(own, &[*b"tref", *b"auxl"]).is_empty() {
                return None;
            }
            let tables = inside(own, &[*b"mdia", *b"minf", *b"stbl"]);
            // After a version, flags and how many there are.
            let (kind, _) = boxes(inside(tables, &[*b"stsd"]).get(8..)?).next()?;
            if !matches!(&kind, b"av01" | b"hvc1" | b"hev1") {
                return None;
            }
            let head = inside(own, &[*b"mdia", *b"mdhd"]);
            // After two times, which are of eight bytes in the other version.
            let clock = number(head, if head.first() == Some(&1) { 20 } else { 12 })?;
            let count = number(inside(tables, &[*b"stsz"]), 8)?;
            let times = inside(tables, &[*b"stts"]).get(8..).unwrap_or_default();
            Some(Self { count, clock, times, given: 0 })
        })
    }

    /// The time of the next picture, which the decoder rounded to so many thousandths. Where the two are not of the same, the
    /// decoder's counts: it knows more of the order that pictures are shown in.
    pub(crate) fn time(&mut self, rounded: u32) -> Time {
        /// A thousandth of a second in billionths.
        const THOUSANDTH: u64 = 1_000_000;
        let usual = Time::milliseconds(rounded);
        while let (Some(count), Some(ticks)) = (number(self.times, 0), number(self.times, 4)) {
            if self.given >= count {
                self.times = self.times.get(8..).unwrap_or_default();
                self.given = 0;
                continue;
            }
            self.given = self.given.saturating_add(1);
            let own = Time { above: ticks, below: self.clock };
            let apart = own.nanoseconds().abs_diff(usual.nanoseconds());
            return if self.clock > 0 && apart <= THOUSANDTH / 2 { own } else { usual };
        }
        usual
    }
}

/// Whether a file says that it has a film, by the names of what it is compatible with.
pub(crate) fn has_film(file: &[u8]) -> bool {
    let brands = inside(file, &[*b"ftyp"]);
    let brands = brands.as_chunks::<4>().0;
    brands.iter().any(|own| matches!(own, b"avis" | b"msf1" | b"hevc" | b"hevx"))
}

#[cfg(test)]
mod tests {
    use super::Track;
    use crate::layers::Time;

    #[test]
    fn a_time_is_exact_where_the_decoder_says_nearly_the_same() {
        let rows = [2_u32, 1001, 1, 48_000].map(u32::to_be_bytes).concat();
        let mut track = Track { count: 4, clock: 24_000, times: &rows, given: 0 };
        let exact = |above| Time { above, below: 24_000 };
        assert_eq!(track.time(42), exact(1001));
        // Another picture's time.
        assert_eq!(track.time(80), Time::milliseconds(80));
        assert_eq!(track.time(2000), exact(48_000));
        // After the last row.
        assert_eq!(track.time(42), Time::milliseconds(42));
    }

    #[test]
    fn what_makes_no_sense_is_no_track() {
        for file in
            [&b""[..], b"\0\0\0\x07moov", b"\0\0\0\x10moov\0\0\0\0trak", b"\0\0\0\x01moov\0"]
        {
            assert!(Track::of(file).is_none());
        }
    }
}
