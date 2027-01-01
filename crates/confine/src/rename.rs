//! Renaming without replacing.

use std::ffi::{CString, c_char, c_int, c_long, c_uint};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The number of `renameat2`, from `asm/unistd_64.h`.
#[cfg(target_arch = "x86_64")]
const RENAMEAT2: c_long = 316;
/// A path is meant from the current folder, from `linux/fcntl.h`.
const AT_FDCWD: c_int = -100;
/// Fail where the new name is there, from `linux/fs.h`.
const RENAME_NOREPLACE: c_uint = 1;

#[expect(unsafe_code, reason = "the standard library has no safe form of this")]
// SAFETY: the C library's own declaration (`unistd.h`). Not every C library has `renameat2` itself.
unsafe extern "C" {
    fn syscall(number: c_long, ...) -> c_long;
}

/// Gives a file a name that no other has: in one step, so that whoever looks, or whatever ends this process, finds it
/// under the one name or the other.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] where the new name is there. Others where the file system cannot do this, and
/// where a rename fails.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let path = |own: &Path| CString::new(own.as_os_str().as_bytes());
    let (from, to) = (path(from)?, path(to)?);
    let (old, new): (*const c_char, *const c_char) = (from.as_ptr(), to.as_ptr());
    #[expect(unsafe_code, reason = "the standard library has no safe form of this")]
    // SAFETY: the call takes a folder and a path twice, and flags, in these types. Both paths end with a zero, are only
    // read, and outlive the call.
    let answer = unsafe { syscall(RENAMEAT2, AT_FDCWD, old, AT_FDCWD, new, RENAME_NOREPLACE) };
    if answer == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;

    use super::rename_new;

    #[test]
    fn a_name_that_is_there_stays() {
        let folder = std::env::temp_dir().join(format!("para-rename-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let (from, to) = (folder.join("from"), folder.join("to"));
        fs::write(&from, "new").unwrap();
        fs::write(&to, "old").unwrap();
        assert_eq!(rename_new(&from, &to).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"old");
        fs::remove_file(&to).unwrap();
        rename_new(&from, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
        fs::remove_dir_all(&folder).unwrap();
    }
}
