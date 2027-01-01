//! Values as text: on one line, with no spaces.

use std::fmt::{self, Display, Formatter, Write};

use crate::{Object, Value};

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Number(number) => f.write_str(number.as_str()),
            Self::String(text) => string(text, f),
            Self::Array(items) => {
                f.write_char('[')?;
                let mut between = "";
                for item in items {
                    write!(f, "{between}{item}")?;
                    between = ",";
                }
                f.write_char(']')
            }
            Self::Object(object) => write!(f, "{object}"),
        }
    }
}

impl Display for Object {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_char('{')?;
        let mut between = "";
        for (name, value) in self.iter() {
            f.write_str(between)?;
            between = ",";
            string(name, f)?;
            write!(f, ":{value}")?;
        }
        f.write_char('}')
    }
}

/// Every control character is escaped, those too that JSON would let through (U+007F to U+009F): a
/// file's name may hold them, and a terminal that shows the answer would obey them.
fn string(text: &str, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_char('"')?;
    for c in text.chars() {
        match c {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            '\n' => f.write_str("\\n")?,
            '\r' => f.write_str("\\r")?,
            '\t' => f.write_str("\\t")?,
            c if c.is_control() => write!(f, "\\u{:04x}", u32::from(c))?,
            c => f.write_char(c)?,
        }
    }
    f.write_char('"')
}
