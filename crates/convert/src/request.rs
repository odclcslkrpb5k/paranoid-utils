//! What is asked for: read from arguments or from JSON into the same jobs.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use para_json::{Kind as JsonKind, Object, Value};

use crate::fault::{Code, Fault};
use crate::options::{CHOICES, Kind, Settings};

/// A place to read from or write to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    File(PathBuf),
    /// Standard input or output: `-`.
    Standard,
}

impl Place {
    fn new(name: &OsStr) -> Self {
        if name == "-" { Self::Standard } else { Self::File(name.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub(crate) input: Place,
    pub(crate) output: Option<Place>,
    pub(crate) settings: Settings,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) jobs: Vec<Job>,
    /// How many files at once.
    pub(crate) at_once: Option<usize>,
}

/// What the arguments ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Help,
    Version,
    Formats,
    Schema,
    Convert(Request),
    /// No input was named, nor any option but `--json`.
    Nothing,
}

/// The most files at once: each is a process.
const MOST_AT_ONCE: u64 = 256;

/// The most files in one request: what each may cost in memory, times this, can be had.
const MOST_JOBS: usize = 100_000;
/// The longest path the system takes, in bytes (`PATH_MAX`). A longer one could not be opened.
const LONGEST_PATH: usize = 4096;

fn too_many() -> String {
    format!("there can be at most {MOST_JOBS} files in a request")
}

/// Reads the arguments, without the program's name. Whether `--json` is among them is told even if the
/// rest is wrong, as the error has to be told in JSON then.
pub(crate) fn from_arguments(
    arguments: impl IntoIterator<Item = OsString>,
) -> (bool, Result<Asked, Fault>) {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let is_option = |argument: &&OsString| *argument != "--";
    let is_json = arguments.iter().take_while(is_option).any(|argument| argument == "--json");
    (is_json, asked(arguments).map_err(|message| Fault::new(Code::Usage, message)))
}

fn asked(arguments: Vec<OsString>) -> Result<Asked, String> {
    let mut arguments = arguments.into_iter();
    let (mut inputs, mut output, mut at_once) = (Vec::new(), None, None);
    let mut settings = Settings::default();
    let mut is_bare = true;
    while let Some(argument) = arguments.next() {
        if argument.to_str().is_none() && argument.as_encoded_bytes().starts_with(b"-") {
            return Err(
                "an option is not UTF-8; a file whose name begins with - goes after --".into()
            );
        }
        let Some(text) = argument.to_str().filter(|text| text.len() > 1 && text.starts_with('-'))
        else {
            inputs.push(argument);
            continue;
        };
        let (name, joined) = match text.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(OsString::from(value))),
            _ => (text, None),
        };
        let mut value = || {
            let value = joined.clone().or_else(|| arguments.next());
            value.ok_or_else(|| format!("{name} needs a value"))
        };
        match name {
            "--" => {
                inputs.extend(arguments);
                break;
            }
            "-h" | "--help" => return Ok(Asked::Help),
            "-V" | "--version" => return Ok(Asked::Version),
            "--formats" => return Ok(Asked::Formats),
            "--schema" => return Ok(Asked::Schema),
            "--json" => continue,
            "-o" | "--output" => {
                if output.replace(Place::new(&value()?)).is_some() {
                    return Err("--output is there twice".to_owned());
                }
            }
            "--jobs" => {
                let text = value()?;
                let number = text.to_str().and_then(|text| text.parse().ok());
                at_once = Some(number.and_then(jobs_at_once).ok_or_else(wrong_at_once)?);
            }
            name => {
                let choice = CHOICES.iter().find(|choice| {
                    choice.long() == name || choice.short.is_some_and(|c| name == format!("-{c}"))
                });
                let choice =
                    choice.ok_or_else(|| format!("there is no option {name}; see --help"))?;
                let value = if choice.kind == Kind::Flag {
                    if joined.is_some() {
                        return Err(format!("{name} takes no value"));
                    }
                    Value::Bool(true)
                } else {
                    let value = value()?;
                    let text = value.to_str().ok_or_else(|| format!("{name} is not UTF-8"))?;
                    choice.value_of(text)
                };
                settings.set(choice, &value)?;
            }
        }
        is_bare = false;
    }
    if inputs.is_empty() {
        return if is_bare {
            Ok(Asked::Nothing)
        } else {
            Err("no input is named; - is standard input".to_owned())
        };
    }
    if inputs.len() > MOST_JOBS {
        return Err(too_many());
    }
    let job = |input: OsString| Job {
        input: Place::new(&input),
        output: output.clone(),
        settings: settings.clone(),
    };
    Ok(Asked::Convert(Request { jobs: inputs.into_iter().map(job).collect(), at_once }))
}

fn jobs_at_once(number: u64) -> Option<usize> {
    usize::try_from(number).ok().filter(|_| (1..=MOST_AT_ONCE).contains(&number))
}

fn wrong_at_once() -> String {
    format!("the number of files at once has to be from 1 to {MOST_AT_ONCE}")
}

/// Reads a request in JSON.
pub(crate) fn from_json(text: &[u8]) -> Result<Request, Fault> {
    let document = para_json::parse(text, para_json::Limits::default()).map_err(|error| {
        // A limit of ours is no fault of the JSON.
        let is_ours =
            matches!(error.kind, JsonKind::TooLong | JsonKind::TooDeep | JsonKind::TooMany);
        let code = if is_ours { Code::InvalidRequest } else { Code::InvalidJson };
        Fault {
            place: Some((error.line, error.column)),
            ..Fault::new(code, error.kind.to_string())
        }
    })?;
    request(&document).map_err(|message| Fault::new(Code::InvalidRequest, message))
}

fn request(document: &Value) -> Result<Request, String> {
    let Value::Object(object) = document else {
        return Err("a request is an object: one job, or {\"jobs\": [...]}".to_owned());
    };
    let Some(jobs) = object.get("jobs") else {
        return Ok(Request { jobs: vec![job(object, None, "the job")?], at_once: None });
    };
    let Value::Array(items) = jobs else { return Err("jobs has to be a list".to_owned()) };
    let (mut defaults, mut at_once) = (None, None);
    for (name, value) in object.iter() {
        match (name, value) {
            ("jobs", _) => {}
            ("defaults", Value::Object(own)) => defaults = Some(partial(own, None, "defaults")?),
            ("defaults", _) => return Err("defaults has to be an object".to_owned()),
            ("jobs_at_once", Value::Number(number)) => {
                let number = number.as_u64().and_then(jobs_at_once);
                at_once = Some(number.ok_or_else(wrong_at_once)?);
            }
            ("jobs_at_once", _) => return Err(wrong_at_once()),
            (other, _) => {
                return Err(format!(
                    "beside jobs there can be defaults and jobs_at_once, not {other:?}"
                ));
            }
        }
    }
    if defaults.as_ref().is_some_and(|defaults: &Partial| defaults.input.is_some()) {
        return Err("defaults cannot have an input".to_owned());
    }
    if items.is_empty() {
        return Err("jobs is empty".to_owned());
    }
    if items.len() > MOST_JOBS {
        return Err(too_many());
    }
    let jobs = items.iter().enumerate().map(|(number, item)| {
        let name = format!("jobs[{number}]");
        let Value::Object(own) = item else { return Err(format!("{name} has to be an object")) };
        job(own, defaults.as_ref(), &name)
    });
    Ok(Request { jobs: jobs.collect::<Result<_, _>>()?, at_once })
}

/// A job that may not yet have an input.
#[derive(Clone, Default)]
struct Partial {
    input: Option<Place>,
    output: Option<Place>,
    settings: Settings,
}

fn partial(object: &Object, defaults: Option<&Partial>, name: &str) -> Result<Partial, String> {
    let mut partial = defaults.cloned().unwrap_or_default();
    for (key, value) in object.iter() {
        let choice = CHOICES.iter().find(|choice| choice.name == key);
        match (key, value, choice) {
            (_, value, Some(choice)) => {
                partial.settings.set(choice, value).map_err(|why| format!("{name}: {why}"))?;
            }
            ("input" | "output", Value::String(path), None) if path.is_empty() => {
                return Err(format!("{name}: {key} is empty"));
            }
            ("input" | "output", Value::String(path), None) if path.len() > LONGEST_PATH => {
                return Err(format!("{name}: {key} is longer than any path"));
            }
            ("input", Value::String(path), None) => partial.input = Some(Place::new(path.as_ref())),
            ("output", Value::String(path), None) => {
                partial.output = Some(Place::new(path.as_ref()));
            }
            ("input" | "output", _, None) => {
                return Err(format!("{name}: {key} has to be a string"));
            }
            (other, _, None) => {
                return Err(format!("{name}: there is no option {other:?}; see --schema"));
            }
        }
    }
    // Standard input had the request, and standard output is to have the answer.
    for (place, what) in [(&partial.input, "input"), (&partial.output, "output")] {
        if *place == Some(Place::Standard) {
            return Err(format!("{name}: {what} cannot be - where the request is in JSON"));
        }
    }
    Ok(partial)
}

fn job(object: &Object, defaults: Option<&Partial>, name: &str) -> Result<Job, String> {
    let Partial { input, output, settings } = partial(object, defaults, name)?;
    let input = input.ok_or_else(|| format!("{name} has no input"))?;
    Ok(Job { input, output, settings })
}

/// JSON Schema of the request.
pub(crate) fn schema() -> Object {
    let options = || {
        let mut options = Object::new()
            .with("output", Object::new().with("type", "string").with("description", OUTPUT_HELP));
        for choice in &CHOICES {
            options.set(choice.name, choice.schema());
        }
        options
    };
    let object = |properties: Object, required: &str| {
        let object = Object::new()
            .with("type", "object")
            .with("properties", properties)
            .with("additionalProperties", false);
        if required.is_empty() { object } else { object.with("required", vec![required.into()]) }
    };
    let input = Object::new().with("type", "string").with("description", "the file to read");
    let job = object(options().with("input", input), "input");
    let jobs =
        Object::new().with("type", "array").with("minItems", 1_u32).with("items", job.clone());
    let at_once = Object::new()
        .with("type", "integer")
        .with("minimum", 1_u32)
        .with("maximum", MOST_AT_ONCE)
        .with("description", "files converted at once");
    let many = Object::new()
        .with("jobs", jobs)
        .with("defaults", object(options(), ""))
        .with("jobs_at_once", at_once);
    Object::new()
        .with("$schema", "https://json-schema.org/draft/2020-12/schema")
        .with("title", "para-convert request")
        .with("oneOf", vec![job.into(), object(many, "jobs").into()])
}

/// What an output may be.
pub(crate) const OUTPUT_HELP: &str =
    "file to write, or a folder (default: beside the input, with the extension of --to)";

#[cfg(test)]
mod tests {
    use super::{Asked, Code, Place, from_arguments, from_json};

    fn arguments(all: &[&str]) -> (bool, Result<Asked, String>) {
        let (is_json, asked) = from_arguments(all.iter().map(Into::into));
        (is_json, asked.map_err(|fault| fault.message))
    }

    #[test]
    fn arguments_and_json_ask_for_the_same() {
        let (_, asked) = arguments(&[
            "a.png",
            "-o",
            "out/",
            "-t",
            "pam",
            "--frame=2",
            "--background",
            "#010203",
            "-f",
            "--jobs",
            "3",
            "--",
            "-b.png",
        ]);
        let json = r##"{"jobs":[{"input":"a.png"},{"input":"-b.png"}],"jobs_at_once":3,
            "defaults":{"output":"out/","to":"pam","frame":2,"background":"#010203","force":true}}"##;
        assert_eq!(asked, Ok(Asked::Convert(from_json(json.as_bytes()).unwrap())));
    }

    #[test]
    fn a_job_overrides_the_defaults() {
        let json = r#"{"defaults":{"to":"pam","strict":true,"output":"x"},
            "jobs":[{"input":"a","to":"ppm","strict":false}]}"#;
        let request = from_json(json.as_bytes()).unwrap();
        let [job] = &request.jobs[..] else { panic!("{request:?}") };
        assert_eq!(job.settings.to_json().to_string(), r#"{"to":"pnm","strict":false}"#);
        assert_eq!(job.output, Some(Place::File("x".into())));
    }

    #[test]
    fn wrong_arguments_are_refused_and_still_say_whether_json_is_wanted() {
        for wrong in [
            &["--bogus"][..],
            &["a", "--frame"],
            &["a", "--frame", "x"],
            &["a", "--force=yes"],
            &["a", "-o", "b", "-o", "c"],
            &["a", "--jobs", "0"],
            &["a", "--jobs", "257"],
            &["--force"],
        ] {
            assert!(arguments(wrong).1.is_err(), "{wrong:?}");
            assert!(!arguments(wrong).0);
            assert!(arguments(&[wrong, &["--json"]].concat()).0);
        }
        assert_eq!(arguments(&["--json"]), (true, Ok(Asked::Nothing)));
        assert!(!arguments(&["--", "--json"]).0);
    }

    /// Small to send, and large if each job had its own copy of what all share.
    #[test]
    fn a_request_cannot_grow_without_bounds() {
        let many = |path: usize, jobs: usize| {
            let (path, jobs) = ("x".repeat(path), vec![r#"{"input":"a"}"#; jobs].join(","));
            from_json(format!(r#"{{"defaults":{{"output":"{path}"}},"jobs":[{jobs}]}}"#).as_bytes())
        };
        assert!(many(4096, 2).is_ok());
        assert_eq!(many(4097, 2).unwrap_err().code, Code::InvalidRequest);
        assert!(many(1, 100_000).is_ok());
        assert_eq!(many(1, 100_001).unwrap_err().code, Code::InvalidRequest);
    }

    #[test]
    fn a_request_is_read_strictly() {
        for (json, code) in [
            ("", Code::InvalidJson),
            ("{not json", Code::InvalidJson),
            ("[]", Code::InvalidRequest),
            ("{}", Code::InvalidRequest),
            (r#"{"input":1}"#, Code::InvalidRequest),
            (r#"{"input":""}"#, Code::InvalidRequest),
            (r#"{"input":"-"}"#, Code::InvalidRequest),
            (r#"{"input":"a","output":"-"}"#, Code::InvalidRequest),
            (r#"{"input":"a","qualty":1}"#, Code::InvalidRequest),
            (r#"{"jobs":[]}"#, Code::InvalidRequest),
            (r#"{"jobs":{}}"#, Code::InvalidRequest),
            (r#"{"jobs":["a"]}"#, Code::InvalidRequest),
            (r#"{"jobs":[{"input":"a"}],"input":"b"}"#, Code::InvalidRequest),
            (r#"{"jobs":[{"input":"a"}],"defaults":1}"#, Code::InvalidRequest),
            (r#"{"jobs":[{"input":"a"}],"defaults":{"input":"b"}}"#, Code::InvalidRequest),
            (r#"{"jobs":[{"input":"a"}],"jobs_at_once":0}"#, Code::InvalidRequest),
        ] {
            assert_eq!(from_json(json.as_bytes()).unwrap_err().code, code, "{json}");
        }
        let deep = "[".repeat(100);
        assert_eq!(from_json(deep.as_bytes()).unwrap_err().code, Code::InvalidRequest);
        assert_eq!(from_json(b"{not").unwrap_err().place, Some((1, 2)));
    }
}
