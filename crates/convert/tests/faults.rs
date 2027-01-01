//! The writing of files while the system fails (TS-25). Each way to write is run once under `strace`, to see which
//! system calls it makes. Then it is run once for each of them, with that one failing, and once more, killed at that one,
//! as in a crash. Whatever happens:
//!
//! - what was there is whole in its place, or what was to come is: never nothing, and never a part of it;
//! - the input is as it was;
//! - the answer is true, and where none can be given, the exit status says so;
//! - nothing is left behind, unless the program was killed or the removal is what failed.
//!
//! strace counts calls for each process by itself, so that a fault for the converter, the confined half, may hit its parent
//! first. The converter is therefore run by itself too. Once it is confined, an error cannot be tried on it: strace makes the
//! call fail by changing its number, and the filter kills who makes an unknown call. What it does when its reading or writing
//! fails is tried with real failures, in `convert.rs`.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test may fail")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use para_json::{Limits, Value, parse};

const PROGRAM: &str = env!("CARGO_BIN_EXE_para-convert");
/// The argument that makes it the converter.
const ROLE: &str = "--confined-child";

/// What is converted: two pixels.
const INPUT: &[u8] = b"P3\n2 1\n255\n1 2 3 4 5 6\n";
/// What is there before it is replaced.
const OLD: &[u8] = b"what was there";

/// Calls that are left alone. Those for memory: a program that gets none ends, which no answer can tell of. Those for locks and
/// signals, whose failing the standard library takes for the end. Those that end the program. And `execve`, whose first is that
/// of the program itself; that the converter does not start is tried with the calls that make its process.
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
    log: String,
}

impl Run {
    /// Whether the fault came to pass. Calls that wait may be interrupted and made again, and their number is not always the same.
    fn has_had(&self, call: &str) -> bool {
        self.log.lines().any(|line| {
            line.contains("killed by SIGKILL") || line.contains("(INJECTED)") && line.contains(call)
        })
    }
}

/// How the program is run under strace.
enum Half<'a> {
    Whole,
    /// The converter alone, with these settings.
    Converter(&'a str),
}

fn run(way: &Way, half: &Half<'_>, folder: &Path, injected: &[String]) -> Run {
    fs::create_dir(folder).unwrap();
    fs::write(folder.join("in.ppm"), INPUT).unwrap();
    let output = folder.join(way.output);
    if way.is_replaced {
        fs::write(&output, OLD).unwrap();
    }
    let log = folder.with_extension("log");
    let said = folder.with_extension("said");
    let mut command = Command::new("strace");
    // Texts of any length, for the settings that are read from them.
    command.args(["-f", "-q", "-s", "4096", "-o"]).arg(&log);
    for what in way.lacking.iter().map(|own| (*own).to_owned()).chain(injected.iter().cloned()) {
        command.arg("-e").arg(format!("inject={what}"));
    }
    command.arg(PROGRAM);
    let to = fs::File::create(&said).unwrap();
    match half {
        Half::Whole => {
            command.args(["--json", "in.ppm"]).args(way.arguments);
            command.stdin(Stdio::null()).stdout(to).stderr(Stdio::null());
        }
        Half::Converter(settings) => {
            command.args([ROLE, settings]);
            command.stdin(fs::File::open(folder.join("in.ppm")).unwrap());
            command.stdout(fs::File::create(&output).unwrap()).stderr(to);
        }
    }
    let path = std::env::var_os("PATH").unwrap();
    let mut process = command.current_dir(folder).env_clear().env("PATH", path).spawn().unwrap();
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
    let text = String::from_utf8_lossy(&fs::read(&log).unwrap()).into_owned();
    let calls = text.lines().filter_map(|line| {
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
        log: text.clone(),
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
    // The bytes are there all the same: only the answer shows these.
    if ["fsync", "fchmod"].contains(&call) && is_said_done(&run.said) == Some(true) {
        return Some(format!("a failure that is not told: {said}"));
    }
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

/// The calls to try, each with its number among those of its name in its process. What is before the first with `mark` in its
/// arguments is the loading of the program.
fn places(calls: &[(String, String, String)], mark: &str) -> BTreeSet<(String, usize)> {
    let mut counts = BTreeMap::new();
    let mut before = BTreeMap::new();
    let (mut all, mut has_begun) = (BTreeSet::new(), false);
    for (process, name, arguments) in calls {
        has_begun |= arguments.contains(mark) && name != "execve";
        let count: &mut usize = counts.entry((process, name)).or_default();
        *count = count.saturating_add(1);
        if !has_begun {
            before.insert(name, *count);
        // The same number in the loading of the parent would be hit first.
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

/// The settings that the parent gave the converter, from the log of its start.
fn settings(log: &str) -> String {
    let start = format!("\"{ROLE}\", \"");
    let (_, rest) = log.split_once(&start).unwrap();
    let (settings, _) = rest.split_once("\"]").unwrap();
    settings.replace("\\\"", "\"")
}

/// Runs `half` once for each fault at each of the `places`, and gives back what `wrong` says of them.
fn try_each(
    way: &Way,
    half: &Half<'_>,
    top: &Path,
    places: BTreeSet<(String, usize)>,
    wrong: &(dyn Fn(&Run, &str) -> Option<String> + Sync),
) {
    /// How often a fault is tried that does not come to pass.
    const TRIES: u32 = 3;
    let hows = ["error=EIO", "error=ENOSPC", "signal=KILL"];
    let faults: Vec<(String, String)> = places
        .into_iter()
        .flat_map(|(call, number)| {
            hows.map(|how| (call.clone(), format!("{call}:{how}:when={number}")))
        })
        // strace has one rule for each call.
        .filter(|(call, _)| !way.lacking.iter().any(|own| own.starts_with(&format!("{call}:"))))
        .collect();
    let (next, missed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let work = || {
        let mut found = Vec::new();
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some((call, fault)) = faults.get(number) else { return found };
            let mut tries = 0..TRIES;
            let had = tries.find_map(|_| {
                let run =
                    run(way, half, &top.join(number.to_string()), std::slice::from_ref(fault));
                run.has_had(call).then_some(run)
            });
            let Some(run) = had else {
                missed.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            found.extend(wrong(&run, call).map(|why| format!("{fault}: {why}")));
        }
    };
    let workers = thread::available_parallelism().map_or(1, usize::from);
    let found: Vec<String> = thread::scope(|scope| {
        let all: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        all.into_iter().flat_map(|own| own.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} of {} faults:\n{}", found.len(), faults.len(), found.join("\n"));
    // It would also pass with nothing tried. A few waiting calls may be missed, one in twenty at most.
    let missed = missed.into_inner();
    assert!(faults.len() > 30, "only {} faults", faults.len());
    assert!(missed <= faults.len() / 20, "{missed} of {} never came to pass", faults.len());
}

fn try_everything(way: &Way) {
    let top = std::env::temp_dir().join(format!("para-faults-{}-{}", way.name, std::process::id()));
    fs::create_dir(&top).unwrap();
    let plain = run(way, &Half::Whole, &top.join("plain"), &[]);
    let new = plain.output.clone().unwrap();
    assert_eq!(wrong(way, &plain, &new, ""), None);
    assert_eq!(is_said_done(&plain.said), Some(true));
    assert!(is_written_before_named(&plain.calls, way.output), "{:?}", plain.calls);
    let places = places(&plain.calls, "in.ppm");
    for call in ["write", "fsync"] {
        assert!(places.iter().any(|(own, _)| own == call), "{call} is not tried");
    }
    try_each(way, &Half::Whole, &top, places, &|run, call| wrong(way, run, &new, call));
    fs::remove_dir_all(&top).unwrap();
}

/// The confined half alone. Its word and how it ends are all that the parent goes by: where both are good, the whole picture has to
/// be written, and it has to have been confined.
#[test]
fn the_converter_alone() {
    let way = Way {
        name: "converter",
        arguments: &["-o", "out.png"],
        output: "out.png",
        is_replaced: false,
        lacking: &[],
    };
    let top = std::env::temp_dir().join(format!("para-faults-{}-{}", way.name, std::process::id()));
    fs::create_dir(&top).unwrap();
    let whole = run(&way, &Half::Whole, &top.join("whole"), &[]);
    let (new, settings) = (whole.output.unwrap(), settings(&whole.log));
    let half = Half::Converter(&settings);
    let plain = run(&way, &half, &top.join("plain"), &[]);
    assert!(plain.status.success(), "{:?}", String::from_utf8_lossy(&plain.said));
    assert_eq!(plain.output.as_ref(), Some(&new));
    // It begins with a second descriptor for what it talks on.
    let places = places(&plain.calls, "F_DUPFD");
    for call in ["prctl", "prlimit64", "read", "write"] {
        assert!(places.iter().any(|(own, _)| own == call), "{call} is not tried");
    }
    try_each(&way, &half, &top, places, &|run, call| {
        let is_confining = ["prctl", "prlimit64", "seccomp"].contains(&call);
        if !run.status.success() {
            None
        } else if is_confining {
            Some("it went on without being confined".to_owned())
        } else if run.output.as_ref() != Some(&new) {
            Some("it says that all was written".to_owned())
        } else {
            None
        }
    });
    fs::remove_dir_all(&top).unwrap();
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
