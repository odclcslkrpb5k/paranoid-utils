//! The history's file, and the thread that writes it.
#![expect(clippy::unwrap_used, reason = "helpers of tests, whose failure is the test's")]

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use para_calc::history::{Change, History, MOST_ROWS, Row};
use para_calc::worker::{News, Worker};

/// A folder of its own for each test, and its removal.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("para-calc-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("state/history")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn row(formula: &str, answer: &str) -> Row {
    Row { formula: formula.to_owned(), answer: answer.to_owned(), is_exact: true }
}

fn open(path: &Path) -> History {
    History::open(Some(path.to_owned()))
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn rows_outlive_the_window_and_are_nobody_elses_business() {
    let folder = Folder::new("rows");
    let file = folder.file();
    let mut history = open(&file);
    assert_eq!(history.rows(), []);
    let rows = [row("1+1", "2"), row("\"\\ π", "3"), row("1+1", "2")];
    for row in &rows {
        history.change(&Change::Add(row.clone())).unwrap();
    }
    assert_eq!(open(&file).rows(), rows);
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    // The newest of two that are the same.
    history.change(&Change::Remove(row("1+1", "2"))).unwrap();
    assert_eq!(open(&file).rows(), &rows[..2]);
    history.change(&Change::Clear).unwrap();
    assert_eq!((open(&file).rows(), fs::read(&file).unwrap()), (&[][..], Vec::new()));
}

#[test]
fn two_windows_keep_what_each_has_added() {
    let folder = Folder::new("windows");
    let (mut one, mut other) = (open(&folder.file()), open(&folder.file()));
    one.change(&Change::Add(row("1", "1"))).unwrap();
    other.change(&Change::Add(row("2", "2"))).unwrap();
    one.change(&Change::Add(row("3", "3"))).unwrap();
    assert_eq!(one.rows(), [row("1", "1"), row("2", "2"), row("3", "3")]);
}

#[test]
fn the_oldest_rows_go_first() {
    let folder = Folder::new("oldest");
    let file = folder.file();
    fs::create_dir(file.parent().unwrap()).unwrap();
    let line = |n: usize| format!("{{\"formula\":\"{n}\",\"answer\":\"{n}\",\"exact\":true}}\n");
    fs::write(&file, (0..MOST_ROWS + 5).map(line).collect::<String>()).unwrap();
    let mut history = open(&file);
    assert_eq!((history.rows().len(), &*history.rows()[0].formula), (MOST_ROWS, "5"));
    history.change(&Change::Add(row("new", "0"))).unwrap();
    assert_eq!((history.rows().len(), &*history.rows()[0].formula), (MOST_ROWS, "6"));
}

#[test]
fn a_damaged_file_gives_what_is_whole_in_it() {
    let folder = Folder::new("damaged");
    let file = folder.file();
    fs::create_dir(file.parent().unwrap()).unwrap();
    let good = "{\"formula\":\"1\",\"answer\":\"1\",\"exact\":true}\n";
    let long =
        format!("{{\"formula\":\"{}\",\"answer\":\"1\",\"exact\":true}}\n", "1".repeat(9000));
    let bad: [&[u8]; 7] = [
        b"\xff\xfe\n",
        b"{\"formula\":\"1\",\"answer\":1,\"exact\":true}\n",
        b"{\"formula\":\"1\",\"answer\":\"1\"}\n",
        b"{\"formula\":\"a\\u001bb\",\"answer\":\"1\",\"exact\":true}\n",
        b"[]\n\n",
        long.as_bytes(),
        b"{\"formula\":\"1\",\"answ",
    ];
    let mut bytes = good.as_bytes().to_vec();
    bytes.extend(bad.concat());
    fs::write(&file, &bytes).unwrap();
    assert_eq!(open(&file).rows(), [row("1", "1")]);
    // Of an endless one the end.
    let mut endless = vec![b'x'; 17 << 20];
    endless.extend([b"\n", good.as_bytes()].concat());
    fs::write(&file, &endless).unwrap();
    assert_eq!(open(&file).rows(), [row("1", "1")]);
}

#[test]
fn a_row_that_could_not_be_written_is_with_the_next() {
    let folder = Folder::new("later");
    let file = folder.file();
    let mut history = open(&file);
    history.change(&Change::Add(row("1", "1"))).unwrap();
    let blocked = file.with_file_name("history.new");
    fs::create_dir(&blocked).unwrap();
    assert!(history.change(&Change::Add(row("2", "2"))).is_err());
    fs::remove_dir(&blocked).unwrap();
    history.change(&Change::Add(row("3", "3"))).unwrap();
    let all = [row("1", "1"), row("2", "2"), row("3", "3")];
    assert_eq!((history.rows(), open(&file).rows()), (&all[..], &all[..]));
}

#[test]
fn a_pipe_in_the_place_of_a_file_keeps_nobody_waiting() {
    for name in ["history", "history.lock"] {
        let folder = Folder::new(&["pipe-", name].concat());
        let file = folder.file();
        fs::create_dir(file.parent().unwrap()).unwrap();
        let made = Command::new("mkfifo").arg(file.with_file_name(name)).status().unwrap();
        assert!(made.success());
        let (tell, heard) = channel();
        thread::spawn(move || tell.send(open(&file).change(&Change::Add(row("1", "1"))).is_err()));
        assert_eq!(heard.recv_timeout(PATIENCE), Ok(true), "{name}");
    }
}

#[test]
fn a_link_stays_a_link() {
    let folder = Folder::new("link");
    let (file, real) = (folder.file(), folder.0.join("real"));
    fs::create_dir(file.parent().unwrap()).unwrap();
    fs::write(&real, "").unwrap();
    symlink(&real, &file).unwrap();
    open(&file).change(&Change::Add(row("1", "1"))).unwrap();
    assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(open(&real).rows(), [row("1", "1")]);
}

#[test]
fn what_can_not_be_written_is_told_and_stays_in_the_window() {
    let folder = Folder::new("unwritten");
    fs::write(folder.0.join("state"), "a file where the folder should be").unwrap();
    let mut history = open(&folder.file());
    assert!(history.change(&Change::Add(row("1", "1"))).is_err());
    assert_eq!(history.rows(), [row("1", "1")]);
    // A folder in the place of the new file: what was there stays.
    let folder = Folder::new("half");
    let file = folder.file();
    open(&file).change(&Change::Add(row("1", "1"))).unwrap();
    fs::create_dir(file.with_file_name("history.new")).unwrap();
    assert!(open(&file).change(&Change::Clear).is_err());
    assert_eq!(open(&file).rows(), [row("1", "1")]);
}

/// Longer than any answer takes, on a machine that does much else.
const PATIENCE: Duration = Duration::from_secs(30);

fn start(path: Option<PathBuf>) -> (Worker, Receiver<News>) {
    let (tell, heard) = channel();
    let worker = Worker::start(History::open(path), move |news| drop(tell.send(news))).unwrap();
    assert!(matches!(heard.recv_timeout(PATIENCE).unwrap(), News::Rows(_)));
    (worker, heard)
}

/// What comes of one formula, by itself.
fn entered(heard: &Receiver<News>) -> Result<String, String> {
    loop {
        let news = heard.recv_timeout(PATIENCE).map_err(|error| error.to_string())?;
        if let News::Entered(_, result) = news {
            return result.map(|row| row.answer).map_err(|fault| fault.message);
        }
    }
}

#[test]
fn the_last_answer_is_there_after_a_restart() {
    let folder = Folder::new("restart");
    let (worker, heard) = start(Some(folder.file()));
    worker.enter("1/3".to_owned());
    worker.enter("ans * 3".to_owned());
    worker.enter("ans / 7".to_owned());
    assert_eq!(entered(&heard).unwrap(), "0.33333333333333333333");
    assert_eq!(entered(&heard).unwrap(), "1");
    drop((worker, entered(&heard)));
    // Till the thread has written the last of them, and is gone.
    while heard.recv_timeout(PATIENCE).is_ok() {}
    // The last row has `ans` in it, which is not known any more: its digits are.
    let (worker, heard) = start(Some(folder.file()));
    worker.enter("ans * 7".to_owned());
    assert_eq!(entered(&heard).unwrap(), "0.99999999999999999998");
    worker.enter("2/3".to_owned());
    assert!(entered(&heard).is_ok());
    drop(worker);
    while heard.recv_timeout(PATIENCE).is_ok() {}
    // This one can be worked out again.
    let (worker, heard) = start(Some(folder.file()));
    worker.enter("ans * 3".to_owned());
    assert_eq!(entered(&heard).unwrap(), "2");
    worker.change(Change::Clear);
    worker.enter("ans".to_owned());
    assert_eq!(entered(&heard).unwrap_err(), "there is no answer yet");
}

#[test]
fn only_the_newest_preview_is_answered_in_the_end() {
    let (worker, heard) = start(None);
    for number in 0..200 {
        worker.preview(number, "1000000!".to_owned());
    }
    worker.preview(200, "1+1".to_owned());
    let mut answered = Vec::new();
    loop {
        if let News::Preview(number, row) = heard.recv_timeout(PATIENCE).unwrap() {
            answered.push(number);
            if number == 200 {
                assert_eq!(row.unwrap().answer, "2");
                break;
            }
        }
    }
    // Each takes some tenths of a second when nobody stops it.
    assert!(answered.len() < 20, "{answered:?}");
}

#[test]
fn what_was_entered_is_done_whatever_is_typed_next_and_after_the_window_closes() {
    let folder = Folder::new("closed");
    let (worker, heard) = start(Some(folder.file()));
    worker.enter("1000000!".to_owned());
    worker.preview(1, "2".to_owned());
    worker.enter("3".to_owned());
    // As the end of the program does, which ends every thread.
    drop((worker, heard));
    let rows = open(&folder.file());
    let answers: Vec<&str> = rows.rows().iter().map(|row| &*row.answer).collect();
    assert_eq!(answers, ["8.2639316883312400624e5565708", "3"]);
}
