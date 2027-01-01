//! What a process gives up before it looks at a file that nobody vouches for.
//!
//! Afterwards it can read its standard input, write its standard output and standard error, have
//! memory up to a limit, and end. Any other system call kills it. It may have one thread only.
//!
//! A few functions of the C library are called here, which the standard library links anyway and has no
//! safe form of. This is the one crate with `unsafe` in it, and so [`rename_new`] is here too, which has nothing to do with
//! the rest.
#![cfg(target_os = "linux")]

mod filter;
mod rename;

pub use rename::rename_new;

use std::ffi::{c_int, c_long, c_uint, c_ulong};
use std::os::fd::BorrowedFd;
use std::{fmt, io, panic};

/// What a confined process may take of the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Address space, in bytes, and so memory. What goes beyond it is refused, which a decoder reports
    /// as an error, or else ends the process.
    pub memory: u64,
    /// The longest file it may write, in bytes.
    pub output: u64,
    /// Processor time, in seconds. The system ends a process that takes more.
    pub seconds: u64,
    /// Time by the clock, in seconds, waiting for input included. The system ends a process that lasts longer.
    pub lasting: u32,
}

/// A step that the system refused. The process may be confined in part, and must end.
#[derive(Debug)]
pub struct Error {
    /// Which step.
    pub step: &'static str,
    /// What the system said.
    pub cause: io::Error,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.step, self.cause)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

// Numbers of the system's own, from its headers `asm-generic/resource.h` and `linux/prctl.h`. They
// are part of its promise to programs, and do not change.
/// Processor time.
const RLIMIT_CPU: c_int = 0;
/// The size of a file that is written.
const RLIMIT_FSIZE: c_int = 1;
/// The image of a process that crashed.
const RLIMIT_CORE: c_int = 4;
/// Address space.
const RLIMIT_AS: c_int = 9;
/// Which signal this process gets when the thread that started it ends.
const PR_SET_PDEATHSIG: c_int = 1;
/// The signal that cannot be refused, from `asm-generic/signal.h`.
const SIGKILL: c_ulong = 9;
/// Whether other processes of the user may look into this one.
const PR_SET_DUMPABLE: c_int = 4;
/// No program started from here gains rights. The filter needs it.
const PR_SET_NO_NEW_PRIVS: c_int = 38;

/// `struct rlimit` of the C library, on the 64-bit systems this is built for.
#[repr(C)]
struct Rlimit {
    current: u64,
    most: u64,
}

#[expect(unsafe_code, reason = "the standard library has no safe form of these")]
// SAFETY: these are the C library's own declarations (`sys/resource.h`, `sys/prctl.h`, `unistd.h`),
// with `__rlimit_resource_t` as the `unsigned int` or `int` it is, which are passed alike.
unsafe extern "C" {
    fn getrlimit(resource: c_int, limit: *mut Rlimit) -> c_int;
    fn setrlimit(resource: c_int, limit: *const Rlimit) -> c_int;
    safe fn alarm(seconds: c_uint) -> c_uint;
    fn prctl(option: c_int, ...) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
}

/// Confines this process for good. Panics are silent from here on unless the caller reports them, as
/// what prints their message may make calls that are no longer allowed.
///
/// `talk` may be read and written too: a socket to whoever started this.
///
/// # Errors
/// [`Error`], and then the process must end without having read anything.
pub fn confine(limits: Limits, talk: Option<BorrowedFd<'_>>) -> Result<(), Error> {
    panic::set_hook(Box::new(|_| {}));
    control("ending with the one that started it", PR_SET_PDEATHSIG, SIGKILL)?;
    // Nothing that is still allowed can put it off.
    alarm(limits.lasting);
    limit("the limit of processor time", RLIMIT_CPU, limits.seconds)?;
    limit("the limit of what is written", RLIMIT_FSIZE, limits.output)?;
    limit("no image of a crash", RLIMIT_CORE, 0)?;
    limit("the limit of memory", RLIMIT_AS, limits.memory)?;
    control("being closed to other processes", PR_SET_DUMPABLE, 0)?;
    control("no new rights", PR_SET_NO_NEW_PRIVS, 1)?;
    filter::turn_on(talk)
}

fn limit(step: &'static str, resource: c_int, most: u64) -> Result<(), Error> {
    let mut old = Rlimit { current: 0, most: 0 };
    #[expect(unsafe_code, reason = "the standard library has no safe form of this")]
    // SAFETY: `old` is a whole `struct rlimit` for the call to write, and it outlives the call.
    let answer = unsafe { getrlimit(resource, &raw mut old) };
    done(step, answer.into())?;
    // A lower limit that is there already stays: only a privileged process may raise one.
    let most = most.min(old.current).min(old.most);
    let limit = Rlimit { current: most, most };
    #[expect(unsafe_code, reason = "the standard library has no safe form of this")]
    // SAFETY: `limit` is a whole `struct rlimit`, which the call only reads, and it outlives the call.
    let answer = unsafe { setrlimit(resource, &raw const limit) };
    done(step, answer.into())
}

fn control(step: &'static str, option: c_int, value: c_ulong) -> Result<(), Error> {
    let none: c_ulong = 0;
    #[expect(unsafe_code, reason = "the standard library has no safe form of this")]
    // SAFETY: both options used take one number and no pointer, and want the other three to be 0.
    let answer = unsafe { prctl(option, value, none, none, none) };
    done(step, answer.into())
}

/// What a call's answer means: 0 is success. To be called before anything else calls the system, as
/// the reason is kept only until then.
fn done(step: &'static str, answer: c_long) -> Result<(), Error> {
    if answer == 0 { Ok(()) } else { Err(Error { step, cause: io::Error::last_os_error() }) }
}
