//! Formulas and their answers: what docs/para-calc.md promises, and Python's word on thousands more.
#![expect(clippy::unwrap_used, reason = "helpers of tests, whose failure is the test's")]

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use para_calc::{Fault, MOST_BYTES, answer};
use para_number::Work;
use proptest::prelude::*;

/// As it is shown, with the sign for what is rounded.
fn shown(formula: &str) -> Result<String, Fault> {
    let answer = answer(formula, None, &mut Work::default())?;
    Ok(format!("{}{}", if answer.is_exact { "" } else { "≈ " }, answer.text))
}

fn all(cases: &[(&str, &str)]) {
    for (formula, expected) in cases {
        assert_eq!(shown(formula).as_deref(), Ok(*expected), "{formula}");
    }
}

/// Each with a part of the reason, and what of the formula is to blame.
fn refused(cases: &[(&str, &str, &str)]) {
    for (formula, reason, part) in cases {
        let fault = shown(formula).unwrap_err();
        assert!(fault.message.contains(reason), "{formula}: {}", fault.message);
        assert_eq!(formula.get(fault.at), Some(*part), "{formula}");
    }
}

#[test]
fn numbers_are_read_as_people_write_them() {
    all(&[
        ("12", "12"),
        (".5", "0.5"),
        ("5.", "5"),
        ("1e-6", "0.000001"),
        ("2E3", "2000"),
        ("2e+1", "20"),
        ("2e\u{2212}1", "0.2"),
        ("0xff + 0XFF", "510"),
        ("0b101", "5"),
        ("0o17", "15"),
        ("1,234.5", "1234.5"),
        ("(1,234,567)", "1234567"),
        ("2 + 2 =", "4"),
        ("PI rad", "180°"),
    ]);
    refused(&[
        ("1,5", "thousands", "1,5"),
        ("1234,567", "thousands", "1234,567"),
        ("0,500 * 2", "thousands", "0,500"),
        ("012,345", "thousands", "012,345"),
        ("1.2.3", "second point", "."),
        ("1 + .", "without digits", "."),
        ("0b12", "base 2", "0b12"),
        ("0x", "base 16", "0x"),
        ("1e99999999999999999999", "too large", "1e99999999999999999999"),
        ("5 € 3", "no meaning", "€"),
        ("2 * foo", "foo is not a name", "foo"),
    ]);
}

#[test]
fn operators_bind_as_in_mathematics() {
    all(&[
        ("1 + 2 * 3", "7"),
        ("-2^2", "-4"),
        ("2^3^2", "512"),
        ("2^-2", "0.25"),
        ("2^-2^2", "0.0625"),
        ("2 - -3", "5"),
        ("8 / 4 / 2", "1"),
        ("10 - 3 - 2", "5"),
        ("2^3!", "64"),
        ("-3!", "-6"),
        ("(3!)!", "720"),
        ("2 ** 3", "8"),
        ("6 × 7 ÷ 2 − 1 · 1 ⋅ 1", "20"),
        ("√(16)", "4"),
        ("17 mod 5", "2"),
        ("-7 mod 3", "2"),
        ("7 mod -3", "-2"),
        ("5.5 mod 1.5", "1"),
        ("0^0", "1"),
    ]);
}

#[test]
fn percentages_are_of_what_comes_before() {
    all(&[
        ("200 + 10%", "220"),
        ("200 - 10% - 10%", "162"),
        ("200 + 5 * 10%", "200.5"),
        ("200 + (10%)", "200.1"),
        ("200 * 10%", "20"),
        ("10% + 5%", "0.15"),
        ("-10%", "-0.1"),
    ]);
    refused(&[
        ("7 % 3", "7 mod 3", "7 %"),
        ("7 % -3", "7 mod 3", "7 %"),
        ("7%(3)", "mod", "7%(3)"),
    ]);
    all(&[("7% - 3", "-2.93"), ("7%-3", "-2.93")]);
}

#[test]
fn what_is_read_two_ways_is_refused() {
    all(&[
        ("2(3+4)", "14"),
        ("(1+1)(2+1)", "6"),
        ("2sqrt(16)", "8"),
        ("3(2)^2", "12"),
        ("(2^3)(2)", "16"),
        ("2(3)/4", "1.5"),
    ]);
    refused(&[
        ("1/2pi", "1/(2*pi) or (1/2)*pi", "1/2pi"),
        ("1 + 6/2(1+2)", "6/(2*(1+2)) or (6/2)*(1+2)", "6/2(1+2)"),
        ("1/-2pi", "two ways", "1/-2pi"),
        ("7 mod 2(3)", "two ways", "7 mod 2(3)"),
        ("2^3(4)", "two ways", "2^3(4)"),
        ("2 3", "operator is missing", "3"),
        ("3!!", "twice", "!"),
    ]);
}

#[test]
fn a_formula_that_is_not_whole_is_told_where() {
    refused(&[
        ("", "missing", ""),
        ("1 +", "missing", ""),
        ("(1 + 2", "never closed", "("),
        ("sin(1", "never closed", "("),
        ("1 + 2)", "never opened", ")"),
        ("()", "missing", ""),
        ("sqrt 2", "parentheses", "sqrt"),
        ("sin(1, 2)", "one number", "sin(1, 2)"),
        ("sin(pi rad + 1)", "", "+"),
        ("pi rad / 2", "", "/"),
        ("  1/0  ", "zero", "0"),
        ("ans + 1", "no answer yet", "ans"),
    ]);
}

#[test]
fn angles_are_degrees_and_say_so() {
    all(&[
        ("sin(30)", "0.5"),
        ("cos(60°)", "0.5"),
        ("tan(45 deg)", "1"),
        ("sin(pi/6 rad)", "0.5"),
        ("sin(pi rad)", "0"),
        ("sin(-30)", "-0.5"),
        ("sin(360000000000000000000030)", "0.5"),
        ("asin(0.5)", "30°"),
        ("(acos(0))", "90°"),
        ("atan(1)", "45°"),
        ("atan(1) + 1", "46"),
        ("30° + (pi/6 rad)", "60"),
        ("sin(30°) rad", "≈ 28.647889756541160438°"),
        ("45 deg", "45°"),
        ("sin(1)", "≈ 0.017452406437283512819"),
        ("sin(1 rad)", "≈ 0.84147098480789650665"),
    ]);
    for (typed, understood) in [
        ("sin(30)", "sin(30°)"),
        ("sin(30 deg)", "sin(30 deg)"),
        ("sin(pi/6 rad)", "sin(pi/6 rad)"),
        ("2 cos(10+20) =", "2 cos(10+20 deg)"),
        ("sin(asin(0.5))", "sin(asin(0.5)°)"),
        ("sin(cos(0))", "sin(cos(0°)°)"),
        ("tan((45))", "tan((45)°)"),
        ("sin(200 + 10%)", "sin(200 + 10% deg)"),
    ] {
        let answer = answer(typed, None, &mut Work::default()).unwrap();
        assert_eq!(answer.formula, understood);
        // And it is understood the same again.
        let again = self::answer(understood, None, &mut Work::default()).unwrap();
        assert_eq!((again.formula, again.text), (understood.to_owned(), answer.text));
    }
    refused(&[
        ("1 + tan(90)", "right angle", "tan(90)"),
        ("asin(2)", "-1 to 1", "asin(2)"),
        ("sin(30° + pi/6 rad)", "part of this is in degrees", "30° + pi/6 rad"),
        ("asin(0.5) + pi/6 rad", "part of this is in degrees", "asin(0.5) + pi/6 rad"),
        ("(pi rad) rad", "part of this is in degrees", "(pi rad) rad"),
        ("2 max(1, 5°) rad", "part of this is in degrees", "2 max(1, 5°) rad"),
        ("asin(pi)^0", "-1 to 1", "asin(pi)"),
    ]);
}

#[test]
fn functions_do_what_they_are_called() {
    all(&[
        ("sqrt(0.25)", "0.5"),
        ("cbrt(-27)", "-3"),
        ("abs(-3) + abs(3)", "6"),
        ("round(2.5)", "3"),
        ("round(-2.5)", "-3"),
        ("round(sqrt(2))", "1"),
        ("round(-sqrt(2))", "-1"),
        ("floor(-0.5)", "-1"),
        ("ceil(-0.5)", "0"),
        ("floor(-pi)", "-4"),
        ("min(3, 1, 2)", "1"),
        ("max(3, 22/7, pi)", "≈ 3.1428571428571428571"),
        ("ln(e^2)", "2"),
        ("log(0.001)", "-3"),
        ("log2(1024)", "10"),
        ("log(sqrt(10))", "0.5"),
        ("exp(0)", "1"),
        ("exp(ln(3))", "3"),
    ]);
    refused(&[
        ("sqrt(-1)", "square root", "sqrt(-1)"),
        ("2 + ln(0)", "logarithm", "ln(0)"),
        ("(-8)^(1/3)", "cbrt", "(-8)^(1/3)"),
        ("0^-1", "zero", "0^-1"),
        ("2.5!", "factorial", "2.5!"),
    ]);
}

#[test]
fn what_is_exact_is_exact_and_the_rest_is_marked() {
    all(&[
        ("0.1 + 0.2", "0.3"),
        ("1/3 * 3", "1"),
        ("1/3", "≈ 0.33333333333333333333"),
        ("2/3", "≈ 0.66666666666666666667"),
        ("sqrt(2)", "≈ 1.4142135623730950488"),
        ("sqrt(2)^2", "2"),
        ("sqrt(2) * sqrt(2)", "2"),
        ("8^(1/3)", "2"),
        ("2^100", "≈ 1.2676506002282294015e30"),
        ("2^99", "633825300114114700748351602688"),
        ("1e40", "1e40"),
        ("1/2^20", "9.5367431640625e-7"),
        ("sqrt(2)*sqrt(3) - sqrt(6)", "≈ 0"),
        ("0/pi", "0"),
        // All but a few bits of the first try are lost.
        ("(1e30 + sqrt(2)) - 1e30", "≈ 1.4142135623730950488"),
        // Near the end of what is tried.
        ("(ln(7) + 10^1180) - 10^1180", "≈ 1.9459101490553133051"),
        // Rounded to 20 digits without first taking it for 1.
        ("cos(62e-10)", "≈ 0.99999999999999999999"),
        ("9999999999999999999.9999 + 1e-30*sqrt(2)", "≈ 10000000000000000000"),
    ]);
    refused(&[
        ("1/(sqrt(2)*sqrt(3) - sqrt(6))", "zero", "(sqrt(2)*sqrt(3) - sqrt(6))"),
        ("(ln(7) + 10^1214) - 10^1214", "", "(ln(7) + 10^1214) - 10^1214"),
        ("1/(1/3 - 1/3)", "zero", "(1/3 - 1/3)"),
    ]);
}

#[test]
fn large_numbers_are_worked_out_or_refused() {
    all(&[
        ("9^9^9", "≈ 4.2812477317574704804e369693099"),
        ("4.2812477317574704804e369693099", "≈ 4.2812477317574704804e369693099"),
        ("1000000!", "≈ 8.2639316883312400624e5565708"),
        ("5901! / 5900!", "≈ 5901"),
        ("1.000001^1000000", "≈ 2.7182804693193768838"),
        ("(1 + 1e-30)^1e30", "≈ 2.7182818284590452354"),
        ("sin(1e400 rad)", "≈ -0.99853823198309772292"),
        ("1e-400 * 1e400", "1"),
    ]);
    refused(&[
        ("9^9^9^9", "too large", "9^9^9^9"),
        ("1000001!", "too large", "1000001!"),
        ("exp(-1e20)", "too close to zero", "exp(-1e20)"),
        ("2^-(9^9^9)", "too", "2^-(9^9^9)"),
    ]);
}

#[test]
fn deep_and_long_formulas_end_in_an_answer() {
    let nested = |depth: usize| [&"(".repeat(depth), "1", &")".repeat(depth)].concat();
    assert_eq!(shown(&nested(100)).unwrap(), "1");
    // What the history shows of an angle is no deeper.
    let angle = [&"(".repeat(99), "sin(1+1)", &")".repeat(99)].concat();
    let first = answer(&angle, None, &mut Work::default()).unwrap();
    assert_eq!(shown(&first.formula).unwrap(), format!("≈ {}", first.text));
    assert!(shown(&nested(101)).unwrap_err().message.contains("too deep"));
    for deep in [["-".repeat(4000), "1".into()].concat(), ["2^".repeat(2000), "1".into()].concat()]
    {
        assert!(shown(&deep).unwrap_err().message.contains("too deep"));
    }
    let long = ["1", &"+1".repeat(2047)].concat();
    assert_eq!(shown(&long).unwrap(), "2048");
    assert_eq!(shown(&"1".repeat(MOST_BYTES + 1)).unwrap_err().message, "this is too long");
}

#[test]
fn nothing_takes_long() {
    // Each once took up to half a minute: what costs little a step was charged less.
    let many =
        |part: &str| [part, &["+", part].concat().repeat(4000 / (part.len() + 1) - 1)].concat();
    let formulas = [
        ["1000000!", &"/1000000!".repeat(450)].concat(),
        "1000000!-1000000!+1000000!-1000000!".to_owned(),
        many("log2(2^65535)"),
        many("log(10^19700)"),
        many("10^19000 mod 7^23000"),
        ["pi", &"+1.1%".repeat(800)].concat(),
        many("exp(sin(7)+ln(3))"),
    ];
    for formula in formulas {
        let start = Instant::now();
        drop(shown(&formula));
        assert!(start.elapsed() < LONGEST, "{formula:.40} took {:?}", start.elapsed());
    }
}

/// Of one answer, in a test, which is built to be slower, on a machine that does much else.
const LONGEST: Duration = Duration::from_secs(20);

#[test]
fn the_last_answer_has_nothing_rounded_off() {
    let work = &mut Work::default();
    let third = answer("1/3", None, work).unwrap();
    assert_eq!(answer("ans * 3", Some(&third.value), work).unwrap().text, "1");
    assert_eq!(
        answer("0.33333333333333333333 * 3", None, work).unwrap().text,
        "0.99999999999999999999"
    );
}

const JUDGED: &str = "1500";

/// Another seed each day would fail on days nobody changed anything.
const SEEDS: [&str; 2] = ["1", "2"];

#[test]
fn python_comes_to_the_same() {
    for seed in SEEDS {
        let judge = |what: &str| {
            let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/judge.py");
            let mut judge = Command::new("python3");
            judge.args(["-I", script, what, seed, JUDGED]).stdout(Stdio::piped());
            judge
        };
        let formulas = String::from_utf8(judge("make").output().unwrap().stdout).unwrap();
        let mut ours = String::new();
        for formula in formulas.lines() {
            let said = match answer(formula, None, &mut Work::default()) {
                Ok(answer) => {
                    [if answer.is_exact { "=" } else { "~" }, "\t", &answer.text].concat()
                }
                Err(fault) => ["!\t", &fault.message].concat(),
            };
            ours.extend([formula, "\t", &said, "\n"]);
        }
        let mut judge = judge("check").stdin(Stdio::piped()).spawn().unwrap();
        judge.stdin.take().unwrap().write_all(ours.as_bytes()).unwrap();
        let output = judge.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    }
}

proptest! {
    #[test]
    fn anything_typed_ends_in_an_answer_or_a_reason(
        words in proptest::collection::vec(
            prop_oneof![
                Just("("), Just(")"), Just("+"), Just("-"), Just("*"), Just("/"), Just("^"), Just("!"),
                Just("%"), Just("°"), Just(","), Just("2"), Just("0.5"), Just("30"), Just("pi"),
                Just("e"), Just(" rad"), Just(" mod "), Just("sin("), Just("max("), Just("sqrt("),
                Just("ln("), Just("é"), Just("€"), Just(" "),
            ],
            0..16,
        )
    ) {
        let formula = words.concat();
        let work = || Work::new(1 << 24);
        match answer(&formula, None, &mut work()) {
            Ok(first) => {
                // What the history shows of it comes to the same.
                let again = answer(&first.formula, None, &mut work()).unwrap();
                prop_assert_eq!(&again.text, &first.text);
                prop_assert_eq!(&again.formula, &first.formula);
                // And its digits can be used.
                prop_assert!(answer(&first.text, None, &mut work()).is_ok());
            }
            Err(fault) => prop_assert!(formula.get(fault.at).is_some()),
        }
    }
}
