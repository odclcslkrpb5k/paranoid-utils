//! The confined half: reads a file from standard input, writes the picture to standard output and a
//! report to standard error. It opens nothing and is told no name.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use para_confine::confine;
use para_json::{Object, Value};
use paranoid_pixels::{Channels, Raster};

use crate::animate::{Fit, Form, Gif, Png, Timing};
use crate::colours::settled;
use crate::decode::{Limits, Lost, decode, film, lost};
use crate::encode::{Encoded, encode};
use crate::fault::{Code, Fault};
use crate::film::Film;
use crate::format::Format;
use crate::layers::Time;
use crate::notes::{Notes, Profile};
use crate::options::{CHOICES, Settings};
use crate::picture::{
    Inks, Missing, Picture, Pixels, Pixmap, coloured, flattened, is_colourful, is_half_transparent,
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
    /// How many pictures the output has.
    pub(crate) frames: Option<u32>,
    pub(crate) bytes_in: u64,
    pub(crate) bytes_out: u64,
    /// A code for each loss, and a sentence.
    pub(crate) warnings: Vec<(String, String)>,
    pub(crate) fault: Option<Fault>,
}

/// The codes of warnings. Each is a loss, or a thing the decoder could not do.
pub(crate) const WARNINGS: [(&str, &str); 17] = [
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
        "cover_dropped",
        "the file has another picture for programs that show no animations, which is not in the output",
    ),
    (
        "timing_changed",
        "the pictures come faster, slower or more often than the format can say: some were left out, or times were cut short",
    ),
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
    /// Warns once, however many pictures it is so of.
    pub(crate) fn warn(&mut self, code: &str, is_so: bool) {
        let is_told = || self.warnings.iter().any(|(own, _)| own == code);
        if let Some((code, message)) = WARNINGS.iter().find(|(own, _)| is_so && *own == code)
            && !is_told()
        {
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
            .with("frames", self.frames)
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
            frames: side("frames"),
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
/// The same where a GIF is made. Its encoder holds four pictures of RGBA and one of its indices. Of an animation there are beside them
/// what is seen, what is put back, the picture read, the same with its colours made, the one before and one left out.
const MEMORY_A_PIXEL_OF_GIF: u64 = 44;
/// The same where samples of 16 bits are kept: three pictures of RGBA at 8 bytes, as above, and the encoder's own.
const MEMORY_A_PIXEL_DEEP: u64 = 40;
/// Output beside the samples, in bytes: profiles and the like, which no sound file has more of.
const OUTPUT: u64 = 1 << 26;
/// Output for each pixel, in bytes: RGBA at 16 bits.
const OUTPUT_A_PIXEL: u64 = 8;
/// Processor time, in seconds: several times what the work allowed to the decoders takes.
const SECONDS: u64 = 300;
/// The same where an animation can be written. All the pixels that `film::PICTURES` allows, of noise, took a GIF 840 seconds (2027-01-02).
const SECONDS_OF_FILM: u64 = 1800;
/// Time by the clock, in seconds: an hour, as the input may come slowly from a network.
const LASTING: u32 = 3600;

fn limits(settings: &Settings) -> para_confine::Limits {
    let pixels = settings.limits().pixels;
    let may_be_film = settings.frame.is_none() && settings.to.is_some_and(Format::holds_films);
    let a_pixel = match settings.to {
        Some(Format::Gif) => MEMORY_A_PIXEL_OF_GIF,
        Some(to) if to.holds_depth() => MEMORY_A_PIXEL_DEEP,
        _ => MEMORY_A_PIXEL,
    };
    para_confine::Limits {
        memory: pixels.saturating_mul(a_pixel).saturating_add(MEMORY),
        output: pixels.saturating_mul(OUTPUT_A_PIXEL).saturating_add(OUTPUT),
        seconds: if may_be_film { SECONDS_OF_FILM } else { SECONDS },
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
    let (made, to) = converted(data, settings, is_named_tga, fonts, report)?;
    let encoded = made.encoded(to, settings)?;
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

/// What a file was made into.
pub(crate) enum Made {
    /// One picture as it is to be written, and what goes along with it.
    Still(Pixels, Box<Notes>),
    /// An animation, written already: to hold all its pictures could take any memory.
    Film(Vec<u8>),
}

impl Made {
    pub(crate) fn encoded(&self, to: Format, settings: &Settings) -> Result<Encoded<'_>, Fault> {
        match self {
            Self::Still(pixels, notes) => encode(pixels, to, notes, settings),
            Self::Film(file) => Ok(Encoded { head: String::new(), body: file.into() }),
        }
    }
}

/// What a file is made into, and the format to write.
pub(crate) fn converted(
    data: Vec<u8>,
    settings: &Settings,
    is_named_tga: bool,
    fonts: &Asked,
    report: &mut Report,
) -> Result<(Made, Format), Fault> {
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
    let job = Job { settings, to };
    let (film, lost) = if settings.frame.is_none() && to.holds_films() {
        job.film(&data, format, report)?
    } else {
        (None, Lost::Nothing)
    };
    let made = match film {
        Some(made) => made,
        None => job.still(data, format, lost, fonts, report)?,
    };
    if let (true, Some((_, message))) = (settings.strict == Some(true), report.warnings.first()) {
        return Err(Fault::new(Code::Loss, message.as_str()));
    }
    Ok((made, to))
}

/// What is wanted of a file.
#[derive(Clone, Copy)]
struct Job<'a> {
    settings: &'a Settings,
    to: Format,
}

/// What is known of all pictures of a file, and how each is to be treated.
struct Known {
    notes: Notes,
    orientation: u8,
    is_made_srgb: bool,
    /// EXIF that is there and makes no sense.
    is_exif_odd: bool,
    tells_notes: bool,
}

impl Job<'_> {
    /// One picture, and what became of an animation that the file should have.
    fn still(
        self,
        data: Vec<u8>,
        format: Format,
        lost: Lost,
        fonts: &Asked,
        report: &mut Report,
    ) -> Result<Made, Fault> {
        let settings = self.settings;
        let picture = decode(&data, format, settings.frame, settings.limits(), fonts)?;
        drop(data);
        let is_damaged = picture.missing.is_damaged || lost == Lost::Film;
        check(settings, Missing { is_damaged, ..picture.missing })?;
        report.warn("frames_dropped", picture.count > 1 && settings.frame.is_none());
        let is_cut = is_damaged || lost == Lost::Perhaps;
        report.warn("incomplete", is_cut || picture.missing.is_limited);
        let (pixels, known) = known(picture, report);
        let mut notes = known.notes.clone();
        let (pixels, is_unread) = self.dressed(pixels, &known, &mut notes, report)?;
        if let (Format::Gif, Pixels::Eight(own)) = (self.to, &pixels) {
            report.warn("colours_reduced", is_colourful(own, None));
        }
        let notes = self.fitted(notes, &known, pixels.channels(), is_unread, report);
        report.size = Some((pixels.size().width(), pixels.size().height()));
        report.frames = Some(1);
        Ok(Made::Still(pixels, Box::new(notes)))
    }

    /// All pictures of an animation, if the file is one that can be written; else what is known of one that is lost.
    fn film(
        self,
        data: &[u8],
        format: Format,
        report: &mut Report,
    ) -> Result<(Option<Made>, Lost), Fault> {
        let mut form = Form::Few;
        let before = report.clone();
        loop {
            let limits = self.settings.limits();
            // The pictures of an animation come with 8 bits a sample.
            let limits = Limits { is_deep: false, ..limits };
            let Some((about, film)) = film(data, format, limits)? else {
                // A file of which not even that can be told is told of as the still one that it may be.
                return Ok((None, lost(data, format, limits).unwrap_or(Lost::Nothing)));
            };
            match self.filmed(about, film, form, report)? {
                Filmed::Whole(bytes) => return Ok((Some(Made::Film(bytes)), Lost::Nothing)),
                Filmed::Needs(needed) => form = needed,
                Filmed::Uneven => {
                    *report = before;
                    return Ok((None, Lost::Nothing));
                }
            }
        }
    }

    /// The file made of an animation, if it can be made so.
    fn filmed(
        self,
        about: Picture,
        mut film: Film<'_>,
        form: Form,
        report: &mut Report,
    ) -> Result<Filmed, Fault> {
        report.warn("cover_dropped", film.has_cover);
        let (first, known) = known(about, report);
        drop(first);
        let mut writer = None;
        while let Some(shown) = film.next()? {
            let mut notes = known.notes.clone();
            let (pixels, is_unread) =
                self.dressed(shown.raster.into(), &known, &mut notes, report)?;
            let Pixels::Eight(raster) = pixels else {
                return Err(Fault::new(Code::ConverterCrashed, "a fault of ours: 16 bits"));
            };
            let to = if let Some(own) = &mut writer {
                own
            } else {
                let channels = raster.channels();
                let notes = self.fitted(notes, &known, channels, is_unread, report);
                report.size = Some((raster.size().width(), raster.size().height()));
                writer.insert(if self.to == Format::Gif {
                    Writer::Gif(Box::new(Gif::new(&raster, film.plays)?))
                } else {
                    Writer::Png(Box::new(Png::new(form, channels, notes, film.plays)))
                })
            };
            match to.picture(raster, shown.time)? {
                Fit::Written(timing) => report.warn("timing_changed", timing == Timing::Changed),
                Fit::Needs(form) => return Ok(Filmed::Needs(form)),
            }
        }
        if film.is_uneven {
            return Ok(Filmed::Uneven);
        }
        check(self.settings, film.missing)?;
        let missing = film.missing;
        report.warn("incomplete", missing.is_damaged || missing.is_limited || film.is_cut);
        report.warn("left_out", missing.is_left_out);
        let nothing = || Fault::new(Code::Corrupt, "the file has no pictures");
        let bytes = match writer.ok_or_else(nothing)? {
            Writer::Gif(own) => {
                let (bytes, number, is_colourful, timing) = own.finish()?;
                report.warn("timing_changed", timing == Timing::Changed);
                report.warn("colours_reduced", is_colourful);
                report.frames = Some(number);
                bytes
            }
            Writer::Png(own) => {
                report.frames = Some(own.number);
                own.finish()?
            }
        };
        Ok(Filmed::Whole(bytes))
    }

    /// The pixels with the colours that are to be written, upright and of a kind that the format has. `notes` are then what goes with
    /// them. And whether what is said of the colours could not be used.
    fn dressed(
        self,
        pixels: Pixels,
        known: &Known,
        notes: &mut Notes,
        report: &mut Report,
    ) -> Result<(Pixels, bool), Fault> {
        let (settings, to, is_made_srgb) = (self.settings, self.to, known.is_made_srgb);
        // The colours first of all, as what is put behind them is a colour of sRGB.
        Ok(match pixels {
            Pixels::Eight(own) => {
                let (own, is_unread) = settled(own, is_made_srgb, notes, settings, to, report)?;
                (self.prepared(own, known.orientation, notes, report)?.into(), is_unread)
            }
            Pixels::Sixteen(own) => {
                let (own, is_unread) = settled(own, is_made_srgb, notes, settings, to, report)?;
                (self.prepared(own, known.orientation, notes, report)?.into(), is_unread)
            }
        })
    }

    /// The pixels upright and of a kind that the format has.
    fn prepared<P: Pixmap>(
        self,
        raster: P,
        orientation: u8,
        notes: &Notes,
        report: &mut Report,
    ) -> Result<P, Fault> {
        let to = self.to;
        report.warn("alpha_flattened", !to.holds_alpha() && is_transparent(&raster));
        report.warn("alpha_reduced", to == Format::Gif && is_half_transparent(&raster));
        let mut raster = upright(raster, orientation)?;
        if !to.holds_alpha() {
            raster = flattened(raster, self.settings.background.unwrap_or(WHITE))?;
        }
        let holds_profile = matches!(to, Format::Png | Format::Jpeg);
        if holds_profile && notes.profile() == Some(Profile::Rgb) {
            coloured(raster)
        } else {
            Ok(raster)
        }
    }

    /// What of `notes` the format can hold. What it cannot is told of.
    fn fitted(
        self,
        notes: Notes,
        known: &Known,
        channels: Channels,
        is_unread: bool,
        report: &mut Report,
    ) -> Notes {
        let to = self.to;
        let is_stripped = self.settings.strip == Some(true);
        let (has_icc, has_exif, has_xmp) =
            (notes.icc.is_some(), notes.exif.is_some(), notes.xmp.is_some());
        let (is_other, cicp) = (notes.is_other_than_srgb(), notes.cicp);
        let notes = notes.fitted(to, channels, is_stripped);
        let is_told_otherwise = is_other && (to != Format::Png || notes.cicp != cicp);
        let is_dropped = (has_icc && notes.icc.is_none()) || is_told_otherwise;
        report.warn("profile_dropped", is_dropped);
        report.warn("profile_unread", is_unread && self.settings.srgb == Some(true) && !is_dropped);
        let is_exif_lost = known.is_exif_odd || (has_exif && notes.exif.is_none());
        report.warn("exif_dropped", !is_stripped && is_exif_lost);
        report.warn("xmp_dropped", !is_stripped && has_xmp && notes.xmp.is_none());
        report.warn("notes_unknown", !is_stripped && !known.tells_notes);
        notes
    }
}

/// What became of an animation.
enum Filmed {
    Whole(Vec<u8>),
    /// Its pictures need this form.
    Needs(Form),
    /// Its pictures are of more than one size or kind.
    Uneven,
}

/// What writes an animation.
enum Writer {
    Gif(Box<Gif>),
    Png(Box<Png>),
}

impl Writer {
    fn picture(&mut self, raster: Raster, time: Time) -> Result<Fit, Fault> {
        match self {
            Self::Gif(own) => own.picture(raster, time).map(Fit::Written),
            Self::Png(own) => own.picture(raster, time),
        }
    }
}

/// A picture's pixels, and what is known of it. What was lost already is told of.
fn known(picture: Picture, report: &mut Report) -> (Pixels, Known) {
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
    let (orientation, is_made_srgb) = (picture.orientation, picture.is_made_srgb);
    let tells_notes = picture.tells_notes;
    (picture.pixels, Known { notes, orientation, is_made_srgb, is_exif_odd, tells_notes })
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
fn check(settings: &Settings, missing: Missing) -> Result<(), Fault> {
    if settings.allow_damaged == Some(true) {
        return Ok(());
    }
    if missing.is_damaged {
        let message = "the file is damaged; --allow-damaged converts what can be read of it";
        return Err(Fault::new(Code::Damaged, message));
    }
    if missing.is_limited {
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
            frames: Some(7),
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
