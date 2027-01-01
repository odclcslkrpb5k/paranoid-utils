#![no_main]
//! Font files, as the half that is not confined reads them.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| para_convert::exercise::fonts(data));
