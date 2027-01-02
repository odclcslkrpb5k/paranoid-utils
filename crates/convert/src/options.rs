//! The options, in one table: arguments, JSON, `--help` and `--schema` all come from it, so
//! that they cannot say different things.

use para_json::{Object, Value};

use crate::decode::Limits;
use crate::format::Format;

/// Which option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    To,
    From,
    Quality,
    Chroma,
    Background,
    Frame,
    Srgb,
    Strip,
    Force,
    AllowDamaged,
    Strict,
    DryRun,
    MaxPixels,
}

/// What kind of value an option takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Flag,
    /// The name of a format.
    Format,
    /// A whole number, from 1 to the most.
    Count(u64),
    /// `#rrggbb`.
    Colour,
    /// One of these.
    Word(&'static [&'static str]),
}

pub(crate) struct Choice {
    pub(crate) key: Key,
    /// The JSON key. As an argument it has `-` for `_`, and two before it.
    pub(crate) name: &'static str,
    pub(crate) short: Option<char>,
    pub(crate) kind: Kind,
    pub(crate) help: &'static str,
}

/// The most that `max_pixels` may be. The address space that is allowed grows with it: with this it is
/// 1 TiB, where the processor has 128.
const MOST_PIXELS: u64 = 1 << 36;

const fn choice(
    key: Key,
    name: &'static str,
    short: Option<char>,
    kind: Kind,
    help: &'static str,
) -> Choice {
    Choice { key, name, short, kind, help }
}

/// Every option, in the order the help has them.
pub(crate) static CHOICES: [Choice; 13] = [
    choice(
        Key::To,
        "to",
        Some('t'),
        Kind::Format,
        "format to write (default: from the output's name)",
    ),
    choice(
        Key::From,
        "from",
        None,
        Kind::Format,
        "format to read (default: from what the file holds)",
    ),
    choice(
        Key::Quality,
        "quality",
        Some('q'),
        Kind::Count(100),
        "of a JPEG: higher is nearer to the original, and larger (default: 90)",
    ),
    choice(
        Key::Chroma,
        "chroma",
        None,
        Kind::Word(&CHROMAS),
        "colours of a JPEG: full, or half as fine, which is smaller and blurs text (default: full)",
    ),
    choice(
        Key::Background,
        "background",
        None,
        Kind::Colour,
        "what is put behind transparency where the target has none (default: #ffffff)",
    ),
    choice(
        Key::Frame,
        "frame",
        None,
        Kind::Count(4_294_967_295),
        "only this picture of an animation or icon, from 1 (default: a whole animation into PNG and GIF; else the one that programs for still pictures show, with a warning)",
    ),
    choice(
        Key::Srgb,
        "srgb",
        None,
        Kind::Flag,
        "make the colours sRGB's, for programs that know no profiles (default: only where the target holds no profile)",
    ),
    choice(Key::Strip, "strip", None, Kind::Flag, "leave out EXIF and XMP: place, camera, editing"),
    choice(Key::Force, "force", Some('f'), Kind::Flag, "replace an output that exists"),
    choice(
        Key::AllowDamaged,
        "allow_damaged",
        None,
        Kind::Flag,
        "convert what can be read of a damaged file",
    ),
    choice(Key::Strict, "strict", None, Kind::Flag, "make every loss an error, not a warning"),
    choice(Key::DryRun, "dry_run", None, Kind::Flag, "read and convert everything, write nothing"),
    choice(
        Key::MaxPixels,
        "max_pixels",
        None,
        Kind::Count(MOST_PIXELS),
        "the most pixels a picture may have (default: 200000000)",
    ),
];

/// How fine a JPEG's colours are, beside its light and dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chroma {
    Full,
    Half,
}

/// The words for [`Chroma`].
const CHROMAS: [&str; 2] = ["full", "half"];

/// What was chosen. An option not named is `None`, so that a job can be told from its defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    pub(crate) to: Option<Format>,
    pub(crate) from: Option<Format>,
    pub(crate) quality: Option<u8>,
    pub(crate) chroma: Option<Chroma>,
    pub(crate) background: Option<[u8; 3]>,
    pub(crate) frame: Option<u32>,
    pub(crate) srgb: Option<bool>,
    pub(crate) strip: Option<bool>,
    pub(crate) force: Option<bool>,
    pub(crate) allow_damaged: Option<bool>,
    pub(crate) strict: Option<bool>,
    pub(crate) dry_run: Option<bool>,
    pub(crate) max_pixels: Option<u64>,
}

/// The most pixels if nobody says: as paranoid-codecs has it, some 14000 by 14000.
const USUAL_PIXELS: u64 = 200_000_000;
/// The decoders' work for one file: some 70 seconds. The largest pictures allowed take a few.
/// While fuzzing, half a second's: otherwise an input that is only slow would look like one that hangs.
const MOST_WORK: u64 = if cfg!(fuzzing) { 1 << 29 } else { 1 << 36 };

/// A JPEG's quality if nobody says: what is lost is hard to see even beside the original.
const USUAL_QUALITY: u8 = 90;

impl Settings {
    /// An option that was chosen and that a file in the format to be written has no use for.
    pub(crate) fn useless(&self) -> Option<&'static str> {
        let to = self.to?;
        let is_jpeg = to == Format::Jpeg;
        let all = [
            ("quality", !is_jpeg && self.quality.is_some()),
            ("chroma", !is_jpeg && self.chroma.is_some()),
            ("background", to.holds_alpha() && self.background.is_some()),
        ];
        all.into_iter().find(|(_, is_useless)| *is_useless).map(|(name, _)| name)
    }

    pub(crate) fn quality(&self) -> u8 {
        self.quality.unwrap_or(USUAL_QUALITY)
    }

    pub(crate) fn limits(&self) -> Limits {
        Limits {
            pixels: self.max_pixels.unwrap_or(USUAL_PIXELS),
            work: MOST_WORK,
            is_deep: self.to.is_some_and(Format::holds_depth),
        }
    }

    /// Sets an option from a JSON value.
    pub(crate) fn set(&mut self, choice: &Choice, value: &Value) -> Result<(), String> {
        let wanted = || format!("{} has to be {}", choice.name, described(choice.kind));
        match (choice.key, value) {
            (Key::To, Value::String(name)) => self.to = Some(named(name)?),
            (Key::From, Value::String(name)) => self.from = Some(named(name)?),
            (Key::Quality, Value::Number(_)) => {
                let count = count(choice.kind, value).ok_or_else(wanted)?;
                self.quality = Some(u8::try_from(count).map_err(|_too_large| wanted())?);
            }
            (Key::Chroma, Value::String(word)) => {
                self.chroma = Some(match word.as_str() {
                    "full" => Chroma::Full,
                    "half" => Chroma::Half,
                    _ => return Err(wanted()),
                });
            }
            (Key::Background, Value::String(text)) => {
                self.background = Some(colour(text).ok_or_else(wanted)?);
            }
            (Key::Frame, Value::Number(_)) => {
                let count = count(choice.kind, value).ok_or_else(wanted)?;
                self.frame = Some(u32::try_from(count).map_err(|_too_large| wanted())?);
            }
            (Key::MaxPixels, Value::Number(_)) => {
                self.max_pixels = Some(count(choice.kind, value).ok_or_else(wanted)?);
            }
            (Key::Srgb, Value::Bool(flag)) => self.srgb = Some(*flag),
            (Key::Strip, Value::Bool(flag)) => self.strip = Some(*flag),
            (Key::Force, Value::Bool(flag)) => self.force = Some(*flag),
            (Key::AllowDamaged, Value::Bool(flag)) => self.allow_damaged = Some(*flag),
            (Key::Strict, Value::Bool(flag)) => self.strict = Some(*flag),
            (Key::DryRun, Value::Bool(flag)) => self.dry_run = Some(*flag),
            _ => return Err(wanted()),
        }
        Ok(())
    }

    /// The JSON value of an option, if it was set. What [`Settings::set`] takes.
    fn get(&self, key: Key) -> Option<Value> {
        let format = |format: Option<Format>| format.map(|format| format.name().into());
        match key {
            Key::To => format(self.to),
            Key::From => format(self.from),
            Key::Quality => self.quality.map(|own| u32::from(own).into()),
            Key::Chroma => self.chroma.map(|own| match own {
                Chroma::Full => "full".into(),
                Chroma::Half => "half".into(),
            }),
            Key::Background => {
                self.background.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}").into())
            }
            Key::Frame => self.frame.map(Value::from),
            Key::Srgb => self.srgb.map(Value::from),
            Key::Strip => self.strip.map(Value::from),
            Key::Force => self.force.map(Value::from),
            Key::AllowDamaged => self.allow_damaged.map(Value::from),
            Key::Strict => self.strict.map(Value::from),
            Key::DryRun => self.dry_run.map(Value::from),
            Key::MaxPixels => self.max_pixels.map(Value::from),
        }
    }

    pub(crate) fn to_json(&self) -> Object {
        let mut object = Object::new();
        for choice in &CHOICES {
            if let Some(value) = self.get(choice.key) {
                object.set(choice.name, value);
            }
        }
        object
    }
}

fn named(name: &str) -> Result<Format, String> {
    Format::named(name).ok_or_else(|| format!("there is no format called {name:?}; see --formats"))
}

fn count(kind: Kind, value: &Value) -> Option<u64> {
    let (Kind::Count(most), Value::Number(number)) = (kind, value) else { return None };
    number.as_u64().filter(|count| (1..=most).contains(count))
}

fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, colour @ ..] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(colour)
}

fn described(kind: Kind) -> String {
    match kind {
        Kind::Flag => "true or false".to_owned(),
        Kind::Format => "the name of a format".to_owned(),
        Kind::Count(most) => format!("a whole number from 1 to {most}"),
        Kind::Colour => "a colour such as #ffffff".to_owned(),
        Kind::Word(words) => words.join(" or "),
    }
}

impl Choice {
    /// As an argument.
    pub(crate) fn long(&self) -> String {
        format!("--{}", self.name.replace('_', "-"))
    }

    /// The JSON value that an argument's text means.
    pub(crate) fn value_of(&self, text: &str) -> Value {
        match self.kind {
            // What is no number stays text, and is refused as such.
            Kind::Count(_) => para_json::parse(text.as_bytes(), para_json::Limits::default())
                .ok()
                .filter(|value| matches!(value, Value::Number(_)))
                .unwrap_or_else(|| text.into()),
            Kind::Flag | Kind::Format | Kind::Colour | Kind::Word(_) => text.into(),
        }
    }

    /// The option's line in the help.
    pub(crate) fn line(&self) -> String {
        let short = self.short.map_or("    ".to_owned(), |short| format!("-{short}, "));
        let value = match self.kind {
            Kind::Flag => "",
            Kind::Format => " FORMAT",
            Kind::Count(_) => " N",
            Kind::Colour => " COLOUR",
            Kind::Word(_) => " WORD",
        };
        format!("  {short}{:<22} {}", format!("{}{value}", self.long()), self.help)
    }

    pub(crate) fn schema(&self) -> Object {
        let kind = match self.kind {
            Kind::Flag => Object::new().with("type", "boolean"),
            Kind::Format => Object::new().with("type", "string"),
            Kind::Word(words) => {
                let words = words.iter().map(|word| Value::from(*word));
                Object::new().with("type", "string").with("enum", words.collect::<Vec<_>>())
            }
            Kind::Count(most) => {
                Object::new().with("type", "integer").with("minimum", 1_u32).with("maximum", most)
            }
            Kind::Colour => {
                Object::new().with("type", "string").with("pattern", "^#[0-9a-fA-F]{6}$")
            }
        };
        kind.with("description", self.help)
    }
}

#[cfg(test)]
mod tests {
    use para_json::{Limits, Value, parse};

    use super::{CHOICES, Settings};

    fn set(name: &str, json: &str) -> Result<Settings, String> {
        let choice = CHOICES.iter().find(|choice| choice.name == name).unwrap();
        let mut settings = Settings::default();
        settings
            .set(choice, &parse(json.as_bytes(), Limits::default()).map_err(|e| e.to_string())?)?;
        Ok(settings)
    }

    /// An option added to the table and forgotten in one of the two functions fails here.
    #[test]
    fn every_option_is_set_and_given_back() {
        for choice in &CHOICES {
            let json = match choice.name {
                "to" | "from" => "\"pam\"",
                "background" => "\"#0a1Bff\"",
                "chroma" => "\"half\"",
                "frame" | "max_pixels" | "quality" => "7",
                _ => "true",
            };
            let given = set(choice.name, json).unwrap().to_json().to_string();
            assert_eq!(given, format!("{{\"{}\":{}}}", choice.name, json.to_lowercase()));
        }
    }

    #[test]
    fn what_an_option_cannot_be_is_refused() {
        for (name, json) in [
            ("to", "\"nonsense\""),
            ("to", "1"),
            ("quality", "0"),
            ("quality", "101"),
            ("chroma", "\"quarter\""),
            ("frame", "0"),
            ("frame", "4294967296"),
            ("frame", "1.0"),
            ("frame", "\"1\""),
            ("max_pixels", "68719476737"),
            ("background", "\"ffffff\""),
            ("background", "\"#fffff\""),
            ("background", "\"#+fffff\""),
            ("force", "1"),
            ("force", "null"),
        ] {
            assert!(set(name, json).is_err(), "{name} {json}");
        }
        assert!(set("max_pixels", "68719476736").is_ok());
        assert!(set("frame", "4294967295").is_ok());
    }

    #[test]
    fn an_argument_means_what_json_would() {
        let frame = CHOICES.iter().find(|choice| choice.name == "frame").unwrap();
        assert_eq!(frame.value_of("3"), Value::from(3_u32));
        assert_eq!(frame.value_of("x"), Value::from("x"));
        assert_eq!(frame.value_of("true"), Value::from("true"));
    }
}
