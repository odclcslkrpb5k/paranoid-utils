//! `para-convert`: converts pictures from one format to another, for people and for programs.
//!
//! It is a library only so that what fuzzes it can call it: [`exercise`].
//!
//! It runs as two processes. This one reads the request, opens files and answers ([`parent`]); for each
//! file it starts itself again, confined, and that one reads what is in the file ([`child`]).

mod animate;
mod child;
mod colours;
mod decode;
mod encode;
pub mod exercise;
mod fault;
mod film;
mod fonts;
mod format;
mod gzip;
mod layers;
mod notes;
mod options;
mod parent;
mod picture;
mod request;
mod talk;
mod tiff;
mod track;

use std::io::{self, IsTerminal, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use para_json::{Object, Value};

use crate::child::{Report, WARNINGS};
use crate::fault::{Code, Fault};
use crate::format::{FORMATS, Facts};
use crate::options::CHOICES;
use crate::parent::{Planned, convert_all, plan, shown};
use crate::request::{Asked, OUTPUT_HELP, Place, Request, from_arguments, from_json, schema};

/// The commit this was built from, as tools/release says it.
const BUILD: &str = match option_env!("PARA_BUILD") {
    Some(build) => build,
    None => "unreleased",
};
/// Some file was not converted.
const FAILED: u8 = 1;
/// The request was wrong, and nothing was touched.
const WRONG: u8 = 2;

/// The whole program.
#[must_use = "it is how the program ends"]
pub fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).peekable();
    if arguments.next_if(|first| first == child::ROLE).is_some() {
        let (settings, hint) = (arguments.next(), arguments.next());
        return child::run(settings.as_ref(), hint.as_ref());
    }
    let is_piped = !io::stdin().is_terminal();
    let (is_json, asked) = from_arguments(arguments);
    // A fault of ours must not leave a program without its answer. Nothing was printed yet where one
    // could be, as the answer is the last thing that is done.
    let work = AssertUnwindSafe(|| respond(asked, is_json, is_piped));
    catch_unwind(work).unwrap_or_else(|_panic| {
        let fault = Fault::new(Code::ConverterCrashed, "para-convert has a fault, and stopped");
        end(&fault, is_json || is_piped, FAILED)
    })
}

fn respond(asked: Result<Asked, Fault>, is_json: bool, is_piped: bool) -> ExitCode {
    match asked {
        Ok(Asked::Help) => print(&help()),
        Ok(Asked::Version) => print(&format!("para-convert {BUILD}\n")),
        Ok(Asked::Formats) => print(&formats(is_json)),
        Ok(Asked::Schema) => print(&format!("{}\n", schemas())),
        Ok(Asked::Convert(request)) => run(request, is_json),
        Ok(Asked::Nothing) if is_piped => match sent() {
            Ok(request) => run(request, true),
            Err(fault) => refuse(&fault, true),
        },
        Ok(Asked::Nothing) => refuse(&Fault::new(Code::Usage, "no input; see --help"), is_json),
        // When in doubt, JSON.
        Err(fault) => refuse(&fault, is_json || is_piped),
    }
}

/// Writes all of it to standard output, and says whether that went well.
fn is_printed(text: &str) -> bool {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_ok()
}

fn print(text: &str) -> ExitCode {
    if is_printed(text) { ExitCode::SUCCESS } else { ExitCode::from(FAILED) }
}

/// A line for people. If standard error is gone, the exit status still says how it went.
fn tell(line: &str) {
    drop(writeln!(io::stderr(), "{}", printable(line)));
}

/// Without what a terminal would obey: names of files may hold it.
fn printable(line: &str) -> String {
    line.chars().map(|c| if c.is_control() { char::REPLACEMENT_CHARACTER } else { c }).collect()
}

/// The request on standard input.
fn sent() -> Result<Request, Fault> {
    let most = para_json::Limits::default().bytes;
    let most = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
    let mut text = Vec::new();
    io::stdin()
        .lock()
        .take(most)
        .read_to_end(&mut text)
        .map_err(|error| Fault::new(Code::InvalidJson, format!("standard input: {error}")))?;
    from_json(&text)
}

fn refuse(fault: &Fault, is_json: bool) -> ExitCode {
    end(fault, is_json, WRONG)
}

/// Tells why nothing was done. If nobody reads it, the status still says so.
fn end(fault: &Fault, is_json: bool, status: u8) -> ExitCode {
    if is_json {
        is_printed(&format!("{}\n", answer(false, Some(fault), Vec::new())));
    } else {
        tell(&format!("para-convert: {}", fault.message));
    }
    ExitCode::from(status)
}

fn answer(is_ok: bool, fault: Option<&Fault>, results: Vec<Value>) -> Object {
    Object::new()
        .with("ok", is_ok)
        .with("error", fault.map(Fault::to_json))
        .with("results", results)
}

fn run(request: Request, is_json: bool) -> ExitCode {
    let at_once = request.at_once;
    let jobs = match plan(request) {
        Ok(jobs) => jobs,
        Err(fault) => return refuse(&fault, is_json),
    };
    if jobs.iter().any(|job| job.output == Place::Standard) {
        if is_json {
            let message = "the output cannot be standard output where the answer is JSON";
            return refuse(&Fault::new(Code::InvalidRequest, message), true);
        }
        if io::stdout().is_terminal() {
            return refuse(
                &Fault::new(Code::Usage, "a picture is not written to a terminal"),
                false,
            );
        }
    }
    let mut results = vec![Value::Null; jobs.len()];
    let mut is_ok = true;
    convert_all(&jobs, at_once, |number, report| {
        is_ok &= report.fault.is_none();
        let Some(job) = jobs.get(number) else { return };
        if !is_json {
            line(job, &report);
        } else if let Some(result) = results.get_mut(number) {
            *result = told(job, &report).into();
        }
    });
    let is_told = !is_json || is_printed(&format!("{}\n", answer(is_ok, None, results)));
    if is_ok && is_told { ExitCode::SUCCESS } else { ExitCode::from(FAILED) }
}

/// JSON Schemas of what is asked and what is answered.
fn schemas() -> Object {
    let kind = |name: &str| Object::new().with("type", name);
    let either = |name: &str| Object::new().with("type", vec![name.into(), "null".into()]);
    let one_of = |names: Vec<Value>| kind("string").with("enum", names);
    let object = |properties: Object, required: &[&str]| {
        let required: Vec<Value> = required.iter().map(|name| (*name).into()).collect();
        kind("object").with("properties", properties).with("required", required)
    };
    let errors = Code::ALL.iter().map(|code| code.name().into()).collect();
    let error = Object::new()
        .with("code", one_of(errors))
        .with("message", kind("string"))
        .with("line", kind("integer"))
        .with("column", kind("integer"));
    let error = object(error, &["code", "message"]);
    let error = Object::new().with("oneOf", vec![error.into(), kind("null").into()]);
    let warnings = WARNINGS.iter().map(|(code, _)| (*code).into()).collect();
    let warning = Object::new().with("code", one_of(warnings)).with("message", kind("string"));
    let warnings = kind("array").with("items", object(warning, &["code", "message"]));
    let result = Object::new()
        .with("ok", kind("boolean"))
        .with("input", kind("string"))
        .with("output", kind("string"))
        .with("to", kind("string"))
        .with("input_lossy", kind("boolean"))
        .with("output_lossy", kind("boolean"))
        .with("from", either("string"))
        .with("width", either("integer"))
        .with("height", either("integer"))
        .with("frames", either("integer"))
        .with("bytes_in", kind("integer"))
        .with("bytes_out", kind("integer"))
        .with("warnings", warnings)
        .with("error", error.clone());
    let all = ["ok", "input", "output", "to", "from", "width", "height", "frames"];
    let result =
        object(result, &[&all[..], &["bytes_in", "bytes_out", "warnings", "error"]].concat());
    let answer = Object::new()
        .with("ok", kind("boolean"))
        .with("error", error)
        .with("results", kind("array").with("items", result));
    Object::new()
        .with("request", schema())
        .with("answer", object(answer, &["ok", "error", "results"]))
}

/// What became of one file, for a program.
fn told(job: &Planned, report: &Report) -> Object {
    let mut object = Object::new()
        .with("ok", report.fault.is_none())
        .with("input", shown(&job.input))
        .with("output", shown(&job.output))
        .with("to", job.settings.to.map(format::Format::name));
    for (place, name) in [(&job.input, "input_lossy"), (&job.output, "output_lossy")] {
        if matches!(place, Place::File(path) if path.to_str().is_none()) {
            object.set(name, true);
        }
    }
    for (name, value) in report.to_json().iter() {
        object.set(name, value.clone());
    }
    object
}

/// What became of one file, for a person.
fn line(job: &Planned, report: &Report) {
    let (input, output) = (shown(&job.input), shown(&job.output));
    if let Some(fault) = &report.fault {
        // Some faults name the file already.
        let is_named = fault.message.contains(input.as_str());
        let input = if is_named { String::new() } else { format!("{input}: ") };
        tell(&format!("para-convert: {input}{}", fault.message));
        return;
    }
    let (width, height) = report.size.unwrap_or_default();
    let arrow = if job.settings.dry_run == Some(true) { "would be" } else { "->" };
    let frames = match report.frames {
        Some(frames @ 2..) => format!(", {frames} frames"),
        _ => String::new(),
    };
    tell(&format!("{input} {arrow} {output} ({width}x{height}{frames})"));
    for (_, message) in &report.warnings {
        tell(&format!("  warning: {message}"));
    }
}

fn help() -> String {
    let mut text = format!(
        "para-convert: converts pictures from one format to another

Usage:
  para-convert INPUT... [-o OUTPUT] [-t FORMAT] [options]
  para-convert < request.json

INPUT is a file, or - for standard input. With no INPUT, a request in JSON is read from standard
input, and the answer is always JSON.

  -o, --output PATH          {OUTPUT_HELP}; - is standard output
"
    );
    for choice in &CHOICES {
        text.push_str(&choice.line());
        text.push('\n');
    }
    text.push_str(
        "      --jobs N               files converted at once (default: one for each processor)
      --json                 answer in JSON, on standard output
      --formats              the formats that are read and written
      --schema               JSON Schemas of a request and of an answer
  -h, --help                 this
  -V, --version              the version

Exit status: 0 if all were converted, 1 if some were not, 2 if the request was wrong and nothing was
touched.
",
    );
    text
}

fn formats(is_json: bool) -> String {
    if is_json {
        let list = |wanted: fn(&Facts) -> bool| {
            let names = FORMATS.iter().filter(|facts| wanted(facts)).map(|facts| {
                let extensions = facts.extensions.iter().map(|own| Value::from(*own));
                let extensions: Vec<Value> = extensions.collect();
                Object::new().with("name", facts.name).with("extensions", extensions).into()
            });
            names.collect::<Vec<Value>>()
        };
        let warnings = WARNINGS.iter().map(|(code, message)| {
            Object::new().with("code", *code).with("message", *message).into()
        });
        let errors = Code::ALL.iter().map(|code| Value::from(code.name()));
        let object = Object::new()
            .with("read", list(|_| true))
            .with("written", list(|facts| facts.is_written))
            .with("warnings", warnings.collect::<Vec<Value>>())
            .with("errors", errors.collect::<Vec<Value>>());
        return format!("{object}\n");
    }
    let lines = FORMATS.iter().map(|facts| {
        let is_written = if facts.is_written { "yes" } else { "" };
        let extensions = facts.extensions.join(" ");
        format!("{:<7} {is_written:<8} {extensions}\n", facts.name)
    });
    std::iter::once("format  written  extensions\n".to_owned()).chain(lines).collect()
}

#[cfg(test)]
mod tests {
    use super::{CHOICES, help, schemas};

    #[test]
    fn every_option_is_in_the_help_and_in_the_schema() {
        let (help, schemas) = (help(), schemas().to_string());
        for choice in &CHOICES {
            assert!(help.contains(&choice.line()), "{}", choice.name);
            assert!(schemas.contains(&format!("\"{}\":", choice.name)), "{}", choice.name);
        }
    }
}
