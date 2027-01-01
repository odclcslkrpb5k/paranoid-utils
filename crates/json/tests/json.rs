//! para-json from outside: by tables, by properties, and by another reader of JSON.
#![expect(clippy::unwrap_used, reason = "helpers of tests, whose failure is the test's")]

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};

use para_json::{Error, Kind, Limits, Object, Value, parse};
use proptest::collection::vec;
use proptest::prelude::*;

fn read(text: &str) -> Result<Value, Error> {
    parse(text.as_bytes(), Limits::default())
}

fn kind(text: &str) -> Kind {
    read(text).unwrap_err().kind
}

#[test]
fn what_is_read_is_written_the_same() {
    for text in [
        "null",
        "true",
        "false",
        "0",
        "-0",
        "1.50",
        "1e5",
        "1E+05",
        "-0.0e-00",
        "123456789012345678901234567890.1",
        r#""""#,
        r#""a\"\\\n\r\t\u0000\u007f\u009f é 😀""#,
        "[]",
        "{}",
        r#"[1,[],{},"x"]"#,
        r#"{"b":1,"a":{"b":[null]},"":0}"#,
    ] {
        assert_eq!(read(text).unwrap().to_string(), text);
    }
}

#[test]
fn every_control_character_is_escaped_and_reads_back() {
    for c in (0..0xa0).filter_map(char::from_u32).filter(|c| c.is_control()) {
        let text = Value::from(String::from(c)).to_string();
        assert!(!text.contains(c), "{text:?}");
        assert_eq!(read(&text).unwrap(), Value::from(String::from(c)));
    }
}

#[test]
fn escapes_stand_for_characters() {
    let text = r#""\/\b\f\u0041\u00e9\uD83D\ude00""#;
    assert_eq!(read(text).unwrap(), Value::from("/\u{8}\u{c}Aé😀"));
}

#[test]
fn space_and_a_byte_order_mark_mean_nothing() {
    let text = "\u{feff} \t\r\n{ \"a\" : [ 1 , 2 ] , \"b\" : { } } \n";
    assert_eq!(read(text).unwrap().to_string(), r#"{"a":[1,2],"b":{}}"#);
    assert_eq!(kind("\u{feff}\u{feff}1"), Kind::Expected("a value"));
    assert_eq!(kind("\u{a0}1"), Kind::Expected("a value"));
}

#[test]
fn each_fault_is_named() {
    for (text, wanted) in [
        ("", Kind::Empty),
        (" \n", Kind::Empty),
        ("{", Kind::Ended),
        ("[1", Kind::Ended),
        ("[1,", Kind::Ended),
        (r#"{"a""#, Kind::Ended),
        (r#"{"a":"#, Kind::Ended),
        ("\"a", Kind::Ended),
        ("\"\\", Kind::Ended),
        ("[1,]", Kind::Expected("a value")),
        ("tru", Kind::Expected("a value")),
        ("NaN", Kind::Expected("a value")),
        ("'a'", Kind::Expected("a value")),
        ("[1 2]", Kind::Expected("a comma or a closing bracket")),
        ("{a:1}", Kind::Expected("a member's name in double quotes")),
        (r#"{"a":1,}"#, Kind::Expected("a member's name in double quotes")),
        (r#"{"a" 1}"#, Kind::Expected("a colon")),
        (r#"{"a":1 "b":2}"#, Kind::Expected("a comma or a closing brace")),
        ("1 2", Kind::Trailing),
        ("truex", Kind::Trailing),
        ("{}{}", Kind::Trailing),
        ("01", Kind::BadNumber),
        ("-", Kind::BadNumber),
        ("-01", Kind::BadNumber),
        ("1.", Kind::BadNumber),
        ("1.e1", Kind::BadNumber),
        ("1e", Kind::BadNumber),
        ("1e+", Kind::BadNumber),
        ("1e-+1", Kind::BadNumber),
        (r#""\x""#, Kind::BadEscape),
        (r#""\u12g4""#, Kind::BadEscape),
        (r#""\u+123""#, Kind::BadEscape),
        (r#""\u12é""#, Kind::BadEscape),
        (r#""\ud800""#, Kind::HalfPair),
        (r#""\ud800\n""#, Kind::HalfPair),
        (r#""\ud800\ud800""#, Kind::HalfPair),
        (r#""\udc00""#, Kind::HalfPair),
        ("\"\n\"", Kind::Control),
        ("\"\u{1f}\"", Kind::Control),
        (r#"{"a":1,"\u0061":2}"#, Kind::Repeated),
    ] {
        assert_eq!(kind(text), wanted, "{text:?}");
    }
    assert_eq!(parse(b"\"\xff\"", Limits::default()).unwrap_err().kind, Kind::NotUtf8);
}

#[test]
fn a_fault_says_where_it_is() {
    for (text, line, column) in [
        ("", 1, 1),
        ("{not", 1, 2),
        ("{\n  \"é\": 1,\n  \"b\": x}", 3, 8),
        ("[1,\n\n 01]", 3, 2),
        (r#"{"a":1,"a":2}"#, 1, 8),
        (r#"["é\x"]"#, 1, 4),
        ("\u{feff}x", 1, 1),
        ("[1", 1, 3),
    ] {
        let error = read(text).unwrap_err();
        assert_eq!((error.line, error.column), (line, column), "{text:?}");
    }
    let error = parse(b"[\n \"\xc3\xa9\xff\"]", Limits::default()).unwrap_err();
    assert_eq!((error.kind, error.line, error.column), (Kind::NotUtf8, 2, 4));
}

/// Each limit alone, with the others out of the way: a text just within it, and one just past.
#[test]
fn limits_hold_at_their_edge() {
    let none = Limits { bytes: usize::MAX, depth: usize::MAX, values: usize::MAX };
    let try_it = |text: &str, limits| parse(text.as_bytes(), limits).map_err(|error| error.kind);
    for (within, past, limits, wanted) in [
        ("[10]", "[100]", Limits { bytes: 4, ..none }, Kind::TooLong),
        ("[{},[]]", "[[[]]]", Limits { depth: 2, ..none }, Kind::TooDeep),
        // A name counts as a value does.
        (r#"{"a":1,"b":2}"#, r#"{"a":1,"b":[0]}"#, Limits { values: 5, ..none }, Kind::TooMany),
    ] {
        assert!(try_it(within, limits).is_ok(), "{within}");
        assert_eq!(try_it(past, limits), Err(wanted), "{past}");
    }
    let deep = "[".repeat(1 << 20);
    assert_eq!(kind(&deep), Kind::TooDeep);
}

#[test]
fn only_a_whole_number_is_a_count() {
    for (text, wanted) in [
        ("0", Some(0)),
        ("85", Some(85)),
        ("18446744073709551615", Some(u64::MAX)),
        ("18446744073709551616", None),
        ("-1", None),
        ("-0", None),
        ("1.0", None),
        ("1e2", None),
    ] {
        let Value::Number(number) = read(text).unwrap() else { panic!("{text}") };
        assert_eq!(number.as_u64(), wanted, "{text}");
        assert_eq!(number.as_str(), text);
    }
}

#[test]
fn an_object_is_built_in_order_and_names_each_member_once() {
    let mut object = Object::new().with("b", true).with("a", 7_u32).with("none", None::<u64>);
    object.set("b", vec![Value::from("x"), Value::from(Object::new())]);
    assert_eq!(object.to_string(), r#"{"b":["x",{}],"a":7,"none":null}"#);
    assert_eq!(object.get("a"), Some(&Value::from(7_u64)));
    assert_eq!(object.get("c"), None);
    assert_eq!(object.iter().count(), 3);
}

#[test]
fn errors_read_as_sentences() {
    let said = read("[1,]").unwrap_err().to_string();
    assert_eq!(said, "expected a value (line 1, column 4)");
    let kinds = [
        Kind::Empty,
        Kind::Ended,
        Kind::Trailing,
        Kind::BadNumber,
        Kind::BadEscape,
        Kind::HalfPair,
        Kind::Control,
        Kind::Repeated,
        Kind::NotUtf8,
        Kind::TooLong,
        Kind::TooDeep,
        Kind::TooMany,
    ];
    let mut texts: Vec<String> = kinds.iter().map(ToString::to_string).collect();
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), kinds.len());
    assert!(texts.iter().all(|text| !text.is_empty()));
}

/// Any value there can be, not very large.
fn any_value() -> impl Strategy<Value = Value> {
    let number = "-?(0|[1-9][0-9]{0,20})(\\.[0-9]{1,4})?([eE][+-]?[0-9]{1,3})?"
        .prop_map(|text| read(&text).unwrap());
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        number,
        any::<String>().prop_map(Value::from),
    ];
    leaf.prop_recursive(6, 64, 8, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..8).prop_map(Value::Array),
            vec((any::<String>(), inner), 0..8).prop_map(|members| {
                let mut object = Object::new();
                for (name, value) in members {
                    object.set(&name, value);
                }
                Value::Object(object)
            }),
        ]
    })
}

/// Pieces of JSON and of what nearly is, joined by lot.
fn nearly_json() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "{",
        "}",
        "[",
        "]",
        ",",
        ":",
        "\"a\":",
        "\"b\":",
        "\"a\"",
        "\"\\u00e9\"",
        "\"\\ud83d\\ude00\"",
        "\"\\ud800\"",
        "\"\\x\"",
        "0",
        "-1.5e3",
        "01",
        "1.",
        "-",
        "null",
        "true",
        "nul",
        "NaN",
        " ",
        "\n",
        "\u{feff}",
        "\u{a0}",
        "\"\t\"",
        "\"",
        "é",
    ]);
    prop_oneof![
        vec(piece.clone(), 0..12).prop_map(|pieces| pieces.concat()),
        // A whole document with one piece put into it.
        (any_value(), piece, any::<prop::sample::Index>()).prop_map(|(value, piece, at)| {
            let mut text = value.to_string();
            let places: Vec<usize> = text.char_indices().map(|(place, _)| place).collect();
            text.insert_str(*at.get(&places), piece);
            text
        }),
    ]
}

fn hexadecimal(text: &str) -> String {
    text.bytes().fold(String::new(), |mut all, byte| {
        write!(all, "{byte:02x}").unwrap();
        all
    })
}

/// How many of `texts` were read, once Python has agreed about every one of them.
fn judged(texts: &[String]) -> usize {
    let mut all_ours = Vec::new();
    let mut lines = String::new();
    for text in texts {
        let ours = read(text).map_or("refused".to_owned(), |value| hexadecimal(&value.to_string()));
        writeln!(lines, "{} {ours}", hexadecimal(text)).unwrap();
        all_ours.push(ours);
    }
    let mut judge = Command::new("python3")
        .args(["-I", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/judge.py")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to_judge = judge.stdin.take().unwrap();
    let writing = std::thread::spawn(move || to_judge.write_all(lines.as_bytes()).unwrap());
    let output = judge.wait_with_output().unwrap();
    writing.join().unwrap();
    assert!(output.status.success());
    let said = String::from_utf8(output.stdout).unwrap();
    assert_eq!(said.lines().count(), texts.len());
    for (text, verdict) in texts.iter().zip(said.lines()) {
        assert_eq!(verdict, "same", "{text:?}");
    }
    all_ours.iter().filter(|ours| *ours != "refused").count()
}

/// The texts judged at once: starting Python costs more than judging hundreds.
const BATCH: usize = 400;

proptest! {
    #[test]
    fn what_is_written_reads_back(value in any_value()) {
        prop_assert_eq!(read(&value.to_string()).unwrap(), value);
    }

    #[test]
    fn any_bytes_end_in_a_value_or_an_error(bytes in vec(any::<u8>(), 0..64)) {
        if let Ok(value) = parse(&bytes, Limits::default()) {
            prop_assert_eq!(read(&value.to_string()).unwrap(), value);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { max_shrink_iters: 200, ..ProptestConfig::with_cases(25) })]

    #[test]
    fn python_reads_and_refuses_the_same(
        // Every text has something before it, as the judge splits at spaces.
        texts in vec(nearly_json().prop_filter("empty", |text| !text.is_empty()), BATCH)
    ) {
        let read_some = judged(&texts);
        // Were all refused, or none, nothing would have been judged.
        prop_assert!(read_some > BATCH / 50 && read_some < BATCH, "{}", read_some);
    }
}
