#![no_main]
//! What people and programs ask for, as JSON and as arguments.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| para_convert::exercise::request(data));
