//! The writing of files while the system fails (TS-25). Each way to write is run once under `strace`, to see which
//! system calls it makes. Then it is run once for each of them, with that one failing, and once more, killed at that one,
//! as in a crash. Whatever happens:
//!
//! - what was there is whole in its place, or what was to come is: never nothing, and never a part of it;
//! - the input is as it was;
//! - the answer is true, and where none can be given, the exit status says so;
//! - nothing is left behind, unless the program was killed or the removal is what failed.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test may fail")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use para_json::{Limits, Value, parse};

const PROGRAM: &str = env!("CARGO_BIN_EXE_para-convert");

/// What is converted: two pixels.
const INPUT: &[u8] = b"P3\n2 1\n255\n1 2 3 4 5 6\n";
/// What is there before it is replaced.
const OLD: &[u8] = b"what was there";

/// Calls that are left alone. Those for memory: a program that gets none ends, which no answer can tell of. And those that
/// cannot fail, or whose failing the standard library takes for the end.
const LEFT_ALONE: [&str; 14] = [
    "brk",
    "madvise",
    "mmap",
    "mprotect",
    "mremap",
    "munmap",
    "exit",
    "exit_group",
    "execve",
    "futex",
    "rt_sigaction",
    "rt_sigprocmask",
    "rt_sigreturn",
    "sigaltstack",
];

/// How long one run may take. It takes some hundredths of a second.
const PATIENCE: Duration = Duration::from_secs(20);

/// A way to write.
struct Way {
    name: &'static str,
    /// What is asked for beside the input.
    arguments: &'static [&'static str],
    /// Where the output goes.
    output: &'static str,
    is_replaced: bool,
    /// What fails all the time, as on some file systems.
    lacking: &'static [&'static str],
}

/// What one run came to.
struct Run {
    status: ExitStatus,
    said: Vec<u8>,
    /// The output, if it is there.
    output: Option<Vec<u8>>,
    input: Vec<u8>,
    /// What was left behind beside it.
    left: Vec<String>,
    /// The calls made, each with its process and arguments.
    calls: Vec<(String, String, String)>,
}

fn run(way: &Way, folder: &Path, injected: &[String]) -> Run {
    fs::create_dir(folder).unwrap();
    fs::write(folder.join("in.ppm"), INPUT).unwrap();
    let output = folder.join(way.output);
    if way.is_replaced {
        fs::write(&output, OLD).unwrap();
    }
    let log = folder.with_extension("log");
    let said = folder.with_extension("said");
    let mut command = Command::new("strace");
    command.args(["-f", "-qq", "-o"]).arg(&log);
    for what in way.lacking.iter().map(|own| (*own).to_owned()).chain(injected.iter().cloned()) {
        command.arg("-e").arg(format!("inject={what}"));
    }
    let mut process = command
        .args([PROGRAM, "--json", "in.ppm"])
        .args(way.arguments)
        .current_dir(folder)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .stdin(Stdio::null())
        .stdout(fs::File::create(&said).unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    let status = loop {
        if let Some(status) = process.try_wait().unwrap() {
            break status;
        }
        if begun.elapsed() > PATIENCE {
            process.kill().unwrap();
            panic!("{}: it hangs with {injected:?}", way.name);
        }
        thread::sleep(Duration::from_millis(1));
    };
    let calls = String::from_utf8_lossy(&fs::read(&log).unwrap()).into_owned();
    let calls = calls.lines().filter_map(|line| {
        let (process, call) = line.split_once(' ')?;
        let (name, arguments) = call.trim_start().split_once('(')?;
        let is_name = name.bytes().all(|own| own.is_ascii_alphanumeric() || own == b'_');
        is_name.then(|| (process.to_owned(), name.to_owned(), arguments.to_owned()))
    });
    let beside = output.parent().and_then(|own| fs::read_dir(own).ok());
    let names = beside.into_iter().flatten().map(|own| own.unwrap().file_name());
    let names = names.map(|own| own.to_string_lossy().into_owned());
    let run = Run {
        status,
        said: fs::read(&said).unwrap(),
        output: fs::read(&output).ok(),
        input: fs::read(folder.join("in.ppm")).unwrap(),
        left: names.filter(|own| own.starts_with(".para-convert-")).collect(),
        calls: calls.collect(),
    };
    for file in [&log, &said] {
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir_all(folder).unwrap();
    run
}

/// Whether the answer says that it was done. `None` if it is no whole answer.
fn is_said_done(said: &[u8]) -> Option<bool> {
    let Ok(Value::Object(answer)) = parse(said, Limits::default()) else { return None };
    match answer.get("ok") {
        Some(Value::Bool(own)) => Some(*own),
        _ => None,
    }
}

/// What is wrong with a run in which `call` failed, or at which the program was killed.
fn wrong(way: &Way, run: &Run, new: &[u8], call: &str) -> Option<String> {
    let is_new = run.output.as_deref() == Some(new);
    let is_old = run.output.as_deref() == way.is_replaced.then_some(OLD);
    if run.input != INPUT {
        return Some("the input was changed".to_owned());
    }
    let is_killed = run.status.signal().is_some();
    let is_last_resort = way.lacking.len() == 2;
    if is_killed && is_last_resort && run.output.as_deref() == Some(b"") {
        return None;
    }
    if !is_new && !is_old {
        let length = run.output.as_ref().map(Vec::len);
        return Some(format!("neither the old nor the new is there, but {length:?} bytes"));
    }
    if is_killed {
        return None;
    }
    let said = String::from_utf8_lossy(&run.said);
    match is_said_done(&run.said) {
        Some(is_done) if is_done != is_new => {
            return Some(format!("it says what is not so: {said}"));
        }
        Some(is_done) if is_done != run.status.success() => {
            return Some(format!("{} beside: {said}", run.status));
        }
        None if run.status.success() => return Some(format!("no whole answer: {said}")),
        _ => {}
    }
    if !run.left.is_empty() && call != "unlink" {
        return Some(format!("left behind: {:?}", run.left));
    }
    None
}

/// The calls to try, each with its number among those of its name in its process. What is before the first that has to do with
/// our files is the loading of the program.
fn places(calls: &[(String, String, String)]) -> BTreeSet<(String, usize)> {
    let mut counts = BTreeMap::new();
    let mut before = BTreeMap::new();
    let (mut all, mut has_begun) = (BTreeSet::new(), false);
    for (process, name, arguments) in calls {
        has_begun |= arguments.contains("in.ppm") && name != "execve";
        let count: &mut usize = counts.entry((process, name)).or_default();
        *count = count.saturating_add(1);
        if !has_begun {
            before.insert(name, *count);
        // strace counts for each process by itself: a call of the converter's with a number that the parent's loading had too would
        // hit that one.
        } else if !LEFT_ALONE.contains(&name.as_str())
            && *count > before.get(name).copied().unwrap_or(0)
        {
            all.insert((name.clone(), *count));
        }
    }
    all
}

/// The contents have to be on the disk before they get their name.
fn is_written_before_named(calls: &[(String, String, String)], output: &str) -> bool {
    let naming = ["link", "linkat", "rename", "renameat", "renameat2"];
    let named = calls.iter().position(|(_, name, arguments)| {
        naming.contains(&name.as_str()) && arguments.contains(&format!("{output}\""))
    });
    let synced = calls.iter().position(|(_, name, _)| name == "fsync");
    synced.zip(named).is_some_and(|(synced, named)| synced < named)
}

fn try_everything(way: &Way) {
    let top = std::env::temp_dir().join(format!("para-faults-{}-{}", way.name, std::process::id()));
    fs::create_dir(&top).unwrap();
    let plain = run(way, &top.join("plain"), &[]);
    let new = plain.output.clone().unwrap();
    assert_eq!(wrong(way, &plain, &new, ""), None);
    assert_eq!(is_said_done(&plain.said), Some(true));
    assert!(is_written_before_named(&plain.calls, way.output), "{:?}", plain.calls);

    let hows = ["error=EIO", "error=ENOSPC", "signal=KILL"];
    let faults: Vec<(String, String)> = places(&plain.calls)
        .into_iter()
        .flat_map(|(call, number)| {
            hows.map(|how| (call.clone(), format!("{call}:{how}:when={number}")))
        })
        // strace has one rule for each call.
        .filter(|(call, _)| !way.lacking.iter().any(|own| own.starts_with(&format!("{call}:"))))
        .collect();
    // It would also pass with nothing tried.
    assert!(faults.len() > 60, "only {}", faults.len());
    for call in ["write", "fsync"] {
        assert!(faults.iter().any(|(own, _)| own == call), "{call} is not tried");
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some((call, fault)) = faults.get(number) else { return found };
            let run = run(way, &top.join(number.to_string()), std::slice::from_ref(fault));
            found.extend(wrong(way, &run, &new, call).map(|why| format!("{fault}: {why}")));
        }
    };
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let found: Vec<String> = thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        all.into_iter().flat_map(|own| own.join().unwrap()).collect()
    });
    fs::remove_dir_all(PathBuf::from(&top)).unwrap();
    assert!(found.is_empty(), "{} of {} faults:\n{}", found.len(), faults.len(), found.join("\n"));
}

#[test]
fn a_new_file() {
    try_everything(&Way {
        name: "new",
        arguments: &["-o", "out.png"],
        output: "out.png",
        is_replaced: false,
        lacking: &[],
    });
}

#[test]
fn a_file_that_is_replaced() {
    try_everything(&Way {
        name: "replaced",
        arguments: &["--force", "-o", "out.png"],
        output: "out.png",
        is_replaced: true,
        lacking: &[],
    });
}

#[test]
fn a_file_in_a_new_folder() {
    try_everything(&Way {
        name: "folder",
        arguments: &["--to", "png", "-o", "a/b/"],
        output: "a/b/in.png",
        is_replaced: false,
        lacking: &[],
    });
}

/// As on NFS, which cannot rename without replacing.
#[test]
fn a_new_file_where_names_are_taken_by_a_link() {
    try_everything(&Way {
        name: "linked",
        arguments: &["-o", "out.png"],
        output: "out.png",
        is_replaced: false,
        lacking: &["renameat2:error=EINVAL"],
    });
}

/// The last resort. It has the one moment in which a kill leaves an empty file.
#[test]
fn a_new_file_where_there_is_neither() {
    try_everything(&Way {
        name: "neither",
        arguments: &["-o", "out.png"],
        output: "out.png",
        is_replaced: false,
        lacking: &["renameat2:error=EINVAL", "link:error=EPERM"],
    });
}
