//! para-convert from outside: what it writes, what it answers, and how it ends.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "helpers of tests, whose failure is the test's"
)]

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use para_json::{Limits, Object, Value, parse};
use proptest::collection::vec;
use proptest::prelude::*;

/// Two pixels, red and grey, as anybody can write them by hand.
const PPM: &[u8] = b"P3\n2 1\n255\n255 0 0  7 7 7\n";
/// What becomes of them.
const PAM: &[u8] =
    b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\n\xff\0\0\x07\x07\x07";
/// An animation of two pictures of one pixel: black, then white.
const GIF: &[u8] = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff\
    \x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\
    \x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x4c\x01\0\x3b";

/// A folder of a test's own, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("para-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn with(self, name: &str, data: &[u8]) -> Self {
        fs::write(self.0.join(name), data).unwrap();
        self
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.join(name)).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let names = fs::read_dir(&self.0).unwrap();
        let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
        let mut names: Vec<String> = names.map(|entry| name(entry.unwrap())).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn run(folder: &Path, arguments: &[&str], input: &[u8]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_para-convert"))
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It need not read what it was sent.
    drop(process.stdin.take().unwrap().write_all(input));
    process.wait_with_output().unwrap()
}

/// The answer to a request in JSON, and the exit status.
fn ask(folder: &Folder, request: &str) -> (Object, i32) {
    answer(&run(&folder.0, &[], request.as_bytes()))
}

fn answer(output: &Output) -> (Object, i32) {
    assert_eq!(output.stderr, b"", "nothing is said beside the answer");
    let Value::Object(answer) = parse(&output.stdout, Limits::default()).unwrap() else {
        panic!("{output:?}")
    };
    let names: Vec<&str> = answer.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["ok", "error", "results"]);
    (answer, output.status.code().unwrap())
}

/// The results' error codes, or `ok` and the warnings' codes.
fn codes(answer: &Object) -> Vec<String> {
    let text = |object: &Object, name: &str| match object.get(name) {
        Some(Value::String(text)) => text.clone(),
        other => panic!("{other:?}"),
    };
    let Some(Value::Array(results)) = answer.get("results") else { panic!("{answer}") };
    let code = |result: &Value| {
        let Value::Object(result) = result else { panic!("{answer}") };
        if let Some(Value::Object(error)) = result.get("error") {
            return text(error, "code");
        }
        let Some(Value::Array(warnings)) = result.get("warnings") else { panic!("{answer}") };
        let warnings = warnings.iter().map(|warning| {
            let Value::Object(warning) = warning else { panic!("{answer}") };
            text(warning, "code")
        });
        std::iter::once("ok".to_owned()).chain(warnings).collect::<Vec<_>>().join(" ")
    };
    results.iter().map(code).collect()
}

fn refusal(answer: &Object) -> String {
    let Some(Value::Object(error)) = answer.get("error") else { panic!("{answer}") };
    error.get("code").unwrap().to_string()
}

#[test]
fn a_file_is_converted_for_a_person() {
    let folder = Folder::new().with("a.ppm", PPM);
    let output = run(&folder.0, &["a.ppm", "-o", "b.pam"], b"");
    assert_eq!((output.status.code(), output.stdout.as_slice()), (Some(0), &b""[..]));
    assert_eq!(output.stderr, b"a.ppm -> b.pam (2x1)\n");
    assert_eq!(folder.read("b.pam"), PAM);
    assert_eq!(folder.names(), ["a.ppm", "b.pam"]);
}

#[test]
fn a_file_is_converted_for_a_program() {
    let folder = Folder::new().with("a.ppm", PPM);
    let (answer, status) = ask(&folder, r#"{"input":"a.ppm","output":"b.pam"}"#);
    let wanted = format!(
        "{}{}",
        r#"{"ok":true,"error":null,"results":[{"ok":true,"input":"a.ppm","output":"b.pam","to":"pam","#,
        r#""from":"pnm","width":2,"height":1,"bytes_in":26,"bytes_out":65,"warnings":[],"error":null}]}"#
    );
    assert_eq!((answer.to_string(), status), (wanted, 0));
    assert_eq!(folder.read("b.pam"), PAM);
}

#[test]
fn a_picture_goes_through_a_pipe() {
    let folder = Folder::new();
    let output = run(&folder.0, &["-", "-t", "pam", "-o", "-"], PPM);
    assert_eq!((output.status.code(), output.stdout.as_slice()), (Some(0), PAM));
    let output = run(&folder.0, &["-", "-t", "pam", "-o", "-"], b"nonsense");
    assert_eq!((output.status.code(), output.stdout.as_slice()), (Some(1), &b""[..]));
}

#[test]
fn files_go_into_a_folder_or_beside_themselves() {
    let folder = Folder::new().with("a.ppm", PPM).with("b.x.ppm", PPM);
    fs::create_dir(folder.0.join("out")).unwrap();
    assert!(run(&folder.0, &["a.ppm", "b.x.ppm", "-t", "pam", "-o", "out"], b"").status.success());
    assert_eq!((folder.read("out/a.pam"), folder.read("out/b.x.pam")), (PAM.into(), PAM.into()));
    assert!(run(&folder.0, &["a.ppm", "-t", "pam"], b"").status.success());
    assert_eq!(folder.read("a.pam"), PAM);
}

#[test]
fn what_exists_is_replaced_only_by_force() {
    let folder = Folder::new().with("a.ppm", PPM).with("b.pam", b"old");
    let request = r#"{"input":"a.ppm","output":"b.pam"}"#;
    assert_eq!(codes(&ask(&folder, request).0), ["output_exists"]);
    assert_eq!(folder.read("b.pam"), b"old");
    let (answer, status) = ask(&folder, r#"{"input":"a.ppm","output":"b.pam","force":true}"#);
    assert_eq!((codes(&answer), status), (vec!["ok".to_owned()], 0));
    assert_eq!(folder.read("b.pam"), PAM);
    // Onto itself, and through a link, which stays one.
    std::os::unix::fs::symlink("b.pam", folder.0.join("link.pam")).unwrap();
    assert!(run(&folder.0, &["b.pam", "-o", "link.pam", "-f"], b"").status.success());
    assert!(fs::symlink_metadata(folder.0.join("link.pam")).unwrap().is_symlink());
    assert_eq!(folder.read("b.pam"), PAM);
    assert_eq!(folder.names(), ["a.ppm", "b.pam", "link.pam"]);
}

#[test]
fn a_dry_run_writes_nothing() {
    let folder = Folder::new().with("a.ppm", PPM).with("bad", b"bad");
    let (answer, status) = ask(
        &folder,
        r#"{"defaults":{"to":"pam","dry_run":true},"jobs":[{"input":"a.ppm"},{"input":"bad"}]}"#,
    );
    assert_eq!((codes(&answer), status), (vec!["ok".into(), "unknown_input".into()], 1));
    assert_eq!(folder.names(), ["a.ppm", "bad"]);
}

#[test]
fn one_bad_file_does_not_stop_the_others_and_order_is_kept() {
    let mut folder = Folder::new().with("bad", b"\x89PNG\r\n\x1a\nnonsense");
    let mut jobs = Vec::new();
    for number in 0..40 {
        folder = folder.with(&format!("{number}.ppm"), PPM);
        let input = if number == 7 { "bad".to_owned() } else { format!("{number}.ppm") };
        jobs.push(format!(r#"{{"input":"{input}","output":"{number}.pam"}}"#));
    }
    let (answer, status) = ask(&folder, &format!(r#"{{"jobs":[{}]}}"#, jobs.join(",")));
    assert_eq!(status, 1);
    let codes = codes(&answer);
    assert_eq!(codes.len(), 40);
    for (number, code) in codes.iter().enumerate() {
        assert_eq!(code == "ok", number != 7, "{number}: {code}");
    }
    // No trace is left of the one that failed.
    assert_eq!(folder.names().len(), 41 + 39);
}

#[test]
fn a_still_format_takes_the_first_picture_and_says_so() {
    let folder = Folder::new().with("a.gif", GIF);
    let take = |more: &str| {
        let request = format!(r#"{{"input":"a.gif","output":"a.ppm","force":true{more}}}"#);
        (
            codes(&ask(&folder, &request).0),
            folder.0.join("a.ppm").exists().then(|| folder.read("a.ppm")),
        )
    };
    let (black, white) = (b"P6\n1 1\n255\n\0\0\0".to_vec(), b"P6\n1 1\n255\n\xff\xff\xff".to_vec());
    assert_eq!(take(r#","strict":true"#), (vec!["loss".into()], None));
    assert_eq!(take(""), (vec!["ok frames_dropped".into()], Some(black.clone())));
    assert_eq!(take(r#","frame":1,"strict":true"#), (vec!["ok".into()], Some(black)));
    assert_eq!(take(r#","frame":2"#), (vec!["ok".into()], Some(white)));
    assert_eq!(take(r#","frame":3"#).0, ["no_such_frame"]);
}

#[test]
fn transparency_is_kept_or_put_on_a_colour() {
    let pam =
        b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\x01\x02\x03\0";
    let folder = Folder::new().with("a.pam", pam);
    let request = r##"{"jobs":[{"input":"a.pam","output":"b.pam"},{"input":"a.pam","output":"b.ppm"},
        {"input":"a.pam","output":"c.ppm","background":"#0a0b0c"}]}"##;
    assert_eq!(codes(&ask(&folder, request).0), ["ok", "ok alpha_flattened", "ok alpha_flattened"]);
    assert_eq!(folder.read("b.pam"), pam);
    assert_eq!(folder.read("b.ppm"), b"P6\n1 1\n255\n\xff\xff\xff");
    assert_eq!(folder.read("c.ppm"), b"P6\n1 1\n255\n\x0a\x0b\x0c");
}

#[test]
fn a_damaged_file_is_converted_only_if_that_was_asked_for() {
    let folder = Folder::new().with("a.ppm", b"P6\n1 2\n255\n\x01\x02\x03");
    let jobs = r#"{"jobs":[{"input":"a.ppm","output":"b.pam"},
        {"input":"a.ppm","output":"c.pam","allow_damaged":true}]}"#;
    assert_eq!(codes(&ask(&folder, jobs).0), ["damaged", "ok"]);
    assert_eq!(folder.names(), ["a.ppm", "c.pam"]);
    assert!(folder.read("c.pam").windows(3).any(|own| own == [1, 2, 3]));
}

#[test]
fn a_limit_on_pixels_holds_at_its_edge() {
    let folder = Folder::new().with("a.ppm", PPM);
    let jobs = r#"{"defaults":{"dry_run":true,"to":"pam"},"jobs":[{"input":"a.ppm","max_pixels":2},
        {"input":"a.ppm","output":"b","max_pixels":1}]}"#;
    assert_eq!(codes(&ask(&folder, jobs).0), ["ok", "too_large"]);
}

#[test]
fn what_is_no_regular_file_is_not_waited_for() {
    let folder = Folder::new();
    let made = Command::new("mkfifo").arg(folder.0.join("pipe")).status().unwrap();
    assert!(made.success());
    let jobs =
        r#"{"defaults":{"to":"pam"},"jobs":[{"input":"pipe"},{"input":"."},{"input":"none"}]}"#;
    let (answer, status) = ask(&folder, jobs);
    // "." has no name to give to what would be written.
    assert_eq!((refusal(&answer), status), (r#""invalid_request""#.into(), 2));
    let jobs = r#"{"defaults":{"to":"pam"},"jobs":[{"input":"pipe"},{"input":"none"}]}"#;
    assert_eq!(codes(&ask(&folder, jobs).0), ["input_unreadable", "input_unreadable"]);
}

#[test]
fn a_request_that_makes_no_sense_touches_nothing() {
    let folder = Folder::new().with("a.ppm", PPM);
    for wrong in [
        r#"{"jobs":[{"input":"a.ppm","output":"b.pam"},{"input":"a.ppm","output":"b.pam"}]}"#,
        r#"{"jobs":[{"input":"a.ppm","output":"b.pam"},{"input":"a.ppm"}]}"#,
        r#"{"jobs":[{"input":"a.ppm","output":"b.pam"},{"input":"a.ppm","output":"c.heic"}]}"#,
        r#"{"jobs":[{"input":"a.ppm","output":"b.pam"},{"input":"a.ppm","output":"c.nonsense"}]}"#,
    ] {
        let (answer, status) = ask(&folder, wrong);
        assert_eq!((refusal(&answer), status), (r#""invalid_request""#.into(), 2), "{wrong}");
        assert_eq!(folder.names(), ["a.ppm"]);
    }
    let output = run(&folder.0, &["a.ppm", "-t", "pam", "-o", "-", "--json"], b"");
    assert_eq!(
        (refusal(&answer(&output).0), output.status.code()),
        (r#""invalid_request""#.into(), Some(2))
    );
}

#[test]
fn a_wrong_argument_is_answered_in_json_where_nobody_sits_at_a_terminal() {
    let folder = Folder::new();
    let output = run(&folder.0, &["--bogus"], b"");
    assert_eq!((refusal(&answer(&output).0), output.status.code()), (r#""usage""#.into(), Some(2)));
}

#[test]
fn a_name_that_is_not_utf8_is_told_as_well_as_json_can() {
    let folder = Folder::new();
    let name = OsStr::from_bytes(b"\xff\n.ppm");
    fs::write(folder.0.join(name), PPM).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_para-convert"))
        .current_dir(&folder.0)
        .args([name, "-o".as_ref(), "b.pam".as_ref(), "--json".as_ref()])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains(r#""input":"�\n.ppm","output":"b.pam","to":"pam","input_lossy":true"#),
        "{text}"
    );
    assert_eq!(folder.read("b.pam"), PAM);
}

#[test]
fn a_name_cannot_command_a_terminal() {
    let folder = Folder::new().with("\u{1b}[2J\u{9b}.ppm", PPM);
    let output = run(&folder.0, &["\u{1b}[2J\u{9b}.ppm", "-o", "b.pam"], b"");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "�[2J�.ppm -> b.pam (2x1)\n");
}

/// How many filters of system calls a process has, as the system says. A container may give it some.
fn filters(process: &str) -> u32 {
    let status = fs::read_to_string(format!("/proc/{process}/status")).unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("Seccomp_filters:"));
    line.unwrap().trim().parse().unwrap()
}

/// The child as the parent starts it, whose input has not come yet.
#[test]
fn the_child_is_confined_before_it_reads() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_para-convert"))
        .args(["--confined-child", r#"{"to":"pam"}"#])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let own = filters("self");
    let is_confined = (0..1000).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(5));
        filters(&child.id().to_string()) > own
    });
    child.stdin.take().unwrap().write_all(PPM).unwrap();
    assert_eq!(child.wait_with_output().unwrap().stdout, PAM);
    assert!(is_confined);
}

/// Has Python read each text, by itself, and wants an object from every one.
fn python_reads(texts: &[Vec<u8>]) {
    const SCRIPT: &str = "import json, sys
for line in sys.stdin:
    assert type(json.loads(bytes.fromhex(line).decode('utf-8'))) is dict
print('all')";
    let hexadecimal =
        |text: &Vec<u8>| text.iter().fold(String::new(), |all, byte| all + &format!("{byte:02x}"));
    let lines: Vec<String> = texts.iter().map(hexadecimal).collect();
    let mut python = Command::new("python3")
        .args(["-I", "-c", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    python.stdin.take().unwrap().write_all(lines.join("\n").as_bytes()).unwrap();
    assert_eq!(python.wait_with_output().unwrap().stdout, b"all\n");
}

#[test]
fn what_it_says_of_itself_is_json_and_names_every_option() {
    let folder = Folder::new();
    let say = |arguments: &[&str]| {
        let output = run(&folder.0, arguments, b"");
        assert_eq!(output.status.code(), Some(0), "{arguments:?}");
        output.stdout
    };
    let (schema, formats) = (say(&["--schema"]), say(&["--formats", "--json"]));
    python_reads(&[schema.clone(), formats]);
    let (schema, help) =
        (String::from_utf8(schema).unwrap(), String::from_utf8(say(&["--help"])).unwrap());
    for name in [
        "to",
        "from",
        "background",
        "frame",
        "strip",
        "force",
        "allow_damaged",
        "strict",
        "dry_run",
        "max_pixels",
    ] {
        assert!(schema.contains(&format!("\"{name}\":")), "{name}");
        assert!(help.contains(&format!("--{} ", name.replace('_', "-"))), "{name}");
    }
    assert!(say(&["--version"]).starts_with(b"para-convert "));
}

/// Bytes at random, and pieces of requests joined by lot.
fn sent() -> impl Strategy<Value = Vec<u8>> {
    let piece = prop::sample::select(vec![
        "{",
        "}",
        "[",
        "]",
        ",",
        ":",
        "\"jobs\":",
        "\"defaults\":",
        "\"input\":",
        "\"output\":",
        "\"to\":",
        "\"frame\":",
        "\"a.ppm\"",
        "\"none\"",
        "\"pam\"",
        "\"\\u0000\"",
        "\"\\ud800\"",
        "0",
        "1",
        "-1",
        "null",
        "true",
        " ",
    ]);
    prop_oneof![
        vec(any::<u8>(), 0..40),
        vec(piece.clone(), 0..14).prop_map(|pieces| pieces.concat().into_bytes()),
        (piece, prop::sample::select(vec!["to", "input", "output", "x", "jobs_at_once"])).prop_map(
            |(piece, name)| {
                format!(r#"{{"defaults":{{"to":"pam","dry_run":true}},"jobs":[{{"input":"a.ppm","{name}":{piece}}}]}}"#)
                    .into_bytes()
            }
        ),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { max_shrink_iters: 50, ..ProptestConfig::with_cases(12) })]

    /// The owner's rule: if JSON is piped in, JSON comes out, whatever was sent.
    #[test]
    fn whatever_is_sent_is_answered_with_one_json_object(all in vec(sent(), 60)) {
        let folder = Folder::new().with("a.ppm", PPM);
        let answers: Vec<Vec<u8>> = all.iter().map(|text| {
            let output = run(&folder.0, &[], text);
            let (answer, status) = answer(&output);
            assert_eq!(answer.get("ok") == Some(&Value::Bool(true)), status == 0);
            output.stdout
        }).collect();
        python_reads(&answers);
    }
}
