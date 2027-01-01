//! A file in gzip's wrapping (RFC 1952), as drawings often come.

use paranoid_inflate::{Error, Raw, crc32, inflate_used};

use crate::picture::Missing;

/// How gzip begins: its own two bytes, and the one way of packing there is.
pub(crate) const MARK: &[u8] = b"\x1f\x8b\x08";
/// The most that a drawing may come to, in bytes: what paranoid-svg allows the drawings inside one.
const MOST: usize = 1 << 26;

/// What each wrapping costs beside what is in it, in the units of the decoders' work: some 3 microseconds, as measured.
const WRAPPING_WORK: u64 = 4096;

/// What is in the wrapping, as far as it can be read, and what is missing of it. `None` if there is no wrapping. There may be
/// several, one behind another, whose insides belong together.
pub(crate) fn unpacked(data: &[u8], most_work: u64) -> Option<(Vec<u8>, Missing)> {
    let mut rest = data;
    let (mut all, mut missing, mut work) = (Vec::new(), Missing::default(), 0);
    while all.is_empty() || rest.starts_with(MARK) {
        let Some(inside) = behind_head(rest) else {
            if rest.len() == data.len() {
                return None;
            }
            missing.is_damaged = true;
            break;
        };
        work = WRAPPING_WORK.saturating_add(work);
        let limit = MOST.saturating_sub(all.len());
        let how = Raw { limit, reserve: 0, max_work: most_work.saturating_sub(work) };
        let (mut out, used) = inflate_used(inside, how, &mut work);
        // The sum of what is inside, and its length, whose higher bits are left out.
        let end = inside.get(used..).and_then(|rest| rest.split_first_chunk::<8>());
        let sum = crc32(&[&out.data]).to_le_bytes();
        let length = u32::try_from(out.data.len()).unwrap_or(u32::MAX).to_le_bytes();
        let is_out_of_memory = all.try_reserve(out.data.len()).is_err();
        if !is_out_of_memory {
            all.append(&mut out.data);
        }
        missing.is_limited = is_out_of_memory
            || matches!(
                out.problem,
                Some(Error::OutputLimit { .. } | Error::WorkLimit | Error::AllocationFailed)
            );
        let is_sound = end.is_some_and(|(end, _)| end.starts_with(&sum) && end.ends_with(&length));
        missing.is_damaged = !missing.is_limited && (out.problem.is_some() || !is_sound);
        match end {
            Some((_, next)) if !missing.is_limited && !missing.is_damaged => rest = next,
            _ => break,
        }
        if rest.is_empty() {
            break;
        }
    }
    Some((all, missing))
}

fn behind_head(data: &[u8]) -> Option<&[u8]> {
    // What the flags say that there is before the packed data.
    /// Something of anybody's, its length before it.
    const EXTRA: u8 = 4;
    /// The file's name, and a remark, each with a zero behind.
    const TEXTS: [u8; 2] = [8, 16];
    /// A sum of the head.
    const SUM: u8 = 2;
    if !data.starts_with(MARK) {
        return None;
    }
    let (head, mut rest) = data.split_first_chunk::<10>()?;
    let [_, _, _, flags, ..] = head;
    if flags & EXTRA != 0 {
        let (length, after) = rest.split_first_chunk::<2>()?;
        rest = after.get(usize::from(u16::from_le_bytes(*length))..)?;
    }
    for text in TEXTS {
        if flags & text != 0 {
            let end = rest.iter().position(|byte| *byte == 0)?;
            rest = rest.get(end.checked_add(1)?..)?;
        }
    }
    if flags & SUM != 0 { rest.get(2..) } else { Some(rest) }
}

#[cfg(test)]
mod tests {
    use super::unpacked;

    /// "abc", stored without packing, behind a head with everything in it that there can be.
    const ABC: &[u8] = b"\x1f\x8b\x08\x1e\0\0\0\0\0\x03\x02\0xyname\0remark\0\x12\x34\
        \x01\x03\0\xfc\xffabc\xc2\x41\x24\x35\x03\0\0\0";

    #[test]
    fn what_is_wrapped_comes_out() {
        let (data, missing) = unpacked(ABC, u64::MAX).unwrap();
        assert_eq!(
            (data.as_slice(), missing.is_damaged, missing.is_limited),
            (&b"abc"[..], false, false)
        );
        assert!(unpacked(b"abc", u64::MAX).is_none());
    }

    #[test]
    fn several_behind_one_another_are_one() {
        /// What `gzip` makes of nothing: some programs end every file with it.
        const NOTHING: &[u8] = b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x03\0\0\0\0\0\0\0\0\0";
        for (parts, wanted) in [
            (&[ABC, ABC][..], &b"abcabc"[..]),
            (&[ABC, NOTHING], b"abc"),
            (&[NOTHING, ABC], b"abc"),
            (&[NOTHING], b""),
            // gzip too leaves what is no gzip behind it alone.
            (&[ABC, b"\0\0"], b"abc"),
        ] {
            let (data, missing) = unpacked(&parts.concat(), u64::MAX).unwrap();
            assert_eq!(
                (data.as_slice(), missing.is_damaged, missing.is_limited),
                (wanted, false, false)
            );
        }
        for length in ABC.len() + 3..2 * ABC.len() {
            let data = ABC.repeat(2);
            assert!(unpacked(&data[..length], u64::MAX).unwrap().1.is_damaged, "{length}");
        }
    }

    #[test]
    fn damage_is_told() {
        for length in 0..ABC.len() {
            let is_damaged =
                unpacked(&ABC[..length], u64::MAX).is_none_or(|(_, own)| own.is_damaged);
            assert!(is_damaged, "{length}");
        }
        let mut wrong = ABC.to_vec();
        wrong[ABC.len() - 9] = b'd';
        assert!(unpacked(&wrong, u64::MAX).unwrap().1.is_damaged);
        let mut longer = ABC.to_vec();
        longer[ABC.len() - 4] = 4;
        assert!(unpacked(&longer, u64::MAX).unwrap().1.is_damaged);
        assert!(unpacked(ABC, 1).unwrap().1.is_limited);
    }
}
