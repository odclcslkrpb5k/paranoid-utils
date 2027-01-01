//! The directories of a TIFF file, which EXIF is too: enough to find a tag and to count pages.

/// The tag of the orientation, a number of 16 bits.
pub(crate) const ORIENTATION: u16 = 0x0112;
/// The tag of the place where EXIF is.
pub(crate) const EXIF: u16 = 0x8769;
/// The tag that says what a page is, a number of 32 bits whose lowest bit is a smaller copy of another.
const KIND: u16 = 0x00FE;

/// The type of a number of 16 bits.
pub(crate) const SHORT: u16 = 3;
/// An entry's length: its tag, its type, a count, and the value or where it is.
const ENTRY: usize = 12;

/// A file with a sound beginning. `BigTIFF`, whose places have 64 bits, is not read here.
#[derive(Clone, Copy)]
pub(crate) struct Tiff<'a> {
    data: &'a [u8],
    /// Whether the lower byte of a number comes first.
    pub(crate) is_little: bool,
}

impl<'a> Tiff<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Option<Self> {
        match data.first_chunk::<4>()? {
            b"II*\0" => Some(Self { data, is_little: true }),
            b"MM\0*" => Some(Self { data, is_little: false }),
            _ => None,
        }
    }

    pub(crate) fn short(self, at: usize) -> Option<u16> {
        let bytes = *self.data.get(at..)?.first_chunk::<2>()?;
        Some(if self.is_little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    }

    fn place(self, at: usize) -> Option<usize> {
        let bytes = *self.data.get(at..)?.first_chunk::<4>()?;
        let place = if self.is_little { u32::from_le_bytes } else { u32::from_be_bytes };
        usize::try_from(place(bytes)).ok()
    }

    /// Where the first directory is.
    pub(crate) fn first(self) -> Option<usize> {
        self.place(4)
    }

    /// The type of a tag's value in the directory at `place`, and where the value is, or is told.
    pub(crate) fn find(self, place: usize, tag: u16) -> Option<(u16, usize)> {
        let first = place.checked_add(2)?;
        (0..usize::from(self.short(place)?)).find_map(|number| {
            let entry = first.checked_add(number.checked_mul(ENTRY)?)?;
            if self.short(entry)? != tag {
                return None;
            }
            Some((self.short(entry.checked_add(2)?)?, entry.checked_add(8)?))
        })
    }

    /// How many pages there are, without those that are smaller copies of another.
    pub(crate) fn pages(self) -> u32 {
        /// Where the count ends: a directory may name one before it as the next.
        const MOST: u32 = 10_000;
        let mut count = 0_u32;
        let mut next = self.first();
        for _ in 0..MOST {
            let Some(place) = next.filter(|place| *place != 0) else { break };
            let Some(entries) = self.short(place) else { break };
            let kind = self.find(place, KIND).and_then(|(_, at)| self.place(at)).unwrap_or(0);
            count = count.saturating_add(u32::from(kind & 1 == 0));
            let end = usize::from(entries).saturating_mul(ENTRY).saturating_add(2);
            next = place.checked_add(end).and_then(|at| self.place(at));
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
}
