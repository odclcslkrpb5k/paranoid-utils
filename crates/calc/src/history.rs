//! What was asked and answered, in a file of its own: one JSON object a line, the newest last.
//!
//! Several windows may be open. Each change is made to the file as it is then, under a lock, and the file is replaced whole: whatever
//! goes wrong leaves the one that was there.

use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use para_json::{Limits, Object, Value};

use crate::MOST_BYTES;

/// Rows that are kept: months of use, and the owner's choice (2027-01-02).
pub const MOST_ROWS: usize = 1000;

/// Of a longer file the end is read. A thousand rows of ordinary formulas take a hundredth of it.
const MOST_FILE: u64 = 16 << 20;

/// The longest text in a row: a formula in which units were put in is longer than it was typed.
const MOST_TEXT: usize = MOST_BYTES * 2;

/// For how long another window may hold the lock, which takes it a few milliseconds.
const TRIES: u32 = 50;
const BETWEEN_TRIES: Duration = Duration::from_millis(20);

/// Only for the user: what somebody calculates is nobody else's business.
const FOLDER_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

/// From Linux's `asm-generic/fcntl.h`: does not wait for somebody at the other end, if a pipe has the file's name.
const O_NONBLOCK: i32 = 0o4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub formula: String,
    pub answer: String,
    pub is_exact: bool,
}

impl Row {
    fn from_json(line: &[u8]) -> Option<Self> {
        let Value::Object(row) = para_json::parse(line, Limits::default()).ok()? else {
            return None;
        };
        let text = |name| match row.get(name) {
            // What could not have been typed would be shown as something else.
            Some(Value::String(text))
                if text.len() <= MOST_TEXT && !text.chars().any(char::is_control) =>
            {
                Some(text.clone())
            }
            _ => None,
        };
        let Some(Value::Bool(is_exact)) = row.get("exact") else { return None };
        Some(Self { formula: text("formula")?, answer: text("answer")?, is_exact: *is_exact })
    }

    fn to_json(&self) -> String {
        let row = Object::new()
            .with("formula", self.formula.as_str())
            .with("answer", self.answer.as_str())
            .with("exact", Value::Bool(self.is_exact));
        Value::Object(row).to_string()
    }
}

/// A change to the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Add(Row),
    /// The newest that is like this.
    Remove(Row),
    Clear,
}

impl Change {
    fn apply(&self, rows: &mut Vec<Row>) {
        match self {
            Self::Add(row) => {
                rows.push(row.clone());
                let extra = rows.len().saturating_sub(MOST_ROWS);
                rows.drain(..extra);
            }
            Self::Remove(row) => {
                if let Some(at) = rows.iter().rposition(|other| other == row) {
                    rows.remove(at);
                }
            }
            Self::Clear => rows.clear(),
        }
    }
}

#[derive(Debug)]
pub struct History {
    /// Without one, nothing outlives the window.
    path: Option<PathBuf>,
    rows: Vec<Row>,
    /// What could not be written yet.
    waiting: Vec<Change>,
}

/// Where the history is, by the rules for folders on a desktop (XDG Base Directory Specification 0.8).
#[must_use]
pub fn usual_path() -> Option<PathBuf> {
    let folder = |name: &str| {
        std::env::var_os(name).map(PathBuf::from).filter(|folder| folder.is_absolute())
    };
    let state = folder("XDG_STATE_HOME").or_else(|| Some(folder("HOME")?.join(".local/state")))?;
    Some(state.join("para-calc/history"))
}

impl History {
    /// What the file has. Lines that are no rows are left out, and so is a file that can't be read.
    #[must_use]
    pub fn open(path: Option<PathBuf>) -> Self {
        let rows = path.as_deref().and_then(|path| read(path).ok()).unwrap_or_default();
        Self { path, rows, waiting: Vec::new() }
    }

    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Makes a change, here and in the file.
    ///
    /// # Errors
    /// When the file could not be replaced. The change is made here all the same, and in the file with the next.
    pub fn change(&mut self, change: &Change) -> io::Result<()> {
        change.apply(&mut self.rows);
        let Some(path) = &self.path else { return Ok(()) };
        self.waiting.push(change.clone());
        // Older ones than there are rows have nothing left to say.
        let extra = self.waiting.len().saturating_sub(MOST_ROWS);
        self.waiting.drain(..extra);
        self.rows = replace(path, &self.waiting)?;
        self.waiting.clear();
        Ok(())
    }
}

fn read(path: &Path) -> io::Result<Vec<Row>> {
    let mut file = match OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let about = file.metadata()?;
    if !about.is_file() {
        return Err(io::Error::other("it is not a file"));
    }
    file.seek(SeekFrom::Start(about.len().saturating_sub(MOST_FILE)))?;
    let mut bytes = Vec::new();
    file.take(MOST_FILE).read_to_end(&mut bytes)?;
    let lines = bytes.split(|&byte| byte == b'\n').rev();
    let mut rows: Vec<Row> = lines.filter_map(Row::from_json).take(MOST_ROWS).collect();
    rows.reverse();
    Ok(rows)
}

/// Makes the changes in the file, and says what is in it then.
fn replace(path: &Path, changes: &[Change]) -> io::Result<Vec<Row>> {
    // The file itself, where the name is a link to one: the link stays.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let folder = path.parent().ok_or_else(|| io::Error::other("it is in no folder"))?;
    DirBuilder::new().recursive(true).mode(FOLDER_MODE).create(folder)?;
    let beside = |end: &str| {
        let mut name = path.clone().into_os_string();
        name.push(end);
        PathBuf::from(name)
    };
    // A file of its own, as the one it guards is another after each change. The lock ends with `_lock`.
    let _lock = lock(&beside(".lock"))?;
    let mut rows = read(&path)?;
    for change in changes {
        change.apply(&mut rows);
    }
    let mut text = String::new();
    for row in &rows {
        text.push_str(&row.to_json());
        text.push('\n');
    }
    let new = beside(".new");
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Ok(()) | Err(_) => {}
    }
    let written = write(&new, text.as_bytes()).and_then(|()| fs::rename(&new, &path));
    if let Err(error) = written {
        // What went wrong first is what is told.
        drop(fs::remove_file(&new));
        return Err(error);
    }
    Ok(rows)
}

fn lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).mode(FILE_MODE).custom_flags(O_NONBLOCK);
    let file = options.open(path)?;
    for _ in 0..TRIES {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => std::thread::sleep(BETWEEN_TRIES),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    Err(io::Error::other("another window holds it"))
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(FILE_MODE).open(path)?;
    file.write_all(bytes)?;
    // Before the rename, so that after a power cut the name is not that of an empty file.
    file.sync_all()
}
