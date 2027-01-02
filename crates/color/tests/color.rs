//! Colours as Little CMS has them, and what strangers may send.
#![expect(clippy::unwrap_used, reason = "a test may fail")]

use std::collections::BTreeMap;
use std::path::Path;

use para_color::{Converter, Error, Kind, PRIMARIES, Profile, Transfer};
use proptest::collection::vec;
use proptest::prelude::*;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

/// Every profile, a picture's most important kinds of them all.
const PROFILES: [(&str, Kind); 17] = [
    ("AdobeCompat-v4.icc", Kind::Rgb),
    ("CGATS001Compat-v2-micro.icc", Kind::Inks),
    ("DisplayP3-v4.icc", Kind::Rgb),
    ("both.icc", Kind::Rgb),
    ("curves.icc", Kind::Rgb),
    ("grey-lab.icc", Kind::Grey),
    ("power.icc", Kind::Rgb),
    ("sGrey-v4.icc", Kind::Grey),
    ("sRGB-v2-micro.icc", Kind::Rgb),
    ("table-dark.icc", Kind::Inks),
    ("table-measured.icc", Kind::Rgb),
    ("table-newer-inks.icc", Kind::Inks),
    ("table-newer-rgb.icc", Kind::Rgb),
    ("table-older-inks.icc", Kind::Inks),
    ("table-older-rgb.icc", Kind::Rgb),
    ("table-pale.icc", Kind::Rgb),
    ("table-xyz.icc", Kind::Rgb),
];

fn read(name: &str) -> Profile {
    Profile::read(&fixture(name)).unwrap()
}

/// A pixel, and its colour.
type Judged = ([u16; 4], [u16; 3]);

/// What Little CMS said, by profile: pixels and colours.
fn judged() -> BTreeMap<String, Vec<Judged>> {
    let mut all: BTreeMap<String, Vec<Judged>> = BTreeMap::new();
    for line in String::from_utf8(fixture("judged.txt")).unwrap().lines() {
        let (pixel, colour) = line.split_once(" = ").unwrap();
        let mut pixel = pixel.split(' ');
        let name = pixel.next().unwrap().to_owned();
        let mut own = [0; 4];
        for (own, number) in own.iter_mut().zip(pixel) {
            *own = number.parse().unwrap();
        }
        let colour: Vec<u16> = colour.split(' ').map(|number| number.parse().unwrap()).collect();
        all.entry(name).or_default().push((own, colour.try_into().unwrap()));
    }
    all
}

fn is_near(one: [u16; 3], other: [u16; 3], most: u16) -> bool {
    one.iter().zip(other).all(|(one, other)| one.abs_diff(other) <= most)
}

#[test]
fn colours_are_those_of_little_cms() {
    let judged = judged();
    assert!(judged.keys().eq(PROFILES.iter().map(|(name, _)| name)));
    for (name, kind) in PROFILES {
        let profile = read(name);
        let of = |most| Converter::new(&profile, most).unwrap();
        let (mut eight, mut sixteen) = (of(255), of(65_535));
        assert_eq!(eight.kind(), kind);
        assert_eq!(judged[name].len(), 48);
        for (pixel, wanted) in &judged[name] {
            let colour = eight.convert(*pixel);
            // Each rounds in its own way.
            assert!(is_near(colour, *wanted, 1), "{name} {pixel:?}: {colour:?} for {wanted:?}");
            // The same in 16 bits: 257 is 65535 / 255, and half a level is 128.
            let fine = sixteen.convert(pixel.map(|own| own * 257));
            assert!(is_near(fine, colour.map(|own| own * 257), 130), "{name} {pixel:?}: {fine:?}");
        }
    }
}

#[test]
fn white_is_white_and_black_is_black() {
    // Not those whose white or black is another colour, as real ones have not.
    let real = ["AdobeCompat-v4.icc", "CGATS001Compat-v2-micro.icc", "power.icc", "sGrey-v4.icc"];
    for (name, kind) in PROFILES.into_iter().filter(|(name, _)| real.contains(name)) {
        for most in [255, 65_535] {
            let profile = read(name);
            let mut converter = Converter::new(&profile, most).unwrap();
            let (white, black) = if kind == Kind::Inks { (0, most) } else { (most, 0) };
            // A paper's white is a level off, for what its table is rounded to.
            let near = if most > 255 { 300 } else { 1 };
            let of = |converter: &mut Converter<'_>, own| converter.convert([own; 4]);
            assert!(is_near(of(&mut converter, white), [most; 3], near), "{name}");
            assert!(is_near(of(&mut converter, black), [0; 3], near), "{name}");
        }
    }
}

#[test]
fn only_srgb_is_srgb() {
    for (name, _) in PROFILES {
        let is_it = ["sRGB-v2-micro.icc", "sGrey-v4.icc"].contains(&name);
        let profile = Profile::read(&fixture(name)).unwrap();
        assert_eq!(Converter::is_srgb(&profile).unwrap(), is_it, "{name}");
    }
    let is_srgb = |primaries, transfer| {
        Converter::is_srgb(&Profile::of_primaries(primaries, transfer).unwrap()).unwrap()
    };
    assert!(is_srgb(PRIMARIES, Transfer::Srgb));
    // Of all simple powers the nearest to sRGB's curve, and dark greys are still some levels off.
    assert!(!is_srgb(PRIMARIES, Transfer::Power(2.2)));
    let [red, green, _, white] = PRIMARIES;
    assert!(!is_srgb([red, green, [0.1, 0.1], white], Transfer::Srgb));
}

/// Display P3 by its primaries is what its profile says.
#[test]
fn primaries_are_as_good_as_a_profile() {
    let p3 = [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]];
    let profile = Profile::of_primaries(p3, Transfer::Srgb).unwrap();
    let mut converter = Converter::new(&profile, 255).unwrap();
    for (pixel, wanted) in &judged()["DisplayP3-v4.icc"] {
        let colour = converter.convert(*pixel);
        assert!(is_near(colour, *wanted, 1), "{pixel:?}: {colour:?} for {wanted:?}");
    }
    let nowhere = [[0.3, 0.3]; 4];
    assert!(Profile::of_primaries(nowhere, Transfer::Srgb).is_none());
    assert!(Profile::of_primaries([[0.0; 2]; 4], Transfer::Srgb).is_none());
    for power in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(Profile::of_primaries(PRIMARIES, Transfer::Power(power)).is_none());
    }
}

#[test]
fn what_srgb_does_not_reach_is_told() {
    let profile = read("DisplayP3-v4.icc");
    let mut converter = Converter::new(&profile, 255).unwrap();
    for pixel in [[128, 128, 128, 0], [255, 255, 255, 0], [0; 4], [150, 128, 120, 0]] {
        converter.convert(pixel);
    }
    assert!(!converter.is_clipped());
    converter.convert_unseen([0, 255, 0, 0]);
    assert!(!converter.is_clipped());
    converter.convert([0, 255, 0, 0]);
    assert!(converter.is_clipped());
    // Darker than black is black, and no colour.
    let dark = read("table-dark.icc");
    let mut converter = Converter::new(&dark, 255).unwrap();
    assert_eq!(converter.convert([255; 4]), [0; 3]);
    assert!(!converter.is_clipped());
    // A dark green with a little less than no red, and a pale one with a little more red than there is.
    for pixel in [[0, 60, 0, 0], [255, 240, 240, 0]] {
        let mut converter = Converter::new(&profile, 255).unwrap();
        converter.convert(pixel);
        assert!(converter.is_clipped(), "{pixel:?}");
    }
}

#[test]
fn a_profile_cut_short_is_refused_or_read_within() {
    for (name, _) in PROFILES {
        let whole = fixture(name);
        for length in (0..whole.len()).step_by(7) {
            // Names and the like at the end may be missing without harm to the colours.
            if let Ok(profile) = Profile::read(&whole[..length]) {
                assert!(Converter::new(&profile, 255).is_ok());
            }
        }
        assert_eq!(Profile::read(&whole[..120]).unwrap_err(), Error::Damaged);
    }
}

#[test]
fn other_kinds_are_refused() {
    let mut link = fixture("DisplayP3-v4.icc");
    link[12..16].copy_from_slice(b"link");
    assert_eq!(Profile::read(&link).unwrap_err(), Error::Unsupported);
    let mut lab = fixture("DisplayP3-v4.icc");
    lab[16..20].copy_from_slice(b"Lab ");
    assert_eq!(Profile::read(&lab).unwrap_err(), Error::Unsupported);
}

proptest! {
    /// Whatever is changed in a profile, it is refused or makes some colour, and ends soon.
    #[test]
    fn a_damaged_profile_does_no_harm(
        number in 0..PROFILES.len(),
        changes in vec((any::<prop::sample::Index>(), any::<u8>(), 0..3_u8), 1..8),
        pixels in vec(any::<[u8; 4]>(), 1..20),
    ) {
        let mut data = fixture(PROFILES[number].0);
        for (place, value, way) in changes {
            // The head and the list of tags are where most can go wrong.
            let within = if way == 0 { data.len() } else { data.len().min(400) };
            data[place.index(within)] = value;
        }
        if let Ok(profile) = Profile::read(&data) {
            let _: bool = Converter::is_srgb(&profile).unwrap();
            let mut converter = Converter::new(&profile, 255).unwrap();
            for pixel in pixels {
                let colour = converter.convert(pixel.map(u16::from));
                prop_assert!(colour.iter().all(|own| *own <= 255));
            }
        }
    }
}
