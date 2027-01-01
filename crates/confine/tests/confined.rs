//! A confined process from outside: what it can still do, and how it ends when it tries anything else.
#![expect(clippy::unwrap_used, reason = "helpers of tests, whose failure is the test's")]

use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output, Stdio};

// Signals, from the system's `asm-generic/signal.h`.
/// A call that the filter does not allow.
const SIGSYS: i32 = 31;
/// More processor time than is allowed, where the limit is a hard one too.
const SIGKILL: i32 = 9;
/// A file longer than is allowed.
const SIGXFSZ: i32 = 25;

fn tries(what: &str, output: Stdio) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_try-confined"))
        .arg(what)
        .stdin(Stdio::piped())
        .stdout(output)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may have ended without reading, which is for the test to judge.
    drop(process.stdin.take().unwrap().write_all(b"input"));
    process.wait_with_output().unwrap()
}

fn succeeds(what: &str) -> (String, String) {
    let output = tries(what, Stdio::piped());
    assert_eq!(output.status.code(), Some(0), "{what}: {:?}", output.status);
    (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap())
}

#[test]
fn it_can_read_its_input_hold_memory_and_answer() {
    assert_eq!(succeeds("what it may"), ("input".into(), "50331648".into()));
}

#[test]
fn it_can_talk_both_ways_on_one_socket() {
    use std::io::Read;
    let (mut ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
    let process = Command::new(env!("CARGO_BIN_EXE_try-confined"))
        .arg("talk")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(std::os::fd::OwnedFd::from(theirs))
        .spawn()
        .unwrap();
    let mut heard = [0; 5];
    ours.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"hello");
    ours.write_all(b"there").unwrap();
    assert_eq!(process.wait_with_output().unwrap().stdout, b"there");
}

#[test]
fn memory_beyond_the_limit_is_refused_and_not_deadly() {
    assert_eq!(succeeds("too much memory").1, "50331648 true");
}

#[test]
fn a_panic_can_be_caught() {
    assert_eq!(succeeds("a panic").1, "true");
}

#[test]
fn any_other_call_ends_it() {
    for what in [
        "open a file",
        "remove a file",
        "read another file",
        "write another file",
        "run a program",
        "connect",
        "start a thread",
    ] {
        let status = tries(what, Stdio::null()).status;
        assert_eq!(status.signal(), Some(SIGSYS), "{what}: {status:?}");
    }
}

#[test]
fn it_cannot_run_for_ever() {
    assert_eq!(tries("run for ever", Stdio::null()).status.signal(), Some(SIGKILL));
}

#[test]
fn it_cannot_last_for_ever() {
    /// What an alarm that nobody hears ends a process by.
    const SIGALRM: i32 = 14;
    let mut process = Command::new(env!("CARGO_BIN_EXE_try-confined"))
        .arg("wait for ever")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let input = process.stdin.take();
    let status = process.wait().unwrap();
    drop(input);
    assert_eq!(status.signal(), Some(SIGALRM));
}

/// A shell with lower limits than ours, which it may not raise again.
#[test]
fn lower_limits_that_are_there_stay() {
    let script = "ulimit -t 1; ulimit -f 100; ulimit -v 90000; exec \"$0\" 'too much memory'";
    let output = Command::new("sh")
        .args(["-c", script, env!("CARGO_BIN_EXE_try-confined")])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "50331648 true");
}

#[test]
fn it_cannot_fill_the_disk() {
    let path = std::env::temp_dir().join(format!("para-confine-{}", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    let status = tries("write too much", file.into()).status;
    let length = std::fs::metadata(&path).unwrap().len();
    std::fs::remove_file(&path).unwrap();
    assert_eq!((status.signal(), length), (Some(SIGXFSZ), 1 << 20), "{status:?}");
}
