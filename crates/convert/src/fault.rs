//! What can go wrong with a request or with one file, by codes that programs may branch on.

use para_json::{Object, Value};

/// Why something was not done. A code, once released, keeps its name and its meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Code {
    // Of a request: nothing was touched.
    Usage,
    InvalidJson,
    InvalidRequest,
    // Of one file.
    Format,
    InputUnreadable,
    OutputExists,
    OutputUnwritable,
    UnknownInput,
    Unsupported,
    Corrupt,
    Damaged,
    TooLarge,
    TooMuchWork,
    OutOfMemory,
    NoSuchFrame,
    Loss,
    NotConfined,
    ConverterCrashed,
}

impl Code {
    /// Every code, for `--formats --json`, `--schema` and for reading one back.
    pub(crate) const ALL: [Self; 18] = [
        Self::Usage,
        Self::InvalidJson,
        Self::InvalidRequest,
        Self::Format,
        Self::InputUnreadable,
        Self::OutputExists,
        Self::OutputUnwritable,
        Self::UnknownInput,
        Self::Unsupported,
        Self::Corrupt,
        Self::Damaged,
        Self::TooLarge,
        Self::TooMuchWork,
        Self::OutOfMemory,
        Self::NoSuchFrame,
        Self::Loss,
        Self::NotConfined,
        Self::ConverterCrashed,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::InvalidJson => "invalid_json",
            Self::InvalidRequest => "invalid_request",
            Self::Format => "format",
            Self::InputUnreadable => "input_unreadable",
            Self::OutputExists => "output_exists",
            Self::OutputUnwritable => "output_unwritable",
            Self::UnknownInput => "unknown_input",
            Self::Unsupported => "unsupported",
            Self::Corrupt => "corrupt",
            Self::Damaged => "damaged",
            Self::TooLarge => "too_large",
            Self::TooMuchWork => "too_much_work",
            Self::OutOfMemory => "out_of_memory",
            Self::NoSuchFrame => "no_such_frame",
            Self::Loss => "loss",
            Self::NotConfined => "not_confined",
            Self::ConverterCrashed => "converter_crashed",
        }
    }
}

/// A code, and a sentence for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub(crate) code: Code,
    pub(crate) message: String,
    /// Line and column, where the fault is in a text that was sent.
    pub(crate) place: Option<(usize, usize)>,
}

impl Fault {
    pub(crate) fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), place: None }
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut object =
            Object::new().with("code", self.code.name()).with("message", self.message.as_str());
        if let Some((line, column)) = self.place {
            object.set("line", u64::try_from(line).unwrap_or(u64::MAX));
            object.set("column", u64::try_from(column).unwrap_or(u64::MAX));
        }
        object.into()
    }

    /// Reads back what [`Fault::to_json`] gave, of a fault with no place.
    pub(crate) fn from_json(value: &Value) -> Option<Self> {
        let Value::Object(object) = value else { return None };
        let (Some(Value::String(code)), Some(Value::String(message))) =
            (object.get("code"), object.get("message"))
        else {
            return None;
        };
        let code = Code::ALL.into_iter().find(|known| known.name() == code)?;
        Some(Self::new(code, message.as_str()))
    }
}
