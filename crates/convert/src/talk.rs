//! What the two processes say to each other about fonts. The child asks on the socket that its report goes to in the end, a line
//! of JSON for each question; the parent answers with a line, and with the font behind it if the child has not had it yet.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};

use para_json::{Limits, Object, Value, parse};
use paranoid_svg::{Family as Wanted, Font, Fonts, Query};

use crate::fonts::Installed;

/// The longest line that either reads, in bytes: a question with every family that it may name, or a report.
pub(crate) const LONGEST_LINE: u64 = 1 << 16;
/// The most questions of one drawing that are answered: more than the fonts and the characters without one that any sound drawing
/// has, and a second of work where hundreds of fonts are looked through.
const MOST_QUESTIONS: u32 = 4096;
/// The most families of a question that are told, and of their names the most characters. CSS in the wild has a handful.
const MOST_FAMILIES: usize = 64;
/// See [`MOST_FAMILIES`].
const LONGEST_NAME: usize = 128;
/// The most that the fonts of one drawing may have together, in bytes. They are held in memory.
const MOST_BYTES: u64 = 1 << 29;

/// A family as CSS names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    Named(String),
    Serif,
    SansSerif,
    Cursive,
    Fantasy,
    Monospace,
}

/// The generic families' names in CSS.
const GENERIC: [(&str, Family); 5] = [
    ("serif", Family::Serif),
    ("sans-serif", Family::SansSerif),
    ("cursive", Family::Cursive),
    ("fantasy", Family::Fantasy),
    ("monospace", Family::Monospace),
];

/// A font that a drawing wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) families: Vec<Family>,
    /// 1 to 1000; 400 is regular.
    pub(crate) weight: u16,
    /// 1 to 9; 5 is normal.
    pub(crate) width: u16,
    pub(crate) is_italic: bool,
    /// One that the font has to have, as the one of this kind has not.
    pub(crate) character: Option<char>,
}

impl Ask {
    fn new(query: &Query<'_>, character: Option<char>) -> Self {
        let family = |own: &Wanted<'_>| match own {
            Wanted::Name(name) => Family::Named(name.chars().take(LONGEST_NAME).collect()),
            Wanted::Serif => Family::Serif,
            Wanted::SansSerif => Family::SansSerif,
            Wanted::Cursive => Family::Cursive,
            Wanted::Fantasy => Family::Fantasy,
            Wanted::Monospace => Family::Monospace,
        };
        Self {
            families: query.families.iter().take(MOST_FAMILIES).map(family).collect(),
            weight: query.weight,
            width: query.width,
            is_italic: query.italic,
            character,
        }
    }

    pub(crate) fn to_json(&self) -> Object {
        let families = self.families.iter().map(|family| {
            let generic = GENERIC.iter().find(|(_, own)| own == family);
            match (family, generic) {
                (Family::Named(name), _) => Object::new().with("name", name.as_str()),
                (_, generic) => Object::new().with("generic", generic.map(|(name, _)| *name)),
            }
        });
        Object::new()
            .with("families", families.map(Value::from).collect::<Vec<_>>())
            .with("weight", u32::from(self.weight))
            .with("width", u32::from(self.width))
            .with("italic", self.is_italic)
            .with("character", self.character.map(String::from))
    }

    /// Reads a question back. It comes from the child, and may be anything.
    pub(crate) fn from_json(text: &[u8]) -> Option<Self> {
        let object = object(text)?;
        let number = |name: &str| u16::try_from(number(&object, name)?).ok();
        let Value::Array(families) = object.get("families")? else { return None };
        let families = families.iter().map(|family| {
            let Value::Object(family) = family else { return None };
            match (family.get("name"), family.get("generic")) {
                (Some(Value::String(name)), None) => Some(Family::Named(name.clone())),
                (None, Some(Value::String(name))) => {
                    GENERIC.iter().find(|(own, _)| own == name).map(|(_, own)| own.clone())
                }
                _ => None,
            }
        });
        let Some(Value::Bool(is_italic)) = object.get("italic") else { return None };
        let character = match object.get("character")? {
            Value::Null => None,
            Value::String(text) => {
                let mut characters = text.chars();
                Some(characters.next().filter(|_| characters.next().is_none())?)
            }
            Value::Bool(_) | Value::Number(_) | Value::Array(_) | Value::Object(_) => return None,
        };
        Some(Self {
            families: families.collect::<Option<_>>()?,
            weight: number("weight")?,
            width: number("width")?,
            is_italic: *is_italic,
            character,
        })
    }
}

fn object(text: &[u8]) -> Option<Object> {
    let value = parse(text, Limits { depth: 4, ..Limits::default() }).ok()?;
    if let Value::Object(object) = value { Some(object) } else { None }
}

fn number(object: &Object, name: &str) -> Option<u64> {
    if let Value::Number(number) = object.get(name)? { number.as_u64() } else { None }
}

/// The child's side: a source of fonts for paranoid-svg.
#[derive(Debug)]
pub(crate) struct Asked {
    /// Gone once anything went wrong with it: no more is asked then.
    talk: RefCell<Option<BufReader<File>>>,
    /// The files had so far, by the parent's numbers.
    files: RefCell<BTreeMap<u64, &'static [u8]>>,
    /// Another font was taken for one that the drawing names.
    is_other: Cell<bool>,
}

impl Asked {
    /// Asks on standard error. To be made before the process is confined, and [`Asked::descriptor`] be allowed.
    pub(crate) fn parent() -> Self {
        let own = io::stderr().as_fd().try_clone_to_owned();
        // Without it there are no fonts, which is told like any that is missing.
        Self {
            talk: RefCell::new(own.ok().map(|own| BufReader::new(own.into()))),
            ..Self::nobody()
        }
    }

    /// Nobody is asked, and there are no fonts.
    pub(crate) fn nobody() -> Self {
        let files = RefCell::new(BTreeMap::new());
        Self { talk: RefCell::new(None), files, is_other: Cell::new(false) }
    }

    /// Has `own` use what it asks on.
    pub(crate) fn with_descriptor<T>(&self, own: impl FnOnce(Option<BorrowedFd<'_>>) -> T) -> T {
        own(self.talk.borrow().as_ref().map(|talk| talk.get_ref().as_fd()))
    }

    pub(crate) fn is_other(&self) -> bool {
        self.is_other.get()
    }

    fn ask(&self, ask: &Ask) -> Option<Font<'static>> {
        let mut talk = self.talk.borrow_mut();
        let answer = self.answer(talk.as_mut()?, ask);
        if answer.is_err() {
            // What comes next on the line could be the middle of a font.
            *talk = None;
        }
        answer.ok().flatten()
    }

    /// The font, if there is one. An error if that was no answer.
    fn answer(&self, talk: &mut BufReader<File>, ask: &Ask) -> io::Result<Option<Font<'static>>> {
        let odd = || io::Error::from(io::ErrorKind::InvalidData);
        talk.get_mut().write_all(format!("{}\n", ask.to_json()).as_bytes())?;
        let mut line = Vec::new();
        talk.by_ref().take(LONGEST_LINE).read_until(b'\n', &mut line)?;
        let answer = object(&line).ok_or_else(odd)?;
        let Some(file) = number(&answer, "file") else { return Ok(None) };
        let index = number(&answer, "index").and_then(|own| u32::try_from(own).ok());
        let index = index.ok_or_else(odd)?;
        let mut files = self.files.borrow_mut();
        if let Some(length) = number(&answer, "length") {
            let length = usize::try_from(length).map_err(io::Error::other)?;
            let mut data = Vec::new();
            data.try_reserve_exact(length)?;
            data.resize(length, 0);
            talk.read_exact(&mut data)?;
            // The process is one file's alone, and ends with it.
            files.insert(file, data.leak());
        }
        if ask.character.is_none() && answer.get("exact") != Some(&Value::Bool(true)) {
            self.is_other.set(true);
        }
        let data = files.get(&file).ok_or_else(odd)?;
        Ok(Some(Font { data, index }))
    }
}

impl Fonts for Asked {
    fn find(&self, query: &Query<'_>) -> Option<Font<'_>> {
        self.ask(&Ask::new(query, None))
    }

    fn with(&self, c: char, query: &Query<'_>) -> Option<Font<'_>> {
        self.ask(&Ask::new(query, Some(c)))
    }
}

/// The parent's side, for one child.
pub(crate) struct Answering {
    questions: u32,
    /// What may still be sent.
    bytes: u64,
    /// Which files the child has.
    sent: Vec<usize>,
}

impl Answering {
    pub(crate) fn new() -> Self {
        Self { questions: 0, bytes: MOST_BYTES, sent: Vec::new() }
    }

    /// Answers a question. An error ends the talk: the child would not know where the next answer begins.
    pub(crate) fn answer(
        &mut self,
        ask: &Ask,
        all: &Installed,
        to: &mut impl Write,
    ) -> io::Result<()> {
        self.questions = self.questions.saturating_add(1);
        let found = if self.questions > MOST_QUESTIONS { None } else { all.find(ask) };
        let Some(found) = found else { return writeln!(to, "{{}}") };
        let number = u64::try_from(found.file).unwrap_or(u64::MAX);
        let answer = Object::new()
            .with("file", number)
            .with("index", found.index)
            .with("exact", found.is_exact);
        if self.sent.contains(&found.file) {
            return writeln!(to, "{answer}");
        }
        let opened = all.open(found.file).ok().filter(|(_, length)| *length <= self.bytes);
        let Some((font, length)) = opened else { return writeln!(to, "{{}}") };
        self.bytes = self.bytes.saturating_sub(length);
        writeln!(to, "{}", answer.with("length", length))?;
        if io::copy(&mut font.take(length), to)? != length {
            // It became shorter meanwhile.
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.sent.push(found.file);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Ask, Family, GENERIC};

    #[test]
    fn a_question_is_read_back_as_it_was_asked() {
        let mut families: Vec<Family> = GENERIC.iter().map(|(_, own)| own.clone()).collect();
        families.push(Family::Named("serif".to_owned()));
        let ask = Ask { families, weight: 1000, width: 9, is_italic: true, character: Some('"') };
        for ask in [ask.clone(), Ask { families: vec![], character: None, ..ask }] {
            assert_eq!(Ask::from_json(ask.to_json().to_string().as_bytes()), Some(ask));
        }
    }

    #[test]
    fn what_is_no_question_is_not_answered() {
        let ask = Ask {
            families: vec![Family::Serif],
            weight: 1,
            width: 1,
            is_italic: true,
            character: None,
        };
        let sound = ask.to_json().to_string();
        for (from, to) in [
            ("{", ""),
            ("\"serif\"", "\"nonsense\""),
            ("generic", "other"),
            ("\"weight\":1", "\"weight\":65536"),
            ("true", "1"),
            ("null", "\"ab\""),
            ("null", "\"\""),
            ("null", "1"),
            ("[{", "[1,{"),
        ] {
            assert!(sound.contains(from), "{from}");
            assert_eq!(Ask::from_json(sound.replacen(from, to, 1).as_bytes()), None, "{to}");
        }
    }
}
