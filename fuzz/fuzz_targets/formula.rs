#![no_main]
//! para-calc: any text ends in an answer or a reason, soon, and what the history shows comes to the same again.
use libfuzzer_sys::fuzz_target;
use para_calc::{MOST_BYTES, answer};
use para_number::{Value, Work};

/// A tenth of a second or so, a sixteenth of what the window allows, so that many formulas are tried.
const UNITS: u64 = 1 << 26;

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let last = Value::pi();
    match answer(&text, Some(&last), &mut Work::new(UNITS)) {
        Ok(first) => {
            if first.formula.len() <= MOST_BYTES {
                // Twice the room, as the units that were put in have to be read.
                let again = answer(&first.formula, Some(&last), &mut Work::new(UNITS * 2)).unwrap();
                assert_eq!((again.text, again.is_exact), (first.text.clone(), first.is_exact));
            }
            // Its digits can go into another formula.
            answer(&first.text, None, &mut Work::new(UNITS * 2)).unwrap();
        }
        Err(fault) => {
            assert!(text.get(fault.at).is_some() && !fault.message.is_empty());
        }
    }
});
