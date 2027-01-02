//! What fuzzes the program calls: each part that reads what strangers send, without files or processes. A panic
//! in any of them is a fault, and so is what they assert.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

use paranoid_pixels::Size;

use crate::child::{Report, converted};
use crate::decode::decode;
use crate::encode::encode;
use crate::fonts;
use crate::format::Format;
use crate::options::{Chroma, Settings};
use crate::request::{Asked as Request, from_arguments, from_json};
use crate::talk::{Ask, Asked};

/// Reads `data` as a request, and as arguments with a zero byte after each.
///
/// # Panics
/// If the program has a fault.
pub fn request(data: &[u8]) {
    if let Ok(request) = from_json(data) {
        assert!(!request.jobs.is_empty(), "a request that asks for nothing");
    }
    let arguments = data.split(|byte| *byte == 0).map(|own| OsString::from_vec(own.to_vec()));
    if let (_, Ok(Request::Convert(request))) = from_arguments(arguments) {
        assert!(!request.jobs.is_empty(), "arguments that ask for nothing");
    }
}

/// Reads `data` as what a child says. What is understood says the same when it is told again.
///
/// # Panics
/// If the program has a fault.
pub fn talk(data: &[u8]) {
    if let Some(ask) = Ask::from_json(data) {
        assert_eq!(Ask::from_json(ask.to_json().to_string().as_bytes()).as_ref(), Some(&ask));
    }
    if let Some(report) = Report::from_json(data) {
        assert_eq!(
            Report::from_json(report.to_json().to_string().as_bytes()).as_ref(),
            Some(&report)
        );
    }
}

/// Reads `data` as a font file that is installed.
pub fn fonts(data: &[u8]) {
    fonts::exercise(data);
}

/// The most pixels of a fuzzed picture, so that an input takes milliseconds.
const PIXELS: u64 = 1 << 16;

/// Converts `data`, as its first two bytes say, and reads what was written: it has to be a picture of the size
/// that was told.
///
/// # Panics
/// If the program has a fault.
pub fn convert(data: &[u8]) {
    let Some(([choice, more], data)) = data.split_first_chunk::<2>() else { return };
    let is = |bit: u8| Some(more >> bit & 1 == 1);
    let to = [Format::Png, Format::Jpeg, Format::Gif, Format::Pnm, Format::Pam];
    let Some(to) = to.get(usize::from(choice % 8)).copied() else { return };
    let settings = Settings {
        to: Some(to),
        frame: Some(u32::from(choice >> 3 & 3)).filter(|frame| *frame > 0),
        background: (is(0) == Some(true) && !to.holds_alpha()).then_some([0, 127, 255]),
        chroma: (is(1) == Some(true) && to == Format::Jpeg).then_some(Chroma::Half),
        srgb: is(6),
        strip: is(2),
        allow_damaged: is(3),
        strict: is(4),
        max_pixels: Some(PIXELS),
        ..Settings::default()
    };
    let fonts = Asked::nobody();
    let mut report = Report::default();
    let result = converted(data.to_vec(), &settings, is(5) == Some(true), &fonts, &mut report);
    let Ok((pixels, notes, to)) = result else { return };
    let size = Some(pixels.size());
    assert_eq!(report.size.and_then(|(width, height)| Size::new(width, height)), size);
    let encoded = match encode(&pixels, to, &notes, &settings) {
        Ok(encoded) => encoded,
        // JPEG and GIF have no longer sides than 65535.
        Err(fault) => {
            let longest = pixels.size().width().max(pixels.size().height());
            assert!(longest > u32::from(u16::MAX), "{fault:?}");
            return;
        }
    };
    let file = [encoded.head.as_bytes(), &encoded.body].concat();
    assert_eq!(Format::of(&file), Some(to), "what was written is not known again");
    let again = decode(&file, to, None, settings.limits(), &fonts);
    assert_eq!(
        again.ok().map(|picture| picture.pixels.size()),
        size,
        "what was written cannot be read"
    );
}
