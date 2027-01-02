#![no_main]
//! Colour profiles, and the colours they make.
use libfuzzer_sys::fuzz_target;
use para_color::{Converter, Profile};

fuzz_target!(|data: &[u8]| {
    // The pixels are the same each time, as the profile is what is odd.
    let Ok(profile) = Profile::read(data) else { return };
    let mut converter = Converter::new(&profile, 255).expect("memory for tables of 256 numbers");
    for own in (0..=255).step_by(5) {
        for pixel in [[own; 4], [own, 255 - own, 128, 0], [0, own, 255, own]] {
            assert!(converter.convert(pixel).iter().all(|own| *own <= 255), "more than white");
        }
    }
});
