#![no_main]
//! Colour profiles, and the colours they make.
use libfuzzer_sys::fuzz_target;
use para_color::{Converter, Profile, Transfer};

fn try_out(profile: &Profile, most: u16) {
    let mut converter = Converter::new(profile, most).expect("memory for the tables");
    // The pixels are the same each time, as the profile is what is odd.
    for step in 0..=51 {
        let own = most / 51 * step;
        for pixel in [[own; 4], [own, most - own, most / 2, 0], [0, own, most, own]] {
            assert!(converter.convert(pixel).iter().all(|own| *own <= most), "more than white");
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(profile) = Profile::read(data) {
        try_out(&profile, 255);
        // These take longer, and one in some sixty is enough.
        if data.len() % 64 == 0 {
            try_out(&profile, 65_535);
            Converter::is_srgb(&profile).expect("memory for the tables");
        }
    }
    // The same bytes as colours, and how light is stored.
    if let Some((numbers, [power, ..])) = data.split_first_chunk::<8>() {
        let [a, b, c, d, e, f, g, h] = numbers.map(|own| f64::from(own) / 255.0);
        let transfer = Transfer::Power(f64::from(*power) / 64.0);
        if let Some(profile) = Profile::of_primaries([[a, b], [c, d], [e, f], [g, h]], transfer) {
            try_out(&profile, 255);
        }
    }
});
