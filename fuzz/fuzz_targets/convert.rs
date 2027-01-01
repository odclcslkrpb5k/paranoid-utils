#![no_main]
//! Pictures, by any decoder, through all that is done to them, into each format, and read again.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| para_convert::exercise::convert(data));
