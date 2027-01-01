#![no_main]
//! What the confined half says to the other: questions and reports.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| para_convert::exercise::talk(data));
