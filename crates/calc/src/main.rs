//! A calculator in a window.

use std::io::{self, Write as _};
use std::process::ExitCode;

use para_calc::history::{History, usual_path};
use para_calc::window::{Calculator, Message};
use para_calc::worker::Worker;
use paranoid_ui::{Options, RunError, UiError, run};

const HELP: &str = "\
para-calc: a calculator in a window

Usage:
  para-calc

Type a formula, and Enter puts it into the history with its answer. A double click there puts either into the line.

  sin(30)          angles are in degrees; sin(pi/6 rad) for radians
  200 + 10%        220
  7 mod 3          what is left over
  ans              the last answer, with nothing rounded off
  \u{2248}                this answer is rounded; all others are exact

Functions: sqrt cbrt abs round floor ceil min max ln log log2 exp sin cos tan asin acos atan

  -h, --help       this
  -V, --version    the version
";

/// Wrong arguments, as in para-convert.
const USAGE: u8 = 2;

fn window() -> Result<(), RunError> {
    let mut no_thread = None;
    let result = run(Options::new("para-calc"), |program| {
        let proxy = program.proxy();
        let history = History::open(usual_path());
        let worker = Worker::start(history, move |news| {
            // Nobody to tell: the window is gone, and the thread ends with it.
            drop(proxy.send(Message::News(news)));
        });
        match worker {
            Ok(worker) => Calculator::open(program, worker),
            Err(error) => {
                no_thread = Some(error);
                Err(UiError::Gone)
            }
        }
    });
    no_thread.map_or(result, |error| Err(RunError::Wake(error)))
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let first = arguments.next();
    let said = match first.as_ref().map(|argument| argument.to_str().unwrap_or_default()) {
        None => {
            return match window() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    drop(writeln!(io::stderr(), "para-calc: {error}"));
                    ExitCode::FAILURE
                }
            };
        }
        Some("-h" | "--help") if arguments.next().is_none() => HELP.to_owned(),
        Some("-V" | "--version") if arguments.next().is_none() => {
            format!("para-calc {}\n", option_env!("PARA_BUILD").unwrap_or("unreleased"))
        }
        Some(_) => {
            drop(writeln!(io::stderr(), "para-calc takes no such arguments: see para-calc --help"));
            return ExitCode::from(USAGE);
        }
    };
    match io::stdout().write_all(said.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
