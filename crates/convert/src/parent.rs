//! The half that opens files and never looks inside them.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, BufRead, BufReader, ErrorKind, Read};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use para_confine::rename_new;
use para_json::Value;

use crate::child::{NAMED_TGA, ROLE, Report};
use crate::fault::{Code, Fault};
use crate::fonts::Installed;
use crate::format::Format;
use crate::options::Settings;
use crate::request::{Job, Place, Request};
use crate::talk::{Answering, Ask, LONGEST_LINE};

/// `O_NONBLOCK` and `O_NOCTTY` on x86-64 (`asm-generic/fcntl.h`): to open a pipe that nobody writes to
/// does not wait, and a terminal does not become ours.
pub(crate) const OPEN_FLAGS: i32 = 0o4000 | 0o400;

/// The most that names of files may take of one answer, in bytes. It is put together in memory.
const LONGEST_NAMES: usize = 64 << 20;

/// A job whose places and formats are settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Planned {
    pub(crate) input: Place,
    pub(crate) output: Place,
    pub(crate) settings: Settings,
    /// By the input's name, which is believed only where the file does not tell.
    pub(crate) is_named_tga: bool,
    /// A folder that was named as one, and is made if it is not there.
    pub(crate) folder: Option<PathBuf>,
}

/// Settles every job. Nothing is touched if one of them makes no sense.
pub(crate) fn plan(request: Request) -> Result<Vec<Planned>, Fault> {
    let mut planned = Vec::new();
    let mut taken = BTreeMap::new();
    let (mut reads_standard, mut writes_standard) = (false, false);
    let mut read = BTreeMap::new();
    let mut told = 0_usize;
    for (number, job) in request.jobs.into_iter().enumerate() {
        let job = settle(job)?;
        if let Place::File(path) = &job.input {
            read.entry(true_name(path)).or_insert_with(Vec::new).push(number);
        }
        let is_again = match &job.output {
            Place::File(path) => taken.insert(true_name(path), number).is_some(),
            Place::Standard => std::mem::replace(&mut writes_standard, true),
        };
        if is_again {
            let message = format!("two files would be written to {}", shown(&job.output));
            return Err(Fault::new(Code::InvalidRequest, message));
        }
        if job.input == Place::Standard && std::mem::replace(&mut reads_standard, true) {
            return Err(Fault::new(Code::InvalidRequest, "standard input can be read only once"));
        }
        // A message may name either once more.
        told = [&job.input, &job.output]
            .into_iter()
            .fold(told, |all, place| all.saturating_add(told_length(place).saturating_mul(2)));
        if told > LONGEST_NAMES {
            let message = "the names of all the files are too long for one answer: send fewer";
            return Err(Fault::new(Code::InvalidRequest, message));
        }
        planned.push(job);
    }
    // They are converted at once, so another would read either the old file or the new one.
    for (path, number) in &taken {
        if read.get(path).is_some_and(|readers| readers.iter().any(|own| own != number)) {
            let message = format!(
                "{} is the output of one job and the input of another",
                path.to_string_lossy()
            );
            return Err(Fault::new(Code::InvalidRequest, message));
        }
    }
    Ok(planned)
}

pub(crate) fn shown(place: &Place) -> String {
    match place {
        Place::File(path) => path.to_string_lossy().into_owned(),
        Place::Standard => "-".to_owned(),
    }
}

fn settle(job: Job) -> Result<Planned, Fault> {
    let Job { input, output, mut settings } = job;
    let wrong = |message: String| Fault::new(Code::InvalidRequest, message);
    let extension = |path: &Path| path.extension().and_then(|own| own.to_str()).map(str::to_owned);
    let folder = match &output {
        Some(Place::File(path)) => {
            path.is_dir() || path.as_os_str().as_encoded_bytes().ends_with(b"/")
        }
        Some(Place::Standard) => false,
        None => true,
    };
    let made = match &output {
        Some(Place::File(path)) if folder => Some(path.clone()),
        _ => None,
    };
    if let (None, false, Some(Place::File(path))) = (settings.to, folder, &output) {
        settings.to = extension(path).and_then(|own| Format::named(&own));
    }
    let to = settings
        .to
        .ok_or_else(|| wrong(format!("{}: say which format to write, with --to", shown(&input))))?;
    if !to.is_written() {
        return Err(wrong(format!("{} cannot be written yet; see --formats", to.name())));
    }
    if let Some(name) = settings.useless() {
        return Err(wrong(format!("{} has no use for {name}", to.name())));
    }
    let output = match (output, &input) {
        (output, Place::File(input)) if folder => {
            let extension = to.facts().and_then(|facts| facts.extensions.first().copied());
            // What follows the last point is taken off only if it is a format's: `v1.2` is a name.
            let stem = match input.extension().and_then(|own| own.to_str()).and_then(Format::named)
            {
                Some(_) => input.with_extension(""),
                None => input.clone(),
            };
            let mut named = stem.into_os_string();
            named.push(".");
            named.push(extension.unwrap_or_default());
            let named = PathBuf::from(named);
            let name = named
                .file_name()
                .filter(|_| input.file_name().is_some())
                .ok_or_else(|| wrong(format!("{} is no file", input.to_string_lossy())))?;
            match output {
                Some(Place::File(folder)) => Place::File(folder.join(name)),
                _ => Place::File(named),
            }
        }
        (Some(output), _) if !folder => output,
        _ => {
            return Err(wrong(
                "say where to write what comes from standard input, with --output".into(),
            ));
        }
    };
    let is_named_tga = match &input {
        Place::File(path) => {
            extension(path).and_then(|own| Format::named(&own)) == Some(Format::Tga)
        }
        Place::Standard => false,
    };
    Ok(Planned { input, output, settings, is_named_tga, folder: made })
}

/// One name for each file, however it is spelled: by the true place of the nearest folder that is there,
/// and where a link of that name leads. Folders that are still to be made hold no links, so that `..`
/// after one only takes it back.
fn true_name(path: &Path) -> PathBuf {
    let is_there = |own: &&Path| own.as_os_str().is_empty() || fs::symlink_metadata(own).is_ok();
    let found = path.ancestors().find(is_there).unwrap_or(Path::new(""));
    let start = if found.as_os_str().is_empty() { Path::new(".") } else { found };
    let mut name = fs::canonicalize(start).unwrap_or_else(|_lost| found.to_owned());
    for part in path.strip_prefix(found).unwrap_or(path).components() {
        match part {
            Component::Normal(part) => name.push(part),
            Component::ParentDir => drop(name.pop()),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    name
}

/// The length of a place's name in the answer, with what has to be escaped.
fn told_length(place: &Place) -> usize {
    Value::from(shown(place)).to_string().len()
}

/// Converts all of them, some at once, and hands each to `done` with its place among them as it is over.
pub(crate) fn convert_all(
    jobs: &[Planned],
    at_once: Option<usize>,
    mut done: impl FnMut(usize, Report),
) {
    let usual = || thread::available_parallelism().map_or(1, usize::from);
    let workers = at_once.unwrap_or_else(usual).min(jobs.len());
    let next = AtomicUsize::new(0);
    let work = |tell: &dyn Fn(usize, Report)| {
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = jobs.get(number) else { break };
            tell(number, convert(job));
        }
    };
    thread::scope(|scope| {
        let (tell, told) = mpsc::channel();
        for _ in 1..workers {
            let tell = tell.clone();
            let work = &work;
            let own = move || {
                work(&|number, report| {
                    // Nobody listens only once this function is being left by a panic.
                    drop(tell.send((number, report)));
                });
            };
            // With fewer threads than wished for it takes longer, and is the same.
            if thread::Builder::new().spawn_scoped(scope, own).is_err() {
                break;
            }
        }
        // This thread works too, so that one file needs no other.
        work(&|number, report| drop(tell.send((number, report))));
        drop(tell);
        for (number, report) in told {
            done(number, report);
        }
    });
}

fn failed(fault: Fault) -> Report {
    Report { fault: Some(fault), ..Report::default() }
}

fn convert(job: &Planned) -> Report {
    let input = match open(&job.input) {
        Ok(input) => input,
        Err(fault) => return failed(fault),
    };
    let is_dry = job.settings.dry_run == Some(true);
    let is_forced = job.settings.force == Some(true);
    match &job.output {
        Place::Standard if is_dry => child(job, input, Stdio::null()),
        Place::Standard => child(job, input, Stdio::inherit()),
        Place::File(path) => {
            let (target, old) = match Old::of(path, is_forced) {
                Ok(found) => found,
                Err(fault) => return failed(fault),
            };
            if is_dry {
                let parent = target.parent().filter(|own| !own.as_os_str().is_empty());
                if job.folder.is_none() && !parent.is_none_or(Path::is_dir) {
                    return failed(unwritable(path, &ErrorKind::NotFound.into()));
                }
                return child(job, input, Stdio::null());
            }
            if let Some(folder) = &job.folder
                && let Err(error) = fs::create_dir_all(folder)
            {
                return failed(unwritable(folder, &error));
            }
            let (temporary, file) = match Temporary::beside(&target, old.is_some()) {
                Ok(made) => made,
                Err(error) => return failed(unwritable(path, &error)),
            };
            let own = match file.try_clone() {
                Ok(own) => own,
                Err(error) => return failed(unwritable(path, &error)),
            };
            let mut report = child(job, input, own.into());
            if report.fault.is_none() {
                report.fault = publish(temporary, &file, &target, is_forced, old).err();
            }
            report
        }
    }
}

/// What is known of a file that is to be replaced.
struct Old {
    permissions: Permissions,
}

impl Old {
    /// Where the output goes, which is where a link leads, and what is there. It may be there only if it is
    /// to be replaced, and has to be a file then: not a device, nor a pipe, nor a folder.
    fn of(path: &Path, is_forced: bool) -> Result<(PathBuf, Option<Self>), Fault> {
        if fs::symlink_metadata(path).is_err() {
            return Ok((path.to_owned(), None));
        }
        if !is_forced {
            return Err(exists(path));
        }
        let wrong = |error: io::Error| unwritable(path, &error);
        let target = fs::canonicalize(path).map_err(wrong)?;
        let about = fs::metadata(&target).map_err(wrong)?;
        if !about.is_file() {
            return Err(wrong(io::Error::other("only a regular file is replaced")));
        }
        Ok((target, Some(Self { permissions: about.permissions() })))
    }
}

fn exists(path: &Path) -> Fault {
    let message = format!("{} exists; --force replaces it", path.to_string_lossy());
    Fault::new(Code::OutputExists, message)
}

fn unwritable(path: &Path, error: &io::Error) -> Fault {
    Fault::new(Code::OutputUnwritable, format!("{}: {error}", path.to_string_lossy()))
}

fn open(input: &Place) -> Result<Stdio, Fault> {
    let Place::File(path) = input else { return Ok(Stdio::inherit()) };
    let wrong = |why: String| {
        Fault::new(Code::InputUnreadable, format!("{}: {why}", path.to_string_lossy()))
    };
    let file = OpenOptions::new().read(true).custom_flags(OPEN_FLAGS).open(path);
    let file = file.map_err(|error| wrong(error.to_string()))?;
    let about = file.metadata().map_err(|error| wrong(error.to_string()))?;
    if about.is_file() { Ok(file.into()) } else { Err(wrong("not a regular file".to_owned())) }
}

/// Runs the confined half on one file.
fn child(job: &Planned, input: Stdio, output: Stdio) -> Report {
    let crashed = |why: String| failed(Fault::new(Code::ConverterCrashed, why));
    // The child's standard error, which it is also answered on.
    let (talk, theirs) = match UnixStream::pair() {
        Ok(pair) => pair,
        Err(error) => return crashed(format!("the converter did not start: {error}")),
    };
    // This very program, even if another has taken its name since.
    let started = Command::new("/proc/self/exe")
        .arg(ROLE)
        .arg(job.settings.to_json().to_string())
        .args(job.is_named_tga.then_some(NAMED_TGA))
        .env_clear()
        .stdin(input)
        .stdout(output)
        .stderr(OwnedFd::from(theirs))
        .spawn();
    let mut process = match started {
        Ok(process) => process,
        Err(error) => return crashed(format!("the converter did not start: {error}")),
    };
    let report = listen(talk);
    let status = match process.wait() {
        Ok(status) => status,
        Err(error) => return crashed(format!("the converter was lost: {error}")),
    };
    match report {
        // A success needs both: the word, and an end as it should be.
        Some(report) if status.success() || report.fault.is_some() => report,
        _ => failed(ended(status)),
    }
}

/// Answers what the child asks until it reports. `None` if it ends before, or says anything else.
fn listen(talk: UnixStream) -> Option<Report> {
    let mut talk = BufReader::new(talk);
    let mut answering = Answering::new();
    loop {
        let mut line = Vec::new();
        talk.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line).ok()?;
        let Some(ask) = Ask::from_json(&line) else { return Report::from_json(&line) };
        answering.answer(&ask, Installed::here(), talk.get_mut()).ok()?;
    }
}

/// Why a child ended that left no word.
fn ended(status: ExitStatus) -> Fault {
    // Signals, from `asm-generic/signal.h`.
    /// What ends a process that used up its processor time.
    const SIGKILL: i32 = 9;
    /// What ends a process that lasted too long.
    const SIGALRM: i32 = 14;
    /// What ends a process that wrote too long a file.
    const SIGXFSZ: i32 = 25;
    /// What ends a process that makes a forbidden call.
    const SIGSYS: i32 = 31;
    let crashed = |why: &str| Fault::new(Code::ConverterCrashed, why);
    match status.signal() {
        Some(SIGKILL) => {
            Fault::new(Code::TooMuchWork, "the converter was stopped: too much time or memory")
        }
        Some(SIGALRM) => {
            Fault::new(Code::TooMuchWork, "the converter was stopped: it took more than an hour")
        }
        Some(SIGXFSZ) => Fault::new(Code::TooLarge, "the output is larger than the limits allow"),
        Some(SIGSYS) => crashed("the converter tried what it must not do, and was stopped"),
        Some(number) => crashed(&format!("the converter was ended by signal {number}")),
        None => crashed("the converter ended without a word"),
    }
}

/// A file beside the one that is to be, removed unless it takes that one's place.
struct Temporary(Option<PathBuf>);

impl Temporary {
    /// `is_private` while what it replaces may not be for everybody: nobody else may read it then.
    fn beside(path: &Path, is_private: bool) -> io::Result<(Self, File)> {
        /// How many names are tried. One is enough unless a run with our number was killed here.
        const TRIES: u32 = 100;
        /// Reading and writing for the owner, and for everybody, of which the user's own mask takes away.
        const MODES: (u32, u32) = (0o600, 0o666);
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let mode = if is_private { MODES.0 } else { MODES.1 };
        for _ in 0..TRIES {
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            // Without the output's name, which may be as long as a name can be.
            let own = format!(".para-convert-{}-{number}.tmp", std::process::id());
            let own = path.with_file_name(own);
            match OpenOptions::new().write(true).create_new(true).mode(mode).open(&own) {
                Ok(file) => return Ok((Self(Some(own)), file)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            // If it cannot be removed it stays, under a name that says what it is.
            drop(fs::remove_file(path));
        }
    }
}

/// Puts a whole file in its place, at once.
fn publish(
    mut temporary: Temporary,
    file: &File,
    path: &Path,
    is_forced: bool,
    old: Option<Old>,
) -> Result<(), Fault> {
    let wrong = |error: io::Error| {
        let is_there = error.kind() == ErrorKind::AlreadyExists;
        if is_there { exists(path) } else { unwritable(path, &error) }
    };
    if let Some(old) = old {
        file.set_permissions(old.permissions).map_err(wrong)?;
    }
    file.sync_all().map_err(wrong)?;
    let Some(own) = temporary.0.clone() else { return Ok(()) };
    if is_forced {
        fs::rename(&own, path).map_err(wrong)?;
        temporary.0 = None;
        return Ok(());
    }
    // Three ways to take a name that nobody has, each for file systems without the one before.
    match rename_new(&own, path) {
        Ok(()) => {
            temporary.0 = None;
            return Ok(());
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(wrong(error)),
        Err(_) => {}
    }
    match fs::hard_link(&own, path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            // The name is taken first, which fails if it is there, and the whole file then put over it. Only here
            // there is a moment with an empty file under that name, should this program be killed in it.
            OpenOptions::new().write(true).create_new(true).open(path).map_err(wrong)?;
            fs::rename(&own, path).map_err(|error| {
                drop(fs::remove_file(path));
                wrong(error)
            })?;
            temporary.0 = None;
            Ok(())
        }
        linked => linked.map_err(wrong),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::{Code, ended};

    #[test]
    fn a_child_that_left_no_word_is_told_by_how_it_ended() {
        // A wait status is the signal, or the exit status times 256.
        for (status, code) in [
            (9, Code::TooMuchWork),
            (14, Code::TooMuchWork),
            (25, Code::TooLarge),
            (31, Code::ConverterCrashed),
            (6, Code::ConverterCrashed),
            (0, Code::ConverterCrashed),
            (256, Code::ConverterCrashed),
        ] {
            assert_eq!(ended(ExitStatus::from_raw(status)).code, code, "{status}");
        }
    }
}
