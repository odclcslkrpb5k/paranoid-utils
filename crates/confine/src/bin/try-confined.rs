//! Confines itself, then tries what its argument says. For the tests, and not shipped.

use std::error::Error;
use std::fs::File;
use std::hint::black_box;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::process::{Command, ExitCode};

use para_confine::{Limits, confine};

/// Room for the program itself and one allocation of [`LARGE`], and not for two.
const LIMITS: Limits = Limits { memory: 96 << 20, output: 1 << 20, seconds: 1, lasting: 3 };
/// See [`LIMITS`].
const LARGE: usize = 48 << 20;

/// What goes wrong with a call is not looked at: one that is not allowed never comes back.
fn attempt(what: &str, mut other: &File) -> Result<(), Box<dyn Error>> {
    match what {
        "what it may" => {
            let mut text = Vec::new();
            io::stdin().read_to_end(&mut text)?;
            let held = black_box(vec![1_u8; LARGE]);
            io::stdout().write_all(&text)?;
            io::stdout().flush()?;
            write!(io::stderr(), "{}", held.len())?;
        }
        "too much memory" => {
            let held = black_box(vec![1_u8; LARGE]);
            let mut more: Vec<u8> = Vec::new();
            let is_refused = more.try_reserve_exact(black_box(LARGE)).is_err();
            write!(io::stderr(), "{} {is_refused}", held.len())?;
        }
        "a panic" => {
            #[expect(clippy::indexing_slicing, reason = "it is to panic")]
            let caught = std::panic::catch_unwind(|| [0_u8; 1][black_box(1)]);
            write!(io::stderr(), "{}", caught.is_err())?;
        }
        "write too much" => io::stdout().write_all(&vec![0; 2 << 20])?,
        "wait for ever" => drop(io::stdin().read_to_end(&mut Vec::new())),
        "run for ever" => loop {
            std::hint::spin_loop();
        },
        "open a file" => drop(File::open("/dev/null")),
        "remove a file" => drop(std::fs::remove_file("/nonexistent")),
        "read another file" => drop(other.read(&mut [0])),
        "write another file" => drop(other.write(&[0])),
        "run a program" => drop(Command::new("/bin/true").status()),
        "connect" => drop(std::net::TcpStream::connect(("127.0.0.1", 9))),
        "start a thread" => drop(std::thread::Builder::new().spawn(|| ())),
        _ => return Err("nothing to try".into()),
    }
    Ok(())
}

fn run() -> Result<(), Box<dyn Error>> {
    let what = std::env::args().nth(1).unwrap_or_default();
    let other = File::options().read(true).write(true).open("/dev/null")?;
    // Something that it may talk on: what is its standard error, by another number.
    let mut talk = File::from(io::stderr().as_fd().try_clone_to_owned()?);
    confine(LIMITS, Some(talk.as_fd()))?;
    if what == "talk" {
        let mut heard = [0; 5];
        talk.write_all(b"hello")?;
        talk.read_exact(&mut heard)?;
        io::stdout().write_all(&heard)?;
        io::stdout().flush()?;
    } else {
        attempt(&what, &other)?;
    }
    std::mem::forget(talk);
    // Closing it is not allowed, and is left to the system.
    std::mem::forget(other);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            drop(write!(io::stderr(), "{error}"));
            ExitCode::FAILURE
        }
    }
}
