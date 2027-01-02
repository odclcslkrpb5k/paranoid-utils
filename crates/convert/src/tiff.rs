//! The directories of a TIFF file, which EXIF is too: enough to find a tag and to count pages.

/// The tag of the orientation, a number of 16 bits.
pub(crate) const ORIENTATION: u16 = 0x0112;
/// The tag of the place where EXIF is.
pub(crate) const EXIF: u16 = 0x8769;
/// The tag that says what a page is, a number of 32 bits whose lowest bit is a smaller copy of another.
const KIND: u16 = 0x00FE;

/// The type of a number of 16 bits.
pub(crate) const SHORT: u16 = 3;
/// The most entries that are looked at in a directory: as many as a TIFF can have. A `BigTIFF` can claim more.
const MOST_ENTRIES: u64 = 65_535;

/// A file with a sound beginning.
#[derive(Clone, Copy)]
pub(crate) struct Tiff<'a> {
    data: &'a [u8],
    /// Whether the lower byte of a number comes first.
    pub(crate) is_little: bool,
    /// Whether it is a `BigTIFF`, whose places and counts have 64 bits.
    is_big: bool,
}

impl<'a> Tiff<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Option<Self> {
        let (is_little, is_big) = match data.first_chunk::<4>()? {
            b"II*\0" => (true, false),
            b"MM\0*" => (false, false),
            b"II+\0" => (true, true),
            b"MM\0+" => (false, true),
            _ => return None,
        };
        Some(Self { data, is_little, is_big })
    }

    pub(crate) fn short(self, at: usize) -> Option<u16> {
        self.number(at, 2).and_then(|own| u16::try_from(own).ok())
    }

    /// A number of so many bytes, 8 at most.
    fn number(self, at: usize, length: usize) -> Option<u64> {
        let bytes = self.data.get(at..at.checked_add(length)?)?;
        let join = |all: u64, byte: &u8| (all << 8) | u64::from(*byte);
        Some(if self.is_little {
            bytes.iter().rev().fold(0, join)
        } else {
            bytes.iter().fold(0, join)
        })
    }

    /// The place of something, which is told at `at`.
    fn place(self, at: usize) -> Option<usize> {
        let length = if self.is_big { 8 } else { 4 };
        self.number(at, length).and_then(|own| usize::try_from(own).ok())
    }

    /// Where the first directory is.
    pub(crate) fn first(self) -> Option<usize> {
        self.place(if self.is_big { 8 } else { 4 })
    }

    /// Where the entries of the directory at `place` begin, how many they are, and the length of each: its
    /// tag, its type, a count, and the value or where it is.
    fn entries(self, place: usize) -> Option<(usize, usize, usize)> {
        let (head, entry) = if self.is_big { (8, 20) } else { (2, 12) };
        let count = self.number(place, head).filter(|count| *count <= MOST_ENTRIES)?;
        Some((place.checked_add(head)?, usize::try_from(count).ok()?, entry))
    }

    /// The type of a tag's value in the directory at `place`, and where the value is, or is told.
    pub(crate) fn find(self, place: usize, tag: u16) -> Option<(u16, usize)> {
        let (first, count, length) = self.entries(place)?;
        let value = if self.is_big { 12 } else { 8 };
        (0..count).find_map(|number| {
            let entry = first.checked_add(number.checked_mul(length)?)?;
            if self.short(entry)? != tag {
                return None;
            }
            Some((self.short(entry.checked_add(2)?)?, entry.checked_add(value)?))
        })
    }

    /// The place of the directory that a tag of the directory at `place` names.
    pub(crate) fn inside(self, place: usize, tag: u16) -> Option<usize> {
        self.find(place, tag).and_then(|(_, at)| self.place(at))
    }

    /// How many pages there are, without those that are smaller copies of another.
    pub(crate) fn pages(self) -> u32 {
        /// Where the count ends: a directory may name one before it as the next.
        const MOST: u32 = 10_000;
        let mut count = 0_u32;
        let mut next = self.first();
        for _ in 0..MOST {
            let Some(place) = next.filter(|place| *place != 0) else { break };
            let Some((first, entries, length)) = self.entries(place) else { break };
            let kind = self.find(place, KIND).and_then(|(_, at)| self.number(at, 4)).unwrap_or(0);
            count = count.saturating_add(u32::from(kind & 1 == 0));
            let end = first.saturating_add(entries.saturating_mul(length));
            next = self.place(end);
        }
        count.max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::Tiff;

    /// Directories of one entry, its tag 0x00FE, each naming the next.
    fn pages(kinds: &[u32], last: u32) -> Vec<u8> {
        let mut file = b"II*\0\x08\0\0\0".to_vec();
        // A directory of one entry has 18 bytes.
        for ((number, next), kind) in (1_usize..).zip((26_u32..).step_by(18)).zip(kinds) {
            file.extend(b"\x01\0\xfe\0\x04\0\x01\0\0\0");
            file.extend(kind.to_le_bytes());
            let is_last = number == kinds.len();
            file.extend(if is_last { last } else { next }.to_le_bytes());
        }
        file
    }

    #[test]
    fn pages_are_counted_without_their_smaller_copies() {
        for (kinds, count) in [(&[0][..], 1), (&[0, 1], 1), (&[0, 1, 2, 0], 3), (&[1], 1)] {
            assert_eq!(Tiff::new(&pages(kinds, 0)).unwrap().pages(), count, "{kinds:?}");
        }
    }

    #[test]
    fn a_ring_of_pages_and_one_cut_short_have_an_end() {
        assert_eq!(Tiff::new(&pages(&[0, 0], 8)).unwrap().pages(), 10_000);
        let whole = pages(&[0, 0], 0);
        for length in 4..whole.len() {
            assert!(Tiff::new(&whole[..length]).unwrap().pages() <= 2);
        }
    }

    #[test]
    fn a_big_tiff_has_pages_too() {
        let mut file = b"MM\0+\0\x08\0\0\0\0\0\0\0\0\0\x10".to_vec();
        // A directory of one entry has 8 + 20 + 8 bytes.
        for next in [52_u64, 0] {
            file.extend(1_u64.to_be_bytes());
            file.extend(b"\0\xfe\0\x04\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0");
            file.extend(next.to_be_bytes());
        }
        assert_eq!(Tiff::new(&file).unwrap().pages(), 2);
        file[16..24].fill(0xff);
        assert_eq!(Tiff::new(&file).unwrap().pages(), 1);
    }
}
