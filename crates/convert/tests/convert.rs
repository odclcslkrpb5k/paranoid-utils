//! para-convert from outside: what it writes, what it answers, and how it ends.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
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
        r#""from":"pnm","width":2,"height":1,"frames":1,"bytes_in":26,"bytes_out":65,"warnings":[],"error":null}]}"#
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
        {"input":"a.ppm","output":"c.pam","allow_damaged":true},
        {"input":"a.ppm","output":"d.pam","allow_damaged":true,"strict":true}]}"#;
    assert_eq!(codes(&ask(&folder, jobs).0), ["damaged", "ok incomplete", "loss"]);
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

#[test]
fn what_loses_nothing_comes_back_as_it_was() {
    let folder = Folder::new().with("a.ppm", PPM);
    for (to, warnings) in [("png", "ok"), ("gif", "ok"), ("pnm", "ok")] {
        let there =
            format!(r#"{{"input":"a.ppm","output":"b","to":"{to}","force":true,"strict":true}}"#);
        assert_eq!(codes(&ask(&folder, &there).0), [warnings], "{to}");
        let back = r#"{"input":"b","output":"c.ppm","force":true}"#;
        assert_eq!(codes(&ask(&folder, back).0), ["ok"], "{to}");
        assert_eq!(folder.read("c.ppm"), b"P6\n2 1\n255\n\xff\0\0\x07\x07\x07", "{to}");
    }
}

/// A JPEG of the picture with these options, and its samples read back.
fn as_jpeg(folder: &Folder, options: &str) -> (usize, Vec<u8>) {
    let request = format!(r#"{{"input":"a.ppm","output":"b.jpg","force":true{options}}}"#);
    assert_eq!(codes(&ask(folder, &request).0), ["ok"]);
    let file = folder.read("b.jpg");
    let image = paranoid_jpeg::decode(
        &file,
        paranoid_jpeg::Scale::Full,
        paranoid_jpeg::Transform::Auto,
        false,
        paranoid_jpeg::Limits::default(),
    );
    (file.len(), image.unwrap().raster.into_samples())
}

#[test]
fn a_jpeg_is_as_near_as_was_asked_for() {
    // Red and blue in turn: what a JPEG with half its colours cannot hold.
    let pixels = [[255, 0, 0], [0, 0, 255]].concat().repeat(32 * 32);
    let folder = Folder::new().with("a.ppm", &[b"P6\n64 32\n255\n", &pixels[..]].concat());
    let worst =
        |samples: &[u8]| samples.iter().zip(&pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    let (usual, best) = (as_jpeg(&folder, ""), as_jpeg(&folder, r#","quality":100"#));
    let (low, half) =
        (as_jpeg(&folder, r#","quality":10"#), as_jpeg(&folder, r#","chroma":"half""#));
    assert!(worst(&best.1) <= 4, "{}", worst(&best.1));
    assert!(worst(&usual.1) <= 40, "{}", worst(&usual.1));
    assert!(worst(&half.1) > 80, "{}", worst(&half.1));
    assert!(low.0 < usual.0 && usual.0 < best.0, "{} {} {}", low.0, usual.0, best.0);
}

/// EXIF that says nothing but that the picture is to be turned a quarter.
const TURNED: &[u8] = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
/// The same of a picture that is upright.
const UPRIGHT: &[u8] = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x01\0\0\0\0\0\0\0";

#[test]
fn what_a_file_tells_goes_along_and_a_turn_is_made_once() {
    use paranoid_topng::{Effort, Facts, Picture, Samples, encode};
    let icc = [&[0; 16][..], b"RGB ", &[7; 200]].concat();
    let facts = Facts {
        icc: Some(&icc),
        exif: Some(TURNED),
        xmp: Some("<x/>"),
        // 300 to an inch.
        density: Some((11_811, 11_811, true)),
        ..Facts::default()
    };
    let samples = Samples::Eight(&[255, 0, 0, 0, 0, 255]);
    let png = encode(&Picture { width: 2, height: 1, channels: 3, samples }, &facts, Effort::Fast);
    let folder = Folder::new().with("a.png", &png.unwrap());
    let jobs = r#"{"jobs":[{"input":"a.png","output":"b.png","strict":true},{"input":"a.png","output":"b.jpg","strict":true},
        {"input":"a.png","output":"c.png","strip":true,"strict":true},{"input":"a.png","output":"b.gif"}]}"#;
    let wanted = ["ok", "ok", "ok", "ok profile_dropped exif_dropped xmp_dropped"];
    assert_eq!(codes(&ask(&folder, jobs).0), wanted);
    let png = |name: &str| {
        paranoid_png::probe(&folder.read(name), paranoid_png::Limits::default()).unwrap()
    };
    let (own, stripped) = (png("b.png"), png("c.png"));
    assert_eq!((own.width, own.height), (1, 2));
    assert_eq!((own.icc.as_ref(), own.exif.as_deref()), (Some(&icc), Some(UPRIGHT)));
    assert_eq!((own.xmp.as_deref(), own.density.unwrap().x), (Some(&b"<x/>"[..]), 11_811));
    assert_eq!((stripped.icc.as_ref(), stripped.exif, stripped.xmp), (Some(&icc), None, None));
    let jpeg =
        paranoid_jpeg::probe(&folder.read("b.jpg"), paranoid_jpeg::Limits::default()).unwrap();
    assert_eq!((jpeg.width, jpeg.height), (1, 2));
    assert_eq!((jpeg.icc, jpeg.exif.as_deref()), (Some(icc), Some(UPRIGHT)));
    assert_eq!((jpeg.xmp.as_deref(), jpeg.density.unwrap().x), (Some(&b"<x/>"[..]), 300));
}

#[test]
fn a_gif_says_what_it_cannot_hold() {
    // 300 colours, one of them half transparent.
    let pixels: Vec<u8> = (0..300_u16)
        .flat_map(|own| {
            let [high, low] = own.to_be_bytes();
            [low, high, 9, 255]
        })
        .collect();
    let pixels = [&pixels[..299 * 4], &[1, 2, 3, 128]].concat();
    let head = b"P7\nWIDTH 300\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
    let folder = Folder::new().with("a.pam", &[head, &pixels[..]].concat());
    let (answer, _) = ask(&folder, r#"{"input":"a.pam","output":"a.gif"}"#);
    assert_eq!(codes(&answer), ["ok alpha_reduced colours_reduced"]);
}

#[test]
fn an_option_that_the_format_has_no_use_for_is_refused() {
    let folder = Folder::new().with("a.ppm", PPM);
    for wrong in [
        r#""to":"png","quality":9"#,
        r#""to":"gif","chroma":"full""#,
        r##""to":"png","background":"#000000""##,
    ] {
        let (answer, status) = ask(&folder, &format!(r#"{{"input":"a.ppm",{wrong}}}"#));
        assert_eq!((refusal(&answer), status), (r#""invalid_request""#.into(), 2), "{wrong}");
    }
}

/// Each format that is read but those the tests above write: what it is taken for, its size, and what is
/// warned of. Where the samples are from: `fixtures/PROVENANCE`.
#[test]
fn every_format_is_known_by_what_it_holds() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let folder = Folder::new();
    for (name, from, size, warnings) in [
        ("bits1.bmp", "bmp", (64, 48), ""),
        ("cmyk.jpg", "jpeg", (64, 48), " colours_approximate"),
        ("exif6.webp", "webp", (48, 64), ""),
        ("flat.hdr", "hdr", (3, 2), " depth_reduced"),
        ("grey.psd", "psd", (64, 48), ""),
        ("grey.tga", "tga", (64, 48), ""),
        ("indexed.xcf", "xcf", (64, 48), " notes_unknown"),
        ("inks.jxl", "jxl", (64, 48), " colours_approximate"),
        ("lossless-alpha.jxl", "jxl", (64, 48), ""),
        ("lossless-rgb.webp", "webp", (64, 48), ""),
        ("nikon.nef", "raw", (64, 48), " depth_reduced notes_unknown"),
        ("odd-size.qoi", "qoi", (13, 7), ""),
        ("palette1-be.tif", "tiff", (37, 11), ""),
        ("photo-420.avif", "avif", (64, 48), ""),
        ("photo-420.heic", "heic", (64, 48), ""),
        ("png-entries.ico", "ico", (64, 48), " frames_dropped"),
        ("rgba.dds", "dds", (5, 3), ""),
        ("sparse.exr", "exr", (20, 18), " depth_reduced"),
        ("text.svg", "svg", (64, 48), " font_substituted left_out"),
        ("transparent.svg", "svg", (64, 48), ""),
    ] {
        let input = samples.join(name);
        // Under a name that tells nothing, but for the one format that has no mark.
        let plain = if from == "tga" { "a.tga" } else { "a" };
        fs::copy(&input, folder.0.join(plain)).unwrap();
        let request = format!(r#"{{"input":"{plain}","output":"b.png","force":true}}"#);
        let (answer, _) = ask_with_fonts(&folder, &request, "fixtures/fonts");
        assert_eq!(codes(&answer), [format!("ok{warnings}")], "{name}");
        let text = answer.to_string();
        let (width, height) = size;
        let wanted = format!(r#""from":"{from}","width":{width},"height":{height},"#);
        assert!(text.contains(&wanted), "{name}: {text}");
        // The decoders of these make the colours sRGB's, and the PNG says so.
        if ["avif", "heic", "jxl"].contains(&from) {
            let png = folder.read("b.png");
            let info = paranoid_png::probe(&png, paranoid_png::Limits::default()).unwrap();
            assert_eq!(info.srgb, Some(0), "{name}");
        }
    }
}

#[test]
fn a_tga_is_known_by_its_name_or_by_being_told() {
    // Uncompressed RGB, two pixels: it begins as a cursor does.
    let tga = b"\0\0\x02\0\0\0\0\0\0\0\0\0\x02\0\x01\0\x18\0\x03\x02\x01\x06\x05\x04";
    let folder = Folder::new().with("a.tga", tga).with("b", tga).with("c.tga", PPM);
    let jobs = r#"{"defaults":{"force":true},"jobs":[{"input":"a.tga","output":"a.ppm"},{"input":"b","output":"b.ppm","from":"tga"},
        {"input":"b","output":"x.ppm"},{"input":"c.tga","output":"c.ppm"},{"input":"c.tga","output":"y.ppm","from":"tga"}]}"#;
    let codes = codes(&ask(&folder, jobs).0);
    assert_eq!(codes[..4], ["ok", "ok", "unknown_input", "ok"]);
    assert_ne!(codes[4], "ok", "what is told is obeyed");
    assert_eq!(folder.read("a.ppm"), b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06");
    assert_eq!(folder.read("b.ppm"), folder.read("a.ppm"));
}

/// The converter of a file that is still to come is ended from outside, as the system would do it.
#[test]
fn a_converter_that_is_killed_is_told_of() {
    for (signal, code) in [("-KILL", "too_much_work"), ("-ABRT", "converter_crashed")] {
        let folder = Folder::new();
        let mut process = Command::new(env!("CARGO_BIN_EXE_para-convert"))
            .args(["-", "-o", "a.png", "--json"])
            .current_dir(&folder.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let id = process.id();
        let child = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let children = fs::read_to_string(format!("/proc/{id}/task/{id}/children")).unwrap();
            let child = children.split_whitespace().next()?.to_owned();
            // It is the converter once it has confined itself, and not yet while it is being started.
            (filters(&child) > filters("self")).then_some(child)
        });
        assert!(Command::new("kill").args([signal, &child.unwrap()]).status().unwrap().success());
        let input = process.stdin.take();
        let output = process.wait_with_output().unwrap();
        drop(input);
        assert_eq!(codes(&answer(&output).0), [code]);
        assert_eq!(folder.names(), [""; 0]);
    }
}

#[test]
fn one_file_by_two_names_is_one_output() {
    let folder = Folder::new().with("a.ppm", PPM).with("real.png", b"old");
    std::os::unix::fs::symlink("real.png", folder.0.join("link.png")).unwrap();
    for (one, other) in [
        ("b.png", "./b.png"),
        ("link.png", "real.png"),
        ("new/b.png", "./new/./b.png"),
        ("new/x/../b.png", "new/b.png"),
    ] {
        let jobs = format!(
            r#"{{"jobs":[{{"input":"a.ppm","output":"{one}","force":true}},{{"input":"a.ppm","output":"{other}","force":true}}]}}"#
        );
        assert_eq!(refusal(&ask(&folder, &jobs).0), r#""invalid_request""#, "{one} {other}");
    }
    assert_eq!(folder.read("real.png"), b"old");
}

/// Each control character of a name takes six bytes of the answer, and a name may be there four times.
#[test]
fn an_answer_cannot_grow_without_bounds() {
    let folder = Folder::new();
    let request = |jobs: usize| {
        let jobs: Vec<String> = (0..jobs).map(|own| format!(r#"{{"input":"{own}"}}"#)).collect();
        let (output, jobs) = ("\\u0001".repeat(200), jobs.join(","));
        format!(r#"{{"defaults":{{"to":"png","output":"{output}/"}},"jobs":[{jobs}]}}"#)
    };
    let (answer, status) = ask(&folder, &request(40_000));
    assert_eq!((refusal(&answer), status), (r#""invalid_request""#.into(), 2));
    assert!(answer.to_string().len() < 1000);
}

#[test]
fn a_folder_that_is_named_as_one_is_made() {
    let folder = Folder::new().with("a.ppm", PPM);
    let try_it = |output: &str, more: &str| {
        let request = format!(r#"{{"input":"a.ppm","to":"pam","output":"{output}"{more}}}"#);
        codes(&ask(&folder, &request).0)
    };
    assert_eq!(try_it("x/y/", r#","dry_run":true"#), ["ok"]);
    assert_eq!(try_it("x/b.pam", r#","dry_run":true"#), ["output_unwritable"]);
    assert_eq!(folder.names(), ["a.ppm"]);
    assert_eq!(try_it("x/y/", ""), ["ok"]);
    assert_eq!(folder.read("x/y/a.pam"), PAM);
}

#[test]
fn the_other_pages_of_a_tiff_are_told_of() {
    // Two directories, each of one grey pixel, and 300 pixels to an inch.
    let mut tiff = b"II*\0\x10\0\0\0\x2c\x01\0\0\x01\0\0\0".to_vec();
    for next in [0x10_u32 + 2 + 120 + 4, 0] {
        tiff.extend(b"\x0a\0");
        for (tag, kind, value) in [
            (256_u16, 3_u16, 1_u32),
            (257, 3, 1),
            (258, 3, 8),
            (259, 3, 1),
            (262, 3, 1),
            (273, 4, 8),
            (278, 3, 1),
            (279, 4, 1),
            (282, 5, 8),
            (283, 5, 8),
        ] {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(1_u32.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend(next.to_le_bytes());
    }
    let folder = Folder::new().with("a", &tiff);
    assert_eq!(codes(&ask(&folder, r#"{"input":"a","output":"a.png"}"#).0), ["ok frames_dropped"]);
    let info = paranoid_png::probe(&folder.read("a.png"), paranoid_png::Limits::default()).unwrap();
    assert_eq!(info.density.unwrap().x, 11_811);
}

#[test]
fn what_is_replaced_keeps_its_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new().with("a.ppm", PPM).with("b.pam", b"old");
    for mode in [0o600, 0o644, 0o440] {
        let path = folder.0.join("b.pam");
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        assert!(run(&folder.0, &["a.ppm", "-o", "b.pam", "-f"], b"").status.success());
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, mode);
        assert_eq!(folder.read("b.pam"), PAM);
    }
}

#[test]
fn only_files_are_replaced() {
    let folder = Folder::new().with("a.ppm", PPM);
    assert!(Command::new("mkfifo").arg(folder.0.join("pipe")).status().unwrap().success());
    std::os::unix::fs::symlink("nowhere", folder.0.join("link")).unwrap();
    for name in ["pipe", "link"] {
        let request = format!(r#"{{"input":"a.ppm","output":"{name}","to":"pam","force":true}}"#);
        assert_eq!(codes(&ask(&folder, &request).0), ["output_unwritable"], "{name}");
    }
    assert!(!fs::symlink_metadata(folder.0.join("pipe")).unwrap().is_file());
    assert_eq!(folder.names(), ["a.ppm", "link", "pipe"]);
}

#[test]
fn names_may_be_as_long_as_they_can_be_and_have_points() {
    let long = format!("{}.pam", "x".repeat(251));
    let folder = Folder::new().with("a.ppm", PPM).with("v1.2", PPM);
    assert!(run(&folder.0, &["a.ppm", "-o", &long], b"").status.success());
    assert!(run(&folder.0, &["v1.2", "-t", "pam"], b"").status.success());
    assert_eq!((folder.read(&long), folder.read("v1.2.pam")), (PAM.into(), PAM.into()));
}

#[test]
fn no_output_is_an_input_of_another() {
    let folder = Folder::new().with("a.ppm", PPM).with("b.ppm", PPM);
    let jobs = r#"{"defaults":{"force":true},"jobs":[{"input":"a.ppm","output":"./b.ppm"},{"input":"b.ppm","output":"c.ppm"}]}"#;
    assert_eq!(refusal(&ask(&folder, jobs).0), r#""invalid_request""#);
    // One file onto itself is another matter.
    assert_eq!(
        codes(&ask(&folder, r#"{"input":"a.ppm","output":"a.ppm","force":true}"#).0),
        ["ok"]
    );
}

#[test]
fn density_is_turned_with_the_picture() {
    use paranoid_tojpeg::{Facts, Picture, Ways, encode};
    let picture = Picture { width: 2, height: 1, channels: 1, samples: &[0, 255] };
    let facts = Facts { exif: Some(TURNED), density: Some((300, 150)), ..Facts::default() };
    let folder = Folder::new().with("a.jpg", &encode(&picture, &Ways::default(), &facts).unwrap());
    assert_eq!(codes(&ask(&folder, r#"{"input":"a.jpg","output":"b.jpg"}"#).0), ["ok"]);
    let info =
        paranoid_jpeg::probe(&folder.read("b.jpg"), paranoid_jpeg::Limits::default()).unwrap();
    let density = info.density.unwrap();
    assert_eq!((info.width, density.x, density.y), (1, 150, 300));
}

/// Two pixels of 16 bits, the first half transparent, as a PNG.
fn deep_png(icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    use paranoid_topng::{Effort, Facts, Picture, Samples, encode};
    let samples = Samples::Sixteen(&[0x1234, 0xfffe, 1, 0x8000, 7, 8, 9, 0xffff]);
    let picture = Picture { width: 2, height: 1, channels: 4, samples };
    encode(&picture, &Facts { icc, exif, ..Facts::default() }, Effort::Fast).unwrap()
}

#[test]
fn sixteen_bits_stay_sixteen_where_they_can() {
    let folder = Folder::new()
        .with("a.png", &deep_png(None, None))
        .with("t.png", &deep_png(None, Some(TURNED)));
    let jobs = r##"{"jobs":[{"input":"a.png","output":"b.png","strict":true},{"input":"b.png","output":"b.pam","strict":true},
        {"input":"a.png","output":"b.ppm","background":"#000000"},{"input":"a.png","output":"b.gif"},
        {"input":"t.png","output":"t.pam","strip":true,"strict":true}]}"##;
    // The second reads what the first writes, so they are asked for one after the other.
    let refused = ask(&folder, jobs);
    assert_eq!(refusal(&refused.0), r#""invalid_request""#);
    let first = r#"{"input":"a.png","output":"b.png","strict":true}"#;
    assert_eq!(codes(&ask(&folder, first).0), ["ok"]);
    let wanted = ["ok", "ok alpha_flattened", "ok depth_reduced alpha_reduced", "ok"];
    assert_eq!(codes(&ask(&folder, &jobs.replace(&format!("{first},"), "")).0), wanted);
    let head = |width: u32, height: u32| {
        format!("P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 65535\nTUPLTYPE RGB_ALPHA\nENDHDR\n").into_bytes()
    };
    let samples = b"\x12\x34\xff\xfe\0\x01\x80\0\0\x07\0\x08\0\x09\xff\xff";
    assert_eq!(folder.read("b.pam"), [&head(2, 1), &samples[..]].concat());
    assert_eq!(folder.read("t.pam"), [&head(1, 2), &samples[..]].concat());
    // 0x1234, 0xfffe and 1 times 32768 / 65535, to the nearest.
    let black = b"P6\n2 1\n65535\n\x09\x1a\x7f\xff\0\x01\0\x07\0\x08\0\x09";
    assert_eq!(folder.read("b.ppm"), black);
}

#[test]
fn what_phones_tell_goes_along_and_nothing_is_turned_twice() {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for name in ["turned.heic", "turned.jxl"] {
        let folder = Folder::new().with(name, &fs::read(samples.join(name)).unwrap());
        let request = format!(r#"{{"input":"{name}","output":"a.jpg","strict":true}}"#);
        let (answer, _) = ask(&folder, &request);
        assert_eq!(codes(&answer), ["ok"], "{name}");
        let info =
            paranoid_jpeg::probe(&folder.read("a.jpg"), paranoid_jpeg::Limits::default()).unwrap();
        // Stored as 64 by 48, and turned by the file itself: EXIF's own word for it is taken back.
        assert_eq!((info.width, info.height), (48, 64), "{name}");
        let exif = info.exif.unwrap();
        let at = exif.windows(2).position(|own| own == b"\x12\x01" || own == b"\x01\x12").unwrap();
        let value = exif.split_at(at).1.get(8..10).unwrap();
        assert!(value == b"\x01\0" || value == b"\0\x01", "{name}: {exif:?}");
    }
}

#[test]
fn what_a_tiff_tells_goes_along() {
    // One grey pixel, whose page names a directory of EXIF with one entry: the exposure programme, 2.
    let mut tiff = b"II*\0\x08\0\0\0\x09\0".to_vec();
    let after = 8_u32 + 2 + 9 * 12 + 4;
    for (tag, kind, value) in [
        (256_u16, 3_u16, 1_u32),
        (257, 3, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 0x10),
        (278, 3, 1),
        (279, 4, 1),
        (0x8769, 4, after),
    ] {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(1_u32.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    let entry = b"\x22\x88\x03\0\x01\0\0\0\x02\0\0\0";
    tiff.extend([b"\0\0\0\0\x01\0", &entry[..], b"\0\0\0\0"].concat());
    let folder = Folder::new().with("a", &tiff);
    let request = r#"{"input":"a","output":"a.jpg","strict":true}"#;
    assert_eq!(codes(&ask(&folder, request).0), ["ok"]);
    let info =
        paranoid_jpeg::probe(&folder.read("a.jpg"), paranoid_jpeg::Limits::default()).unwrap();
    assert!(info.exif.unwrap().windows(entry.len()).any(|own| own == entry));
}

#[test]
fn exif_that_is_damaged_is_told_of() {
    let folder = Folder::new();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let heic = fs::read(samples.join("turned.heic")).unwrap();
    // The item's kind is kept, and the data it leads to is no EXIF any more.
    let tiff = heic.windows(4).rposition(|own| own == b"II*\0" || own == b"MM\0*").unwrap();
    let mut broken = heic;
    for byte in broken.iter_mut().skip(tiff).take(4) {
        *byte = 0;
    }
    fs::write(folder.0.join("a"), broken).unwrap();
    assert_eq!(codes(&ask(&folder, r#"{"input":"a","output":"a.jpg"}"#).0), ["ok exif_dropped"]);
    // One grey pixel, whose page names a directory of EXIF far behind the end.
    let mut tiff = b"II*\0\x08\0\0\0\x09\0".to_vec();
    for (tag, kind, value) in [
        (256_u16, 3_u16, 1_u32),
        (257, 3, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 0x10),
        (278, 3, 1),
        (279, 4, 1),
        (0x8769, 4, 0xffff),
    ] {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(1_u32.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    tiff.extend([0; 4]);
    fs::write(folder.0.join("b"), tiff).unwrap();
    assert_eq!(codes(&ask(&folder, r#"{"input":"b","output":"b.jpg"}"#).0), ["ok notes_unknown"]);
}

/// Runs a request where only the fonts of the tests are installed, or none.
fn ask_with_fonts(folder: &Folder, request: &str, fonts: &str) -> (Object, i32) {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(fonts);
    let data = folder.0.join("data");
    drop(fs::remove_file(data.join("fonts")));
    fs::create_dir_all(&data).unwrap();
    std::os::unix::fs::symlink(fonts, data.join("fonts")).unwrap();
    let mut process = Command::new(env!("CARGO_BIN_EXE_para-convert"))
        .current_dir(&folder.0)
        .env("XDG_DATA_DIRS", &data)
        .env("XDG_DATA_HOME", "/nonexistent")
        .env("HOME", "/nonexistent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process.stdin.take().unwrap().write_all(request.as_bytes()).unwrap();
    answer(&process.wait_with_output().unwrap())
}

/// A drawing of 6 by 4 pixels with the letter A, 2 high, whose lower left corner is at (1, 3).
fn letter(family: &str, text: &str) -> Vec<u8> {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="4"><rect width="6" height="4" fill="#fff"/>
        <text x="1" y="3" font-size="2" font-family="{family}">{text}</text></svg>"##
    )
    .into_bytes()
}

#[test]
fn text_is_drawn_with_the_fonts_that_are_installed() {
    let folder = Folder::new()
        .with("own.svg", &letter("Para Test", "A"))
        .with("other.svg", &letter("Nothing Of This Name", "A"))
        .with("plain.svg", br#"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="4"><text y="3">A</text></svg>"#)
        .with("lacking.svg", &letter("Para Test", "\u{4e00}"));
    let jobs = r#"{"defaults":{"force":true},"jobs":[{"input":"own.svg","output":"a.ppm"},
        {"input":"other.svg","output":"b.ppm"},{"input":"lacking.svg","output":"c.ppm"},
        {"input":"plain.svg","output":"d.png","strict":true}]}"#;
    let (answer, _) = ask_with_fonts(&folder, jobs, "fixtures/fonts");
    assert_eq!(codes(&answer), ["ok", "ok font_substituted", "ok left_out", "ok"]);
    // The font's A is a whole square: two white rows of six pixels would be above it, were it not one.
    let (white, black) = ([255; 3], [0; 3]);
    let line = [white, black, black, white, white, white].concat();
    let wanted = [&b"P6\n6 4\n255\n"[..], &[255; 18], &line, &line, &[255; 18]].concat();
    assert_eq!(folder.read("a.ppm"), wanted);
    assert_eq!(folder.read("b.ppm"), wanted);
    let (answer, _) = ask_with_fonts(&folder, jobs, "nonexistent");
    assert_eq!(codes(&answer), ["ok left_out", "ok left_out", "ok left_out", "loss"]);
}

/// A disk that fills up in the middle: the file may not be longer than some blocks, and what goes beyond is refused like
/// what goes beyond the disk.
#[test]
fn a_file_that_cannot_be_written_to_its_end_is_not_there() {
    // So mixed that it does not get smaller: some 20 blocks of 512 bytes.
    let noise = (0..10_000).scan(1_u32, |state, _| {
        // The constants of Numerical Recipes' generator; its highest bits are its best.
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        Some(state.to_be_bytes()[0])
    });
    let input = [&b"P5 100 100 255\n"[..], &noise.collect::<Vec<_>>()].concat();
    let folder = Folder::new().with("a.pgm", &input);
    let convert = |blocks: u32| {
        // Without the signal, the write fails: what the program inherits it keeps.
        let script = "trap '' XFSZ; ulimit -f \"$1\"; exec \"$0\" --json a.pgm -o a.pgm.png";
        let output = Command::new("sh")
            .args(["-c", script, env!("CARGO_BIN_EXE_para-convert"), &blocks.to_string()])
            .current_dir(&folder.0)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        codes(&answer(&output).0).concat()
    };
    for blocks in [0, 1, 2, 7] {
        assert_eq!(convert(blocks), "output_unwritable", "{blocks}");
        assert_eq!(folder.names(), ["a.pgm"], "{blocks}");
    }
    assert_eq!(convert(100), "ok");
    assert!(folder.read("a.pgm.png").len() > 8 * 1024);
}

/// A disk that cannot be read. This file is one by the look of it, and reading its beginning fails: nothing is there in
/// memory.
#[test]
fn a_file_that_cannot_be_read_is_not_taken_for_its_beginning() {
    let folder = Folder::new();
    let request = r#"{"input":"/proc/self/mem","to":"png","output":"a.png"}"#;
    let (answer, status) = ask(&folder, request);
    assert_eq!((codes(&answer), status), (vec!["input_unreadable".to_owned()], 1), "{answer}");
    assert_eq!(folder.names(), [""; 0]);
}

#[test]
fn a_full_disk_behind_a_pipe_is_told_of() {
    let folder = Folder::new().with("a.ppm", b"P3 1 1 255 1 2 3");
    let full = || fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    let convert = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_para-convert"))
            .args(arguments)
            .current_dir(&folder.0)
            .stdin(Stdio::null())
            .stdout(full())
            .output()
            .unwrap()
    };
    let output = convert(&["a.ppm", "--to", "png", "-o", "-"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("No space left"), "{output:?}");
    // The answer itself has no room.
    let output = convert(&["--json", "a.ppm", "-o", "a.png"]);
    assert!(!output.status.success(), "{output:?}");
}

/// The child may not even close what it asks on, so whatever goes wrong there must leave it as it is.
#[test]
fn a_font_too_large_for_the_memory_is_done_without() {
    let folder = Folder::new().with("a.svg", &letter("Para Test", "A"));
    let fonts = folder.0.join("data/fonts");
    fs::create_dir_all(&fonts).unwrap();
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/para-test.ttf");
    fs::copy(own, fonts.join("a.ttf")).unwrap();
    // Zeros behind the font, which take no room on the disk: 250 MB, where the process may have 200.
    let file = fs::OpenOptions::new().write(true).open(fonts.join("a.ttf")).unwrap();
    file.set_len(250_000_000).unwrap();
    let program = env!("CARGO_BIN_EXE_para-convert");
    let output = Command::new("sh")
        .args(["-c", "ulimit -v 200000 && exec \"$0\" --json a.svg -o a.png", program])
        .current_dir(&folder.0)
        .env("XDG_DATA_DIRS", folder.0.join("data"))
        .env("XDG_DATA_HOME", "/nonexistent")
        .env("HOME", "/nonexistent")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(codes(&answer(&output).0), ["ok left_out"]);
}

#[test]
fn a_drawing_packed_with_gzip_is_one() {
    // As gzip packs it: another program than ours.
    let folder = Folder::new().with("a.svg", &letter("x", ""));
    assert!(run_gzip(&folder.0.join("a.svg")));
    let request = r#"{"input":"a.svg.gz","output":"a.png","strict":true}"#;
    assert_eq!(codes(&ask(&folder, request).0), ["ok"]);
}

fn run_gzip(path: &Path) -> bool {
    Command::new("gzip").arg(path).status().unwrap().success()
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
fn what_it_says_of_itself_is_json() {
    let folder = Folder::new();
    let say = |arguments: &[&str]| {
        let output = run(&folder.0, arguments, b"");
        assert_eq!(output.status.code(), Some(0), "{arguments:?}");
        output.stdout
    };
    let (schema, formats) = (say(&["--schema"]), say(&["--formats", "--json"]));
    python_reads(&[schema, formats]);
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

/// A profile of the crate that reads them, whose tests have Little CMS's word for its colours.
fn profile(name: &str) -> Vec<u8> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../color/tests/fixtures");
    fs::read(fixtures.join(name)).unwrap()
}

/// A PNG of pixels side by side, of so many channels each.
fn png(samples: &[u8], channels: u8, facts: &paranoid_topng::Facts<'_>) -> Vec<u8> {
    use paranoid_topng::{Effort, Picture, Samples, encode};
    let width = u32::try_from(samples.len()).unwrap() / u32::from(channels);
    let samples = Samples::Eight(samples);
    encode(&Picture { width, height: 1, channels, samples }, facts, Effort::Fast).unwrap()
}

/// The last so many samples of a plain file, which ends with them.
fn tail(file: &[u8], length: usize) -> &[u8] {
    file.get(file.len() - length..).unwrap()
}

/// A pixel of each: Display P3's, which judged.txt and its neighbours have, and what they are in sRGB.
const VIVID: ([u8; 6], [u8; 6]) = ([200, 100, 50, 255, 255, 255], [215, 93, 31, 255, 255, 255]);

#[test]
fn colours_are_converted_where_a_profile_cannot_go() {
    use paranoid_topng::Facts;
    let p3 = profile("DisplayP3-v4.icc");
    let folder = Folder::new()
        .with("a.png", &png(&VIVID.0, 3, &Facts { icc: Some(&p3), ..Facts::default() }))
        .with("n.png", &png(&VIVID.0, 3, &Facts { cicp: Some([12, 13, 0, 1]), ..Facts::default() }))
        .with("t.png", &png(&[200, 100, 50, 7], 4, &Facts { icc: Some(&p3), ..Facts::default() }));
    let jobs = r#"{"defaults":{"strict":true},"jobs":[{"input":"a.png","output":"a.ppm"},{"input":"a.png","output":"kept.png"},
        {"input":"a.png","output":"made.png","srgb":true},
        {"input":"n.png","output":"n.ppm"},{"input":"n.png","output":"n.jpg"},{"input":"t.png","output":"t.pam"},
        {"input":"a.png","output":"a.jpg"},{"input":"a.png","output":"b.jpg","srgb":true}]}"#;
    let (answer, _) = ask(&folder, jobs);
    assert_eq!(codes(&answer), ["ok"; 8], "{answer}");
    let again = r#"{"input":"made.png","output":"made.ppm","strict":true}"#;
    assert_eq!(codes(&ask(&folder, again).0), ["ok"]);
    for name in ["a.ppm", "made.ppm", "n.ppm"] {
        assert_eq!(tail(&folder.read(name), 6), VIVID.1, "{name}");
    }
    // Alpha is no colour.
    assert_eq!(tail(&folder.read("t.pam"), 4), [215, 93, 31, 7]);
    let probe = |name: &str| {
        paranoid_png::probe(&folder.read(name), paranoid_png::Limits::default()).unwrap()
    };
    assert_eq!((probe("kept.png").icc.as_ref(), probe("kept.png").srgb), (Some(&p3), None));
    assert_eq!((probe("made.png").icc, probe("made.png").srgb), (None, Some(0)));
    let icc = |name: &str| {
        paranoid_jpeg::probe(&folder.read(name), paranoid_jpeg::Limits::default()).unwrap().icc
    };
    assert_eq!((icc("a.jpg"), icc("b.jpg"), icc("n.jpg")), (Some(p3), None, None));
}

#[test]
fn what_is_srgb_already_is_left_as_it_is() {
    use paranoid_topng::Facts;
    // Rounded a little differently, as those in use are: a part in 3000 more red.
    let mut srgb = profile("sRGB-v2-micro.icc");
    let entry = srgb.windows(4).position(|own| own == b"rXYZ").unwrap() + 4;
    let place = u32::from_be_bytes(*srgb[entry..].first_chunk().unwrap());
    // Behind eight bytes of its type, and two of the whole part.
    let red = usize::try_from(place).unwrap() + 10;
    let more = u16::from_be_bytes(*srgb[red..].first_chunk().unwrap()) + 20;
    srgb[red..red + 2].copy_from_slice(&more.to_be_bytes());
    // Every grey, and some colours.
    let samples: Vec<u8> =
        (0..=255_u8).flat_map(|own| [own, own.wrapping_mul(7), own ^ 0x55]).collect();
    let folder = Folder::new()
        .with("a.png", &png(&samples, 3, &Facts { icc: Some(&srgb), ..Facts::default() }));
    let (answer, _) = ask(&folder, r#"{"input":"a.png","output":"a.ppm","strict":true}"#);
    assert_eq!(codes(&answer), ["ok"], "{answer}");
    assert_eq!(tail(&folder.read("a.ppm"), samples.len()), samples);
}

#[test]
fn colours_that_cannot_be_read_or_reached_are_told_of() {
    use paranoid_topng::Facts;
    let p3 = profile("DisplayP3-v4.icc");
    let mut odd = p3.clone();
    odd[36..40].copy_from_slice(b"odd!");
    // Light far brighter than white (PQ), which needs more than another profile.
    let bright = Facts { cicp: Some([9, 16, 0, 1]), ..Facts::default() };
    let folder = Folder::new()
        .with("green.png", &png(&[0, 255, 0], 3, &Facts { icc: Some(&p3), ..Facts::default() }))
        .with("odd.png", &png(&[0, 255, 0], 3, &Facts { icc: Some(&odd), ..Facts::default() }))
        .with("bright.png", &png(&[0, 255, 0], 3, &bright))
        .with("grey.png", &png(&[9, 200], 1, &Facts { gamma: Some(100_000), ..Facts::default() }));
    let jobs = r#"{"jobs":[{"input":"green.png","output":"a.ppm"},{"input":"odd.png","output":"b.ppm"},
        {"input":"odd.png","output":"c.png","srgb":true},{"input":"bright.png","output":"d.ppm"},
        {"input":"odd.png","output":"e.png"},{"input":"grey.png","output":"f.ppm"}]}"#;
    let (answer, _) = ask(&folder, jobs);
    let wanted = [
        "ok gamut_reduced",
        "ok profile_dropped",
        "ok profile_unread",
        "ok profile_dropped",
        "ok",
        "ok",
    ];
    assert_eq!(codes(&answer), wanted, "{answer}");
    assert_eq!(tail(&folder.read("b.ppm"), 3), [0, 255, 0]);
    // Light as it is: 9 of 255 is a grey of 53.
    assert_eq!(tail(&folder.read("f.ppm"), 6), [53, 53, 53, 229, 229, 229]);
}

/// A TIFF of two pixels in inks, half of each and only cyan, of one or two bytes a sample, perhaps with alpha: a third, and all.
fn inks(icc: Option<&[u8]>, is_deep: bool, has_alpha: bool) -> Vec<u8> {
    let icc = icc.unwrap_or_default();
    let (width, many) = (if is_deep { 2_u32 } else { 1 }, if has_alpha { 5_u32 } else { 4 });
    let samples = [128, 128, 128, 0, 85, 255, 0, 0, 0, 255].into_iter().enumerate();
    let samples = samples.filter(|(at, _)| has_alpha || at % 5 != 4);
    let samples: Vec<u8> = samples
        .flat_map(|(_, own)| std::iter::repeat_n(own, if is_deep { 2 } else { 1 }))
        .collect();
    let length = u32::try_from(samples.len()).unwrap();
    let mut entries = vec![
        (256_u16, 3_u16, 1_u32, 2_u32),
        (257, 3, 1, 1),
        // How many bits each number has: where that is.
        (258, 3, many, 0),
        (259, 3, 1, 1),
        (262, 3, 1, 5),
        (273, 4, 1, 0),
        (277, 3, 1, many),
        (278, 3, 1, 1),
        (279, 4, 1, length),
    ];
    if has_alpha {
        // Alpha that the colours are not multiplied by.
        entries.push((338, 3, 1, 2));
    }
    if !icc.is_empty() {
        entries.push((34_675, 7, u32::try_from(icc.len()).unwrap(), 0));
    }
    let count = u16::try_from(entries.len()).unwrap();
    let after = 8 + 2 + u32::from(count) * 12 + 4;
    let mut tiff = [&b"II*\0\x08\0\0\0"[..], &count.to_le_bytes()].concat();
    for (tag, kind, many_of_it, value) in entries {
        let value = match tag {
            258 => after,
            273 => after + 2 * many,
            34_675 => after + 2 * many + length,
            _ => value,
        };
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(many_of_it.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    let bits =
        u16::try_from(8 * width).unwrap().to_le_bytes().repeat(usize::try_from(many).unwrap());
    [&tiff[..], &[0; 4], &bits, &samples, icc].concat()
}

#[test]
fn inks_are_seen_by_their_profile() {
    let print = profile("CGATS001Compat-v2-micro.icc");
    let folder = Folder::new()
        .with("a.tif", &inks(Some(&print), false, false))
        .with("b.tif", &inks(None, false, false))
        .with("c.tif", &inks(Some(&print), false, true))
        .with("d.tif", &inks(Some(&print), true, true));
    let jobs = r#"{"jobs":[{"input":"a.tif","output":"a.ppm"},{"input":"b.tif","output":"b.ppm"},
        {"input":"a.tif","output":"a.png"},{"input":"c.tif","output":"c.pam"},{"input":"d.tif","output":"d.pam"}]}"#;
    let (answer, _) = ask(&folder, jobs);
    let clipped = "ok gamut_reduced";
    let wanted = [clipped, "ok colours_approximate", clipped, clipped, clipped];
    assert_eq!(codes(&answer), wanted, "{answer}");
    // By Little CMS 2.19. The rule of thumb makes a plain grey, and a cyan that no ink has.
    let (half, cyan) = ([143, 128, 124], [0, 174, 239]);
    assert_eq!(tail(&folder.read("a.ppm"), 6), [half, cyan].concat());
    assert_eq!(tail(&folder.read("b.ppm"), 6), [127, 127, 127, 0, 255, 255]);
    let (half, cyan) = ([half[0], half[1], half[2], 85], [cyan[0], cyan[1], cyan[2], 255]);
    assert_eq!(tail(&folder.read("c.pam"), 8), [half, cyan].concat());
    let fine = folder.read("d.pam");
    let (pairs, _) = tail(&fine, 16).as_chunks::<2>();
    for (own, wanted) in pairs.iter().zip([half, cyan].concat()) {
        // The nearest level of 8 bits.
        let own = (u32::from(u16::from_be_bytes(*own)) + 128) / 257;
        assert_eq!(own, wanted.into());
    }
    let png = paranoid_png::probe(&folder.read("a.png"), paranoid_png::Limits::default()).unwrap();
    assert_eq!((png.icc, png.srgb), (None, Some(0)));
}

/// As each says it, the same colours go wherever a file goes.
#[test]
fn the_strongest_word_for_colours_counts() {
    use paranoid_topng::Facts;
    let (p3, srgb) = (profile("DisplayP3-v4.icc"), profile("sRGB-v2-micro.icc"));
    let plain = Facts::default();
    let adobe = [31_270, 32_900, 64_000, 33_000, 21_000, 71_000, 15_000, 6_000];
    // As old programs of Adobe's write sRGB.
    let rounded = [31_269, 32_899, 63_999, 33_001, 30_000, 60_000, 15_000, 5_999];
    let with = |facts: Facts<'_>| png(&VIVID.0, 3, &facts);
    let folder = Folder::new()
        .with("srgb.png", &with(Facts { cicp: Some([1, 13, 0, 1]), icc: Some(&p3), ..plain }))
        .with("bright.png", &with(Facts { cicp: Some([9, 16, 0, 1]), icc: Some(&p3), ..plain }))
        .with("p3.png", &with(Facts { cicp: Some([12, 13, 0, 1]), icc: Some(&srgb), ..plain }))
        .with(
            "old.png",
            &with(Facts { gamma: Some(45_454), chromaticities: Some(rounded), ..plain }),
        )
        .with(
            "adobe.png",
            &with(Facts { gamma: Some(45_470), chromaticities: Some(adobe), ..plain }),
        )
        .with("film.png", &with(Facts { cicp: Some([1, 5, 0, 1]), ..plain }));
    let jobs = r#"{"jobs":[{"input":"srgb.png","output":"a.ppm"},{"input":"srgb.png","output":"a.jpg"},
        {"input":"bright.png","output":"b.ppm"},{"input":"bright.png","output":"b.png","srgb":true},
        {"input":"p3.png","output":"c.ppm"},{"input":"old.png","output":"d.ppm"},
        {"input":"adobe.png","output":"e.ppm"},{"input":"film.png","output":"f.ppm"}]}"#;
    let (answer, _) = ask(&folder, jobs);
    assert_eq!(codes(&answer), ["ok"; 8], "{answer}");
    let pixels = |name: &str| tail(&folder.read(name), 6).to_vec();
    assert_eq!((pixels("a.ppm"), pixels("d.ppm")), (VIVID.0.to_vec(), VIVID.0.to_vec()));
    assert_eq!((pixels("b.ppm"), pixels("c.ppm")), (VIVID.1.to_vec(), VIVID.1.to_vec()));
    // Adobe RGB as Little CMS has it, and light to the power of 2.8 as sRGB stores it.
    assert_eq!(pixels("e.ppm"), [227, 100, 42, 255, 255, 255]);
    assert_eq!(pixels("f.ppm"), [189, 76, 26, 255, 255, 255]);
    let info =
        paranoid_jpeg::probe(&folder.read("a.jpg"), paranoid_jpeg::Limits::default()).unwrap();
    assert_eq!(info.icc, None);
    let info = paranoid_png::probe(&folder.read("b.png"), paranoid_png::Limits::default()).unwrap();
    assert_eq!((info.cicp, info.icc, info.srgb), (None, None, Some(0)));
}

/// EXIF of a camera set to Adobe RGB: a directory with the place of another, which has the place of a third, which has the sign.
const ADOBE_BY_EXIF: &[u8] = b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0\
    \x01\0\x05\xa0\x04\0\x01\0\0\0\x2c\0\0\0\0\0\0\0\
    \x01\0\x01\0\x02\0\x04\0\0\0R03\0\0\0\0\0";

/// A PNG with the chunk sRGB put behind its first, as the encoder leaves it out beside a profile.
fn with_srgb(png: &[u8]) -> Vec<u8> {
    /// Where the first chunk ends: eight bytes of a mark, and 25 of its own.
    const FIRST: usize = 33;
    let (head, rest) = png.split_at(FIRST);
    [head, b"\0\0\0\x01sRGB\0\xae\xce\x1c\xe9", rest].concat()
}

/// Whatever is said of a picture's colours, in whatever contradiction, the strongest word that can be used counts, and they look
/// the same by every way: at once, and by a PNG or a JPEG, which say it in their own words.
#[test]
fn colours_are_the_same_by_every_way() {
    use paranoid_topng::Facts;
    /// Adobe RGB's pixel in sRGB, by Little CMS.
    const ADOBE: [u8; 3] = [227, 100, 42];
    /// Light as it is, by sRGB's curve.
    const LIGHT: [u8; 3] = [229, 168, 122];
    let (own, p3_seen) = ([200, 100, 50], [VIVID.1[0], VIVID.1[1], VIVID.1[2]]);
    let (srgb, p3, grey) =
        (profile("sRGB-v2-micro.icc"), profile("DisplayP3-v4.icc"), profile("sGrey-v4.icc"));
    let mut damaged = p3.clone();
    damaged[36..40].copy_from_slice(b"odd!");
    let old = [31_269, 32_899, 63_999, 33_001, 30_000, 60_000, 15_000, 5_999];
    let adobe = [31_270, 32_900, 64_000, 33_000, 21_000, 71_000, 15_000, 6_000];
    let said = |gamma, chromaticities| Facts { gamma, chromaticities, ..Facts::default() };
    // What each means, if nothing before it can be used. The second is beside a chunk sRGB, and goes against it.
    let numbers = [
        (None, None),
        (Some([1, 13, 0, 1]), Some(own)),
        (Some([12, 13, 0, 1]), Some(p3_seen)),
        // Light brighter than white.
        (Some([9, 16, 0, 1]), None),
    ];
    let profiles = [
        (None, None),
        (Some(&srgb), Some(own)),
        (Some(&p3), Some(p3_seen)),
        (Some(&grey), None),
        (Some(&damaged), None),
    ];
    let weaker = [
        (said(None, None), false, None),
        (said(Some(100_000), None), true, Some(own)),
        (said(Some(100_000), None), false, Some(LIGHT)),
        (said(Some(45_454), Some(old)), false, Some(own)),
        (said(Some(45_470), Some(adobe)), false, Some(ADOBE)),
    ];
    let signs = [(None, None), (Some(ADOBE_BY_EXIF), Some(ADOBE))];
    let mut folder = Folder::new();
    let mut all = Vec::new();
    for (cicp, first) in numbers {
        for (icc, second) in profiles {
            for (weaker, has_srgb, third) in &weaker {
                for (exif, fourth) in signs {
                    let facts = Facts { cicp, icc: icc.map(Vec::as_slice), exif, ..*weaker };
                    let mut file = png(&own.repeat(16), 3, &facts);
                    if *has_srgb {
                        file = with_srgb(&file);
                    }
                    let name = all.len().to_string();
                    folder = folder.with(&name, &file);
                    let wanted = first.or(second).or(*third).or(fourth).unwrap_or(own);
                    // A profile that can be used goes along, and nothing is lost of it.
                    let is_sound =
                        second.is_some() || (icc.is_none() && cicp != Some([9, 16, 0, 1]));
                    all.push((name, wanted, cicp, icc.filter(|_| second.is_some()), is_sound));
                }
            }
        }
    }
    assert_eq!(all.len(), 200);
    let ways = [
        ("png", ""),
        ("jpg", ""),
        ("png", r#","srgb":true"#),
        ("jpg", r#","srgb":true"#),
        ("png", r#","strip":true"#),
    ];
    let job =
        |from: &str, to: &str, more: &str| format!(r#"{{"input":"{from}","output":"{to}"{more}}}"#);
    let (mut first, mut second) = (Vec::new(), Vec::new());
    for (name, ..) in &all {
        first.push(job(name, &format!("{name}.ppm"), ""));
        for (number, (kind, more)) in ways.iter().enumerate() {
            let quality = if *kind == "jpg" { r#","quality":100"# } else { "" };
            let by = format!("{name}-{number}.{kind}");
            first.push(job(name, &by, &format!("{more}{quality}")));
            second.push(job(&by, &format!("{by}.ppm"), ""));
        }
    }
    let ask_all =
        |jobs: &[String]| codes(&ask(&folder, &format!(r#"{{"jobs":[{}]}}"#, jobs.join(","))).0);
    let told = ask_all(&first);
    for ((name, .., is_sound), told) in all.iter().zip(told.chunks(1 + ways.len())) {
        for told in told {
            let count = told.matches("profile_").count();
            assert!(told.starts_with("ok") && count <= 1, "{name}: {told}");
            assert!(!is_sound || count == 0, "{name}: nothing was lost, and it is told: {told}");
        }
    }
    assert!(ask_all(&second).iter().all(|told| told.starts_with("ok")));
    for (name, wanted, cicp, icc, _) in &all {
        let is_near = |file: &str, most: u8| {
            let own = tail(&folder.read(file), 3).to_vec();
            let is_near = own.iter().zip(wanted).all(|(own, wanted)| own.abs_diff(*wanted) <= most);
            assert!(is_near, "{file}, {cicp:?}, {:?}: {own:?} for {wanted:?}", icc.map(Vec::len));
        };
        is_near(&format!("{name}.ppm"), 1);
        for (number, (kind, _)) in ways.iter().enumerate() {
            // A JPEG is not exact, and a level of it may become two in other colours.
            is_near(&format!("{name}-{number}.{kind}.ppm"), if *kind == "jpg" { 4 } else { 1 });
        }
        // A PNG keeps every word that can be used, for programs that know only some.
        let png = folder.read(&format!("{name}-0.png"));
        let info = paranoid_png::probe(&png, paranoid_png::Limits::default()).unwrap();
        assert_eq!(info.cicp, *cicp, "{name}");
        assert!(icc.is_none() || info.icc.as_ref() == *icc, "{name}: its profile is gone");
    }
}

#[test]
fn a_cameras_word_for_adobes_colours_counts() {
    use paranoid_topng::Facts;
    let exif = ADOBE_BY_EXIF;
    let facts = Facts { exif: Some(exif), ..Facts::default() };
    let folder = Folder::new().with("a.png", &png(&VIVID.0, 3, &facts));
    let jobs = r#"{"jobs":[{"input":"a.png","output":"a.pam","strip":true},{"input":"a.png","output":"b.png"},
        {"input":"a.png","output":"c.png","srgb":true}]}"#;
    let (answer, _) = ask(&folder, jobs);
    assert_eq!(codes(&answer), ["ok"; 3], "{answer}");
    assert_eq!(tail(&folder.read("a.pam"), 6), [227, 100, 42, 255, 255, 255]);
    let probe = |name: &str| {
        paranoid_png::probe(&folder.read(name), paranoid_png::Limits::default()).unwrap()
    };
    // What only EXIF said, a PNG says so that every program knows it.
    assert_eq!((probe("b.png").gamma, probe("b.png").exif), (Some(45_470), Some(exif.to_vec())));
    let made = probe("c.png");
    assert_eq!((made.gamma, made.srgb), (None, Some(0)));
    assert!(made.exif.unwrap().windows(3).any(|own| own == b"R98"));
}

#[test]
fn colours_are_made_before_anything_is_put_behind() {
    use paranoid_topng::Facts;
    let p3 = profile("DisplayP3-v4.icc");
    let facts = Facts { icc: Some(&p3), ..Facts::default() };
    // Half of a colour, and a vivid one that nobody sees.
    let samples = [200, 100, 50, 128, 0, 255, 0, 0];
    let folder = Folder::new().with("a.png", &png(&samples, 4, &facts));
    let jobs = r##"{"jobs":[{"input":"a.png","output":"a.ppm","background":"#00ff00"},
        {"input":"a.png","output":"a.pam","strict":true}]}"##;
    let (answer, _) = ask(&folder, jobs);
    assert_eq!(codes(&answer), ["ok alpha_flattened", "ok"], "{answer}");
    // Half of it as sRGB has it, and the rest of the green as it was asked for.
    let [red, green, blue, ..] = VIVID.1;
    let half = |own: u8, behind: u32| {
        u8::try_from((u32::from(own) * 128 + behind * 127 + 127) / 255).unwrap()
    };
    let wanted = [half(red, 0), half(green, 255), half(blue, 0), 0, 255, 0];
    assert_eq!(tail(&folder.read("a.ppm"), 6), wanted);
}

/// A profile of greys says nothing of colours.
#[test]
fn a_profile_of_another_kind_is_not_used() {
    use paranoid_topng::Facts;
    let (grey, p3) = (profile("grey-lab.icc"), profile("DisplayP3-v4.icc"));
    let folder = Folder::new()
        .with("a.png", &png(&VIVID.0, 3, &Facts { icc: Some(&grey), ..Facts::default() }))
        .with("b.png", &png(&[9, 200], 1, &Facts { icc: Some(&p3), ..Facts::default() }));
    let jobs =
        r#"{"jobs":[{"input":"a.png","output":"a.ppm"},{"input":"b.png","output":"b.ppm"}]}"#;
    let (answer, _) = ask(&folder, jobs);
    assert_eq!(codes(&answer), ["ok profile_dropped", "ok"], "{answer}");
    assert_eq!(tail(&folder.read("a.ppm"), 6), VIVID.0);
    assert_eq!(tail(&folder.read("b.ppm"), 6), [9, 9, 9, 200, 200, 200]);
}
