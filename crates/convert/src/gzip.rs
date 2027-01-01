//! A file in gzip's wrapping (RFC 1952), as drawings often come.

use paranoid_inflate::{Error, Raw, crc32, inflate_used};

use crate::picture::Missing;

/// How gzip begins: its own two bytes, and the one way of packing there is.
pub(crate) const MARK: &[u8] = b"\x1f\x8b\x08";
/// The most that a drawing may come to, in bytes: what paranoid-svg allows the drawings inside one.
const MOST: usize = 1 << 26;

/// What is in the wrapping, as far as it can be read, and what is missing of it. `None` if there is no wrapping.
pub(crate) fn unpacked(data: &[u8], most_work: u64) -> Option<(Vec<u8>, Missing)> {
    let inside = behind_head(data)?;
    let how = Raw { limit: MOST, reserve: 0, max_work: most_work };
    let (out, used) = inflate_used(inside, how, &mut 0);
    let is_limited = matches!(
        out.problem,
        Some(Error::OutputLimit { .. } | Error::WorkLimit | Error::AllocationFailed)
    );
    // The sum of what is inside, and its length, whose higher bits are left out.
    let end = inside.get(used..).and_then(|rest| rest.first_chunk::<8>());
    let sum = crc32(&[&out.data]).to_le_bytes();
    let is_whole = out.problem.is_none() && end.is_some_and(|end| end.starts_with(&sum));
    Some((
        out.data,
        Missing { is_damaged: !is_whole && !is_limited, is_limited, ..Missing::default() },
    ))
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
    fn damage_is_told() {
        for length in 0..ABC.len() {
            let is_damaged =
                unpacked(&ABC[..length], u64::MAX).is_none_or(|(_, own)| own.is_damaged);
            assert!(is_damaged, "{length}");
        }
        let mut wrong = ABC.to_vec();
        wrong[ABC.len() - 9] = b'd';
        assert!(unpacked(&wrong, u64::MAX).unwrap().1.is_damaged);
        assert!(unpacked(ABC, 1).unwrap().1.is_limited);
    }
}
