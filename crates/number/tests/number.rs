//! What can only be seen without a formula. The formulas are judged in `crates/calc`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use para_number::{Error, Value, Work};

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn text(value: &Value) -> String {
    value.decimal_text(&mut Work::default()).unwrap().text
}

#[test]
fn a_long_chain_of_answers_stays_right() {
    // The root of 2 more than itself, again and again, comes ever closer to 2.
    let work = &mut Work::default();
    let two = Value::from(2);
    let mut last = two.square_root(work).unwrap();
    for _ in 0..1000 {
        last = last.plus(&two, work).unwrap().square_root(work).unwrap();
    }
    assert_eq!(text(&last), "2");
}

#[test]
fn an_answer_used_twice_each_time_costs_no_more() {
    let work = &mut Work::default();
    let mut last = Value::from(2).square_root(work).unwrap().plus(&Value::pi(), work).unwrap();
    for _ in 0..40 {
        last = last.plus(&last, work).unwrap();
    }
    // (sqrt(2) + pi) * 2^40, by GNU bc.
    assert_eq!(text(&last), "5009161908345.3742959");
}

#[test]
fn work_ends_when_it_is_spent_or_nobody_waits() {
    let large = Value::from(1_000_000).factorial(&mut Work::default()).unwrap();
    assert_eq!(large.decimal_text(&mut Work::new(10_000)), Err(Error::TooMuchWork));
    let stop = Arc::new(AtomicBool::new(true));
    assert_eq!(large.decimal_text(&mut Work::default().stopped_by(stop)), Err(Error::Stopped));
}
