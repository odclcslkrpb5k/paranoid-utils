//! The system calls that are left, as a program in the system's small language for filters (BPF): a list
//! of steps run on every call, which looks at the number of the call and its first argument.

use std::ffi::c_uint;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

use crate::{Error, done, syscall};

/// The numbers of the calls on x86-64, from `asm/unistd_64.h`. Another processor has others, and a
/// program for one is not built here.
#[cfg(target_arch = "x86_64")]
mod call {
    /// Allowed on standard input, and on what the process talks on.
    pub(super) const READ: u32 = 0;
    /// Allowed on standard output, on standard error, and on what the process talks on.
    pub(super) const WRITE: u32 = 1;
    /// `mmap`, allowed for new memory that is not to be run as a program. Of a file it would be a way to
    /// read and write whatever file whoever started this left open.
    pub(super) const MAP: u32 = 9;
    /// What turns the filter on.
    pub(super) const SECCOMP: i64 = 317;
    /// The processor, as the system names it to a filter: `AUDIT_ARCH_X86_64`.
    pub(super) const PROCESSOR: u32 = 0xC000_003E;
    /// Allowed whatever the arguments. None reaches anything that is not the process's own.
    pub(super) const FREE: [u32; 9] = [
        // Memory.
        11, // munmap
        12, // brk
        25, // mremap
        28, // madvise
        // The stack that a signal is handled on, which the standard library puts away as it ends.
        131, // sigaltstack
        // Locks of the standard library, and the thread's own number, which a panic asks for.
        202, // futex
        186, // gettid
        // The end.
        60,  // exit
        231, // exit_group
    ];
}

/// One step: `struct sock_filter`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    code: u16,
    /// How many steps to pass over if the comparison holds, and if not.
    holds: u8,
    fails: u8,
    value: u32,
}

/// `struct sock_fprog`.
#[repr(C)]
struct Program {
    length: u16,
    steps: *const Step,
}

/// `BPF_LD | BPF_W | BPF_ABS`: take 32 bits of what is known of the call, from a place in it.
const LOAD: u16 = 0x20;
/// `BPF_JMP | BPF_JEQ | BPF_K`: whether what was taken is equal to a value.
const EQUAL: u16 = 0x15;
/// `BPF_JMP | BPF_JSET | BPF_K`: whether what was taken has any bit of a value.
const ANY_BIT: u16 = 0x45;
/// `BPF_RET | BPF_K`: the answer.
const ANSWER: u16 = 0x06;
/// Where `struct seccomp_data` has the call's number.
const NUMBER: u32 = 0;
/// Where it has the processor.
const PROCESSOR: u32 = 4;
/// Where it has the lower half of the first argument, on a processor that stores that first. A file's
/// number is an `int`, so the system looks at no more than this half either.
const FIRST: u32 = 16;
/// Where it has the lower half of the third, which says what mapped memory is for.
const THIRD: u32 = 32;
/// Where it has the lower half of the fourth, which says of what kind it is.
const FOURTH: u32 = 40;
/// `MAP_ANONYMOUS`: memory of no file.
const OF_NO_FILE: u32 = 0x20;
/// `PROT_EXEC`: memory to be run as a program.
const RUN: u32 = 4;
/// `SECCOMP_RET_ALLOW`.
const ALLOW: u32 = 0x7FFF_0000;
/// `SECCOMP_RET_KILL_PROCESS`.
const KILL: u32 = 0x8000_0000;
/// `SECCOMP_SET_MODE_FILTER`.
const SET_FILTER: c_uint = 1;

const fn load(place: u32) -> Step {
    Step { code: LOAD, holds: 0, fails: 0, value: place }
}

const fn answer(value: u32) -> Step {
    Step { code: ANSWER, holds: 0, fails: 0, value }
}

/// Goes on if what was taken is `value`, and passes over `steps` if not.
const fn unless(value: u32, steps: u8) -> Step {
    Step { code: EQUAL, holds: 0, fails: steps, value }
}

/// The whole filter. After an argument was looked at the call's number is gone, so what follows each
/// number that is looked into ends with an answer.
fn steps(talk: u32) -> Vec<Step> {
    // A program may also call the system as one for another processor would, with other numbers.
    let is_ours = Step { code: EQUAL, holds: 1, fails: 0, value: call::PROCESSOR };
    let mut steps = vec![load(PROCESSOR), is_ours, answer(KILL), load(NUMBER)];
    for number in call::FREE {
        steps.extend([unless(number, 1), answer(ALLOW)]);
    }
    // To the refusal at the end of the six steps, over the three between.
    let is_run = Step { code: ANY_BIT, holds: 3, fails: 0, value: RUN };
    let is_of_no_file = Step { code: ANY_BIT, holds: 0, fails: 1, value: OF_NO_FILE };
    steps.extend([unless(call::MAP, 6), load(THIRD), is_run, load(FOURTH), is_of_no_file]);
    steps.extend([answer(ALLOW), answer(KILL)]);
    steps.extend([unless(call::READ, 6), load(FIRST)]);
    steps.extend([unless(0, 1), answer(ALLOW), unless(talk, 1), answer(ALLOW), answer(KILL)]);
    steps.extend([unless(call::WRITE, 7), load(FIRST)]);
    for own in [1, 2, talk] {
        steps.extend([unless(own, 1), answer(ALLOW)]);
    }
    steps.push(answer(KILL));
    steps
}

/// Turns the filter on, for good.
pub(crate) fn turn_on(talk: Option<BorrowedFd<'_>>) -> Result<(), Error> {
    let step = "the filter of system calls";
    // Without one, standard error's number a second time.
    let talk = talk.map_or(Ok(2), |talk| u32::try_from(talk.as_raw_fd()));
    let talk = talk.map_err(|error| Error { step, cause: io::Error::other(error) })?;
    let steps = steps(talk);
    let length = u16::try_from(steps.len())
        .map_err(|error| Error { step, cause: io::Error::other(error) })?;
    let program = Program { length, steps: steps.as_ptr() };
    let no_flags: c_uint = 0;
    #[expect(unsafe_code, reason = "the standard library has no safe form of this")]
    // SAFETY: `program` is a whole `struct sock_fprog` whose pointer is to `length` steps, and both outlive
    // the call, which copies them.
    let answer = unsafe { syscall(call::SECCOMP, SET_FILTER, no_flags, &raw const program) };
    done(step, answer)
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOW, ANSWER, ANY_BIT, EQUAL, FIRST, FOURTH, KILL, LOAD, NUMBER, PROCESSOR, THIRD,
    };
    use super::{call, steps};

    /// The descriptor that the process talks on.
    const TALK: u32 = 4;

    /// What the filter answers to a call, worked out as the system does.
    fn answer(processor: u32, number: u32, first: u32, third: u32, fourth: u32) -> u32 {
        let (steps, mut at, mut taken) = (steps(TALK), 0, 0);
        loop {
            let step = steps.get(at).expect("a filter that ends without an answer");
            let passed = match step.code {
                LOAD => {
                    taken = match step.value {
                        NUMBER => number,
                        PROCESSOR => processor,
                        FIRST => first,
                        THIRD => third,
                        FOURTH => fourth,
                        place => panic!("nothing is known to be at {place}"),
                    };
                    0
                }
                EQUAL if taken == step.value => step.holds,
                ANY_BIT if taken & step.value != 0 => step.holds,
                EQUAL | ANY_BIT => step.fails,
                ANSWER => return step.value,
                code => panic!("no step this filter should have: {code}"),
            };
            at = at.checked_add(1).and_then(|next| next.checked_add(passed.into())).unwrap();
        }
    }

    /// Every number up to well beyond the last there is, with each argument that is looked at as it may
    /// be and as it may not.
    #[test]
    fn only_what_is_listed_is_allowed() {
        for number in 0..1024 {
            for first in 0..6 {
                // Read, write, run, and all three.
                for third in [1, 2, 4, 7] {
                    // Shared and private memory of a file, and private memory of none.
                    for fourth in [1, 2, 0x22] {
                        let is_allowed = match number {
                            call::READ => first == 0 || first == TALK,
                            call::WRITE => first == 1 || first == 2 || first == TALK,
                            call::MAP => third <= 2 && fourth == 0x22,
                            free => call::FREE.contains(&free),
                        };
                        let wanted = if is_allowed { ALLOW } else { KILL };
                        let told = answer(call::PROCESSOR, number, first, third, fourth);
                        assert_eq!(told, wanted, "{number} {first} {third} {fourth}");
                    }
                }
            }
        }
    }

    #[test]
    fn calls_as_on_another_processor_are_refused() {
        // `AUDIT_ARCH_I386`, whose number 11 runs a program, where ours gives memory back; and x86-64's
        // second set of numbers, x32.
        assert_eq!(answer(call::PROCESSOR, 11, 0, 0, 0), ALLOW);
        assert_eq!(answer(0x4000_0003, 11, 0, 0, 0), KILL);
        for number in [0x4000_0000, 0x4000_00E7] {
            assert_eq!(answer(call::PROCESSOR, number, 0, 0, 0), KILL);
        }
    }
}
