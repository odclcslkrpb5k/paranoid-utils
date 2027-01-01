#![no_main]
//! para-json: what is read, and written again, reads as the same.
use libfuzzer_sys::fuzz_target;
use para_json::{Limits, parse};

fuzz_target!(|data: &[u8]| {
    match parse(data, Limits::default()) {
        Ok(value) => {
            let text = value.to_string();
            assert_eq!(parse(text.as_bytes(), Limits::default()).as_ref(), Ok(&value));
            assert!(!text.contains(char::is_control), "a control character as it is");
        }
        Err(error) => assert!(error.line > 0 && error.column > 0 && !error.to_string().is_empty()),
    }
});
