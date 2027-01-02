//! The confined half: reads a file from standard input, writes the picture to standard output and a
//! report to standard error. It opens nothing and is told no name.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use para_confine::confine;
use para_json::{Object, Value};

use crate::colours::settled;
use crate::decode::decode;
use crate::encode::encode;
use crate::fault::{Code, Fault};
use crate::format::Format;
use crate::notes::{Notes, Profile};
use crate::options::{CHOICES, Settings};
use crate::picture::{
    Inks, Picture, Pixels, Pixmap, coloured, flattened, is_colourful, is_half_transparent,
    is_transparent, upright,
};
use crate::talk::Asked;

/// The first argument of a program that is to be the confined half.
pub(crate) const ROLE: &str = "--confined-child";

/// What is put behind transparency if nobody says.
const WHITE: [u8; 3] = [u8::MAX; 3];

/// What the child says of a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) from: Option<Format>,
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) bytes_in: u64,
    pub(crate) bytes_out: u64,
    /// A code for each loss, and a sentence.
    pub(crate) warnings: Vec<(String, String)>,
    pub(crate) fault: Option<Fault>,
}

/// The codes of warnings. Each is a loss, or a thing the decoder could not do.
pub(crate) const WARNINGS: [(&str, &str); 15] = [
    ("alpha_flattened", "transparency was put on a colour"),
    ("alpha_reduced", "what was partly transparent is now opaque or clear"),
    ("colours_reduced", "there were more than 256 colours, and the nearest ones were mixed"),
    ("depth_reduced", "samples finer than 8 bits, or brighter than white, were reduced"),
    ("gamut_reduced", "colours more vivid than sRGB has were made the nearest that it has"),
    (
        "profile_unread",
        "what the file says of its colours cannot be read, so they are as they were",
    ),
    ("colours_approximate", "inks were made into colours by a rule of thumb"),
    (
        "profile_dropped",
        "what the file said of its colours is not in the output, so they may look different",
    ),
    ("exif_dropped", "EXIF is not in the output"),
    ("xmp_dropped", "XMP is not in the output"),
    (
        "notes_unknown",
        "the file seems to have EXIF or XMP that cannot be read yet, and is not in the output",
    ),
    ("frames_dropped", "only one of the file's pictures was converted"),
    (
        "incomplete",
        "only what could be read of a damaged file, or within the limits, was converted",
    ),
    (
        "font_substituted",
        "a font or a style of it that the drawing asks for is not installed, and another was used",
    ),
    ("left_out", "something in the file is not supported, and was left out"),
];

impl Report {
    pub(crate) fn warn(&mut self, code: &str, is_so: bool) {
        if let Some((code, message)) = WARNINGS.iter().find(|(own, _)| is_so && *own == code) {
            self.warnings.push(((*code).to_owned(), (*message).to_owned()));
        }
    }

    pub(crate) fn to_json(&self) -> Object {
        let warnings = self.warnings.iter().map(|(code, message)| {
            Object::new().with("code", code.as_str()).with("message", message.as_str()).into()
        });
        let side = |which: fn((u32, u32)) -> u32| self.size.map(which);
        Object::new()
            .with("from", self.from.map(Format::name))
            .with("width", side(|(width, _)| width))
            .with("height", side(|(_, height)| height))
            .with("bytes_in", self.bytes_in)
            .with("bytes_out", self.bytes_out)
            .with("warnings", warnings.collect::<Vec<Value>>())
            .with("error", self.fault.as_ref().map(Fault::to_json))
    }

    /// Reads a report back. The child had a stranger's file, so nothing it says is taken on trust:
    /// what is not a report is `None`.
    pub(crate) fn from_json(text: &[u8]) -> Option<Self> {
        let limits = para_json::Limits { depth: 4, ..para_json::Limits::default() };
        let Value::Object(object) = para_json::parse(text, limits).ok()? else { return None };
        let number = |name: &str| match object.get(name) {
            Some(Value::Number(number)) => number.as_u64(),
            _ => None,
        };
        let side = |name: &str| number(name).and_then(|side| u32::try_from(side).ok());
        let from = match object.get("from")? {
            Value::String(name) => Some(Format::named(name)?),
            Value::Null => None,
            Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => return None,
        };
        let Value::Array(warnings) = object.get("warnings")? else { return None };
        let warnings = warnings.iter().map(|warning| {
            let Value::Object(warning) = warning else { return None };
            let Some(Value::String(code)) = warning.get("code") else { return None };
            // In our words, not in the child's.
            let (code, message) = WARNINGS.iter().find(|(own, _)| own == code)?;
            Some(((*code).to_owned(), (*message).to_owned()))
        });
        let error = object.get("error")?;
        let fault = if *error == Value::Null { None } else { Some(Fault::from_json(error)?) };
        Some(Self {
            from,
            size: side("width").zip(side("height")),
            bytes_in: number("bytes_in")?,
            bytes_out: number("bytes_out")?,
            warnings: warnings.collect::<Option<_>>()?,
            fault,
        })
    }
}

/// Memory beside the picture's own, in bytes: the file, the program, and tables of decoders.
const MEMORY: u64 = 1 << 30;
/// Memory for each pixel allowed, in bytes: two pictures of RGBA at 8 bits while one is made from the
/// other, and the same again for the 16-bit planes that video-like formats decode into.
const MEMORY_A_PIXEL: u64 = 16;
/// The same where a GIF is made, whose encoder holds four pictures of RGBA and one of its indices beside ours.
const MEMORY_A_PIXEL_OF_GIF: u64 = 28;
/// The same where samples of 16 bits are kept: three pictures of RGBA at 8 bytes, as above, and the encoder's own.
const MEMORY_A_PIXEL_DEEP: u64 = 40;
/// Output beside the samples, in bytes: profiles and the like, which no sound file has more of.
const OUTPUT: u64 = 1 << 26;
/// Output for each pixel, in bytes: RGBA at 16 bits.
const OUTPUT_A_PIXEL: u64 = 8;
/// Processor time, in seconds: several times what the work allowed to the decoders takes.
const SECONDS: u64 = 300;
/// Time by the clock, in seconds: an hour, as the input may come slowly from a network.
const LASTING: u32 = 3600;

fn limits(settings: &Settings) -> para_confine::Limits {
    let pixels = settings.limits().pixels;
    let a_pixel = match settings.to {
        Some(Format::Gif) => MEMORY_A_PIXEL_OF_GIF,
        Some(to) if to.holds_depth() => MEMORY_A_PIXEL_DEEP,
        _ => MEMORY_A_PIXEL,
    };
    para_confine::Limits {
        memory: pixels.saturating_mul(a_pixel).saturating_add(MEMORY),
        output: pixels.saturating_mul(OUTPUT_A_PIXEL).saturating_add(OUTPUT),
        seconds: SECONDS,
        lasting: LASTING,
    }
}

/// What follows the settings where the file's name says that it is a TGA.
pub(crate) const NAMED_TGA: &str = "tga";

/// The child's whole run. Its arguments are the settings, in JSON, and perhaps [`NAMED_TGA`].
pub(crate) fn run(settings: Option<&OsString>, hint: Option<&OsString>) -> ExitCode {
    let is_named_tga = hint.is_some_and(|hint| hint == NAMED_TGA);
    let settings = settings.and_then(|text| text.to_str()).and_then(read_settings);
    let mut report = Report::default();
    let fonts = Asked::parent();
    let result = match settings {
        None => Err(Fault::new(Code::ConverterCrashed, "the settings cannot be read")),
        Some(settings) => fonts
            .with_descriptor(|talk| confine(limits(&settings), talk))
            .map_err(|error| Fault::new(Code::NotConfined, error.to_string()))
            .and_then(|()| {
                let work =
                    AssertUnwindSafe(|| convert(&settings, is_named_tga, &fonts, &mut report));
                catch_unwind(work).unwrap_or_else(|_panic| {
                    let message = "the converter has a fault, and stopped";
                    Err(Fault::new(Code::ConverterCrashed, message))
                })
            }),
    };
    report.fault = result.err();
    // In one piece: what is formatted right into it is written character by character.
    let text = format!("{}\n", report.to_json());
    let is_told = io::stderr().write_all(text.as_bytes()).is_ok();
    // The system closes it: to do that here is not allowed.
    std::mem::forget(fonts);
    if is_told && report.fault.is_none() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn read_settings(text: &str) -> Option<Settings> {
    let value = para_json::parse(text.as_bytes(), para_json::Limits::default()).ok()?;
    let Value::Object(object) = value else { return None };
    let mut settings = Settings::default();
    for (name, value) in object.iter() {
        let choice = CHOICES.iter().find(|choice| choice.name == name)?;
        settings.set(choice, value).ok()?;
    }
    Some(settings)
}

/// Reads standard input, and writes what becomes of it.
fn convert(
    settings: &Settings,
    is_named_tga: bool,
    fonts: &Asked,
    report: &mut Report,
) -> Result<(), Fault> {
    let data = input(settings)?;
    let (pixels, notes, to) = converted(data, settings, is_named_tga, fonts, report)?;
    let encoded = encode(&pixels, to, &notes, settings)?;
    if settings.dry_run != Some(true) {
        let mut out = io::stdout().lock();
        out.write_all(encoded.head.as_bytes())
            .and_then(|()| out.write_all(&encoded.body))
            .and_then(|()| out.flush())
            .map_err(|error| Fault::new(Code::OutputUnwritable, error.to_string()))?;
        report.bytes_out = encoded.length();
    }
    Ok(())
}

/// The picture of a file as it is to be written, what goes along with it, and the format to write.
pub(crate) fn converted(
    data: Vec<u8>,
    settings: &Settings,
    is_named_tga: bool,
    fonts: &Asked,
    report: &mut Report,
) -> Result<(Pixels, Notes, Format), Fault> {
    report.bytes_in = u64::try_from(data.len()).unwrap_or(u64::MAX);
    let to = settings.to.ok_or_else(|| Fault::new(Code::Format, "no format to write"))?;
    // TGA has no mark of its own: a file is one by its name, if it is nothing else by what it holds.
    let by_name = is_named_tga.then_some(Format::Tga);
    let format = settings.from.or_else(|| Format::of(&data)).or(by_name);
    let format = format.ok_or_else(|| {
        Fault::new(
            Code::UnknownInput,
            "this is no picture in a format that is known; see --formats",
        )
    })?;
    report.from = Some(format);
    let picture = decode(&data, format, settings.frame, settings.limits(), fonts)?;
    drop(data);
    check(settings, &picture)?;
    report.warn("frames_dropped", picture.count > 1 && settings.frame.is_none());
    report.warn("incomplete", picture.missing.is_damaged || picture.missing.is_limited);
    report.warn("font_substituted", picture.is_font_other);
    report.warn("left_out", picture.missing.is_left_out);
    report.warn("depth_reduced", picture.is_deeper);
    report.warn("colours_approximate", picture.inks == Inks::ByRule);
    report.warn("gamut_reduced", picture.inks == Inks::ByProfile { is_clipped: true });
    let is_any_exif = picture.notes.exif.is_some();
    let mut notes = picture.notes.without_name();
    let is_exif_odd = is_any_exif && notes.exif.is_none();
    if picture.inks != Inks::None {
        // What was said was of the inks, and these are gone.
        notes.set_srgb();
    }
    if picture.orientation != 1 || picture.is_turned {
        notes.set_upright();
    }
    if picture.orientation > 4 {
        // Its sides change places.
        notes.density = notes.density.map(|(across, down)| (down, across));
    }
    let is_made_srgb = picture.is_made_srgb;
    // The colours first of all, as what is put behind them is a colour of sRGB.
    let (pixels, is_unread): (Pixels, _) = match picture.pixels {
        Pixels::Eight(own) => {
            let (own, is_unread) = settled(own, is_made_srgb, &mut notes, settings, to, report)?;
            (prepared(own, settings, to, picture.orientation, &notes, report)?.into(), is_unread)
        }
        Pixels::Sixteen(own) => {
            let (own, is_unread) = settled(own, is_made_srgb, &mut notes, settings, to, report)?;
            (prepared(own, settings, to, picture.orientation, &notes, report)?.into(), is_unread)
        }
    };
    let is_stripped = settings.strip == Some(true);
    let (has_icc, has_exif, has_xmp) =
        (notes.icc.is_some(), notes.exif.is_some(), notes.xmp.is_some());
    let (is_other, cicp) = (notes.is_other_than_srgb(), notes.cicp);
    let notes = notes.fitted(to, pixels.channels(), is_stripped);
    let is_told_otherwise = is_other && (to != Format::Png || notes.cicp != cicp);
    let is_dropped = (has_icc && notes.icc.is_none()) || is_told_otherwise;
    report.warn("profile_dropped", is_dropped);
    report.warn("profile_unread", is_unread && settings.srgb == Some(true) && !is_dropped);
    report
        .warn("exif_dropped", !is_stripped && (is_exif_odd || (has_exif && notes.exif.is_none())));
    report.warn("xmp_dropped", !is_stripped && has_xmp && notes.xmp.is_none());
    report.warn("notes_unknown", !is_stripped && !picture.tells_notes);
    if let (true, Some((_, message))) = (settings.strict == Some(true), report.warnings.first()) {
        return Err(Fault::new(Code::Loss, message.as_str()));
    }
    report.size = Some((pixels.size().width(), pixels.size().height()));
    Ok((pixels, notes, to))
}

/// The pixels as they are to be written, upright and of a kind that the format has.
fn prepared<P: Pixmap>(
    raster: P,
    settings: &Settings,
    to: Format,
    orientation: u8,
    notes: &Notes,
    report: &mut Report,
) -> Result<P, Fault> {
    report.warn("alpha_flattened", !to.holds_alpha() && is_transparent(&raster));
    report.warn("alpha_reduced", to == Format::Gif && is_half_transparent(&raster));
    let mut raster = upright(raster, orientation)?;
    if !to.holds_alpha() {
        raster = flattened(raster, settings.background.unwrap_or(WHITE))?;
    }
    report.warn("colours_reduced", to == Format::Gif && is_colourful(&raster));
    let holds_profile = matches!(to, Format::Png | Format::Jpeg);
    if holds_profile && notes.profile() == Some(Profile::Rgb) {
        coloured(raster)
    } else {
        Ok(raster)
    }
}

/// All of standard input, up to what memory there is for it.
fn input(settings: &Settings) -> Result<Vec<u8>, Fault> {
    /// What is read at once.
    const PIECE: usize = 1 << 20;
    // Half of the memory, so that there is room to decode. Hardly a file has 8 bytes for each pixel.
    let most =
        settings.limits().pixels.saturating_mul(MEMORY_A_PIXEL / 2).saturating_add(MEMORY / 2);
    let mut from = io::stdin().lock().take(most.saturating_add(1));
    let mut data: Vec<u8> = Vec::new();
    loop {
        // Asked for first, as what reads to the end would end the process where there is none.
        data.try_reserve(PIECE).map_err(|_too_much| {
            Fault::new(Code::TooLarge, "the file is larger than memory allows")
        })?;
        let read = from
            .by_ref()
            .take(u64::try_from(PIECE).unwrap_or(u64::MAX))
            .read_to_end(&mut data)
            .map_err(|error| Fault::new(Code::InputUnreadable, error.to_string()))?;
        if u64::try_from(data.len()).unwrap_or(u64::MAX) > most {
            return Err(Fault::new(Code::TooLarge, "the file is larger than the limits allow"));
        }
        if read == 0 {
            return Ok(data);
        }
    }
}

/// Refuses what is missing unless it was allowed.
fn check(settings: &Settings, picture: &Picture) -> Result<(), Fault> {
    if settings.allow_damaged == Some(true) {
        return Ok(());
    }
    if picture.missing.is_damaged {
        let message = "the file is damaged; --allow-damaged converts what can be read of it";
        return Err(Fault::new(Code::Damaged, message));
    }
    if picture.missing.is_limited {
        let message = "some of the picture is over the limits; --allow-damaged converts the rest";
        return Err(Fault::new(Code::TooLarge, message));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Report, WARNINGS};
    use crate::fault::{Code, Fault};
    use crate::format::Format;

    #[test]
    fn a_report_is_read_back_as_it_was_told() {
        let mut report = Report {
            from: Some(Format::Heic),
            size: Some((1, u32::MAX)),
            bytes_in: u64::MAX,
            bytes_out: 0,
            ..Report::default()
        };
        for (code, _) in WARNINGS {
            report.warn(code, true);
            report.warn(code, false);
        }
        assert_eq!(report.warnings.len(), WARNINGS.len());
        for code in Code::ALL {
            report.fault = Some(Fault::new(code, "why"));
            let text = report.to_json().to_string();
            assert_eq!(Report::from_json(text.as_bytes()).as_ref(), Some(&report));
        }
        let none = Report::default();
        assert_eq!(Report::from_json(none.to_json().to_string().as_bytes()), Some(none));
    }

    /// A child that a hostile file took over could send anything.
    #[test]
    fn what_is_no_report_is_not_believed() {
        let sound = Report { from: Some(Format::Png), ..Report::default() }.to_json().to_string();
        for (from, to) in [
            ("{", ""),
            ("\"png\"", "\"nonsense\""),
            ("\"png\"", "7"),
            ("\"bytes_in\":0", "\"bytes_in\":-1"),
            ("\"bytes_out\":0", "\"bytes\":0"),
            ("\"warnings\":[]", "\"warnings\":[{\"code\":\"nonsense\"}]"),
            ("\"warnings\":[]", "\"warnings\":{}"),
            ("\"error\":null", "\"error\":7"),
            ("\"error\":null", "\"error\":{\"code\":\"nonsense\",\"message\":\"\"}"),
        ] {
            assert!(sound.contains(from), "{from}");
            assert_eq!(Report::from_json(sound.replacen(from, to, 1).as_bytes()), None, "{to}");
        }
        // A warning that is known is given in our words.
        let lying = "{\"code\":\"left_out\",\"message\":\"\\u001b[2J\"}";
        let report = sound.replace("\"warnings\":[]", &format!("\"warnings\":[{lying}]"));
        let report = Report::from_json(report.as_bytes()).unwrap();
        assert!(report.warnings.iter().all(|(_, message)| message.starts_with("something in")));
    }
}
