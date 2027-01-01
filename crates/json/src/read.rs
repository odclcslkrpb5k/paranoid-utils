//! Text to values.

use std::array::IntoIter;
use std::char::DecodeUtf16;
use std::collections::BTreeSet;
use std::fmt;

use crate::{Number, Object, Value};

/// What one document may cost. A caller that knows its documents sets these lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The longest text, in bytes.
    pub bytes: usize,
    /// How many arrays and objects may be open at once. They are read by recursion, so this also
    /// keeps the stack from running out.
    pub depth: usize,
    /// How many values and member names there may be in all. Each takes some tens of bytes of memory,
    /// and as few as two of text.
    pub values: usize,
}

impl Default for Limits {
    /// Far above any request a person or a program writes, and some 100 MB of memory at the worst.
    fn default() -> Self {
        Self { bytes: 16 << 20, depth: 64, values: 1_000_000 }
    }
}

/// What is wrong with a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Nothing, or only space.
    Empty,
    /// It ends before the document does.
    Ended,
    /// Something else was needed here.
    Expected(&'static str),
    /// There is more after the document.
    Trailing,
    /// A number that JSON does not write so, such as `01`, `.5` or `1.`.
    BadNumber,
    /// A backslash before something it cannot stand before.
    BadEscape,
    /// Half of a pair of escapes that only together name a character.
    HalfPair,
    /// A control character in a string, which has to be escaped.
    Control,
    /// A member named twice in one object.
    Repeated,
    /// Not UTF-8.
    NotUtf8,
    /// Over [`Limits::bytes`].
    TooLong,
    /// Over [`Limits::depth`].
    TooDeep,
    /// Over [`Limits::values`].
    TooMany,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "there is nothing to read",
            Self::Ended => "the text ends before the JSON does",
            Self::Expected(what) => return write!(f, "expected {what}"),
            Self::Trailing => "there is something after the end of the JSON",
            Self::BadNumber => "not a number as JSON writes them",
            Self::BadEscape => "not an escape that JSON has",
            Self::HalfPair => "half of a surrogate pair",
            Self::Control => "a control character in a string has to be escaped",
            Self::Repeated => "this member is there twice",
            Self::NotUtf8 => "not UTF-8",
            Self::TooLong => "the text is too long",
            Self::TooDeep => "nested too deeply",
            Self::TooMany => "too many values",
        })
    }
}

/// What is wrong with a text, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    pub kind: Kind,
    /// From 1.
    pub line: usize,
    /// In characters, from 1.
    pub column: usize,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (line {}, column {})", self.kind, self.line, self.column)
    }
}

impl std::error::Error for Error {}

/// Reads one document, with nothing but space around it. A byte order mark before it is passed over,
/// as RFC 8259 allows.
///
/// # Errors
/// As [`Kind`] says, at the first place that is wrong.
pub fn parse(bytes: &[u8], limits: Limits) -> Result<Value, Error> {
    if bytes.len() > limits.bytes {
        // Where it is too long says nothing, and finding the line would read all of it.
        return Err(Error { kind: Kind::TooLong, line: 1, column: 1 });
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let sound = bytes.get(..error.valid_up_to()).unwrap_or_default();
            return Err(locate(Kind::NotUtf8, &String::from_utf8_lossy(sound)));
        }
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader { text, at: 0, open: 0, values: 0, limits };
    reader
        .document()
        .map_err(|kind| locate(kind, text.get(..reader.at.min(text.len())).unwrap_or_default()))
}

/// An error just after `before`.
fn locate(kind: Kind, before: &str) -> Error {
    let last = before.rsplit('\n').next().unwrap_or_default();
    Error {
        kind,
        line: before.matches('\n').count().saturating_add(1),
        column: last.chars().count().saturating_add(1),
    }
}

/// The one character that `units` are.
fn only<const N: usize>(mut units: DecodeUtf16<IntoIter<u16, N>>) -> Result<char, Kind> {
    match (units.next(), units.next()) {
        (Some(Ok(character)), None) => Ok(character),
        _ => Err(Kind::HalfPair),
    }
}

/// Reads from `at` on. After an error `at` is where it is, always between two characters.
struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// Arrays and objects not yet closed.
    open: usize,
    /// Values and names so far.
    values: usize,
    limits: Limits,
}

impl<'a> Reader<'a> {
    fn document(&mut self) -> Result<Value, Kind> {
        self.space();
        if self.peek().is_none() {
            return Err(Kind::Empty);
        }
        let value = self.value()?;
        self.space();
        if self.peek().is_some() { Err(Kind::Trailing) } else { Ok(value) }
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip(&mut self, bytes: usize) {
        self.at = self.at.saturating_add(bytes);
    }

    /// Passes over `byte` if it is next.
    fn take(&mut self, byte: u8) -> bool {
        let is_next = self.peek() == Some(byte);
        if is_next {
            self.skip(1);
        }
        is_next
    }

    /// Passes over bytes while they are `wanted`, and gives them. They must be ASCII, or whole
    /// characters.
    fn run(&mut self, wanted: impl Fn(u8) -> bool) -> &'a str {
        let rest = self.text.get(self.at..).unwrap_or_default();
        let length = rest.bytes().position(|byte| !wanted(byte)).unwrap_or(rest.len());
        self.skip(length);
        rest.get(..length).unwrap_or_default()
    }

    fn space(&mut self) {
        self.run(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'));
    }

    /// The error for finding something other than `what`.
    fn expected(&self, what: &'static str) -> Kind {
        if self.peek().is_none() { Kind::Ended } else { Kind::Expected(what) }
    }

    fn count(&mut self) -> Result<(), Kind> {
        if self.values >= self.limits.values {
            return Err(Kind::TooMany);
        }
        self.values = self.values.saturating_add(1);
        Ok(())
    }

    fn value(&mut self) -> Result<Value, Kind> {
        self.count()?;
        match self.peek() {
            Some(b'{') => self.nested(Self::object),
            Some(b'[') => self.nested(Self::array),
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => self.number().map(Value::Number),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'n') => self.word("null", Value::Null),
            _ => Err(self.expected("a value")),
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, Kind> {
        let rest = self.text.get(self.at..).unwrap_or_default();
        if rest.starts_with(word) {
            self.skip(word.len());
            Ok(value)
        } else {
            Err(Kind::Expected("a value"))
        }
    }

    /// Reads what is inside a bracket that is next, one level deeper.
    fn nested(&mut self, inside: fn(&mut Self) -> Result<Value, Kind>) -> Result<Value, Kind> {
        if self.open >= self.limits.depth {
            return Err(Kind::TooDeep);
        }
        self.open = self.open.saturating_add(1);
        self.skip(1);
        self.space();
        let value = inside(self)?;
        self.open = self.open.saturating_sub(1);
        Ok(value)
    }

    fn array(&mut self) -> Result<Value, Kind> {
        let mut items = Vec::new();
        if self.take(b']') {
            return Ok(Value::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.space();
            if self.take(b']') {
                return Ok(Value::Array(items));
            }
            if !self.take(b',') {
                return Err(self.expected("a comma or a closing bracket"));
            }
            self.space();
        }
    }

    fn object(&mut self) -> Result<Value, Kind> {
        let mut members = Vec::new();
        let mut names = BTreeSet::new();
        if self.take(b'}') {
            return Ok(Value::Object(Object::from_members(members)));
        }
        loop {
            let start = self.at;
            self.count()?;
            if self.peek() != Some(b'"') {
                return Err(self.expected("a member's name in double quotes"));
            }
            let name = self.string()?;
            if !names.insert(name.clone()) {
                self.at = start;
                return Err(Kind::Repeated);
            }
            self.space();
            if !self.take(b':') {
                return Err(self.expected("a colon"));
            }
            self.space();
            members.push((name, self.value()?));
            self.space();
            if self.take(b'}') {
                return Ok(Value::Object(Object::from_members(members)));
            }
            if !self.take(b',') {
                return Err(self.expected("a comma or a closing brace"));
            }
            self.space();
        }
    }

    fn number(&mut self) -> Result<Number, Kind> {
        let start = self.at;
        self.take(b'-');
        // A whole part of more than one digit does not begin with 0.
        let whole = self.run(|byte| byte.is_ascii_digit());
        let mut is_sound = !whole.is_empty() && (whole.len() == 1 || !whole.starts_with('0'));
        if self.take(b'.') {
            is_sound &= !self.run(|byte| byte.is_ascii_digit()).is_empty();
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'-') {
                self.take(b'+');
            }
            is_sound &= !self.run(|byte| byte.is_ascii_digit()).is_empty();
        }
        if !is_sound {
            self.at = start;
            return Err(Kind::BadNumber);
        }
        Ok(Number::from_json(self.text.get(start..self.at).unwrap_or_default()))
    }

    /// A string, whose opening quote is next.
    fn string(&mut self) -> Result<String, Kind> {
        self.skip(1);
        let mut string = String::new();
        loop {
            string.push_str(self.run(|byte| !matches!(byte, b'"' | b'\\' | 0..=0x1f)));
            match self.peek() {
                Some(b'"') => {
                    self.skip(1);
                    return Ok(string);
                }
                Some(b'\\') => string.push(self.escape()?),
                Some(_) => return Err(Kind::Control),
                None => return Err(Kind::Ended),
            }
        }
    }

    /// The character that an escape stands for, whose backslash is next.
    fn escape(&mut self) -> Result<char, Kind> {
        let start = self.at;
        self.skip(1);
        let plain = match self.peek() {
            Some(byte @ (b'"' | b'\\' | b'/')) => char::from(byte),
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                let found = self.unicode();
                if found.is_err() {
                    self.at = start;
                }
                return found;
            }
            Some(_) => {
                self.at = start;
                return Err(Kind::BadEscape);
            }
            None => return Err(Kind::Ended),
        };
        self.skip(1);
        Ok(plain)
    }

    /// One `uXXXX`, or two with a backslash between them where the first is half of a pair.
    fn unicode(&mut self) -> Result<char, Kind> {
        let first = self.unit()?;
        if !(0xd800..0xdc00).contains(&first) {
            return only(char::decode_utf16([first]));
        }
        if !(self.take(b'\\') && self.peek() == Some(b'u')) {
            return Err(Kind::HalfPair);
        }
        only(char::decode_utf16([first, self.unit()?]))
    }

    /// The number in `uXXXX`, whose `u` is next.
    fn unit(&mut self) -> Result<u16, Kind> {
        self.skip(1);
        let digits = self.text.get(self.at..self.at.saturating_add(4)).unwrap_or_default();
        if digits.len() != 4 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Kind::BadEscape);
        }
        self.skip(4);
        u16::from_str_radix(digits, 16).map_err(|_not_hex| Kind::BadEscape)
    }
}
