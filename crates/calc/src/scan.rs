//! Splits a formula into words.

use std::ops::Range;

use crate::Fault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Function {
    SquareRoot,
    CubeRoot,
    Size,
    Round,
    Floor,
    Ceiling,
    Least,
    Most,
    NaturalLog,
    Log,
    BinaryLog,
    Exp,
    Sine,
    Cosine,
    Tangent,
    ArcSine,
    ArcCosine,
    ArcTangent,
}

/// What they are called, in the order of the manual.
const FUNCTIONS: [(&str, Function); 18] = [
    ("sqrt", Function::SquareRoot),
    ("cbrt", Function::CubeRoot),
    ("abs", Function::Size),
    ("round", Function::Round),
    ("floor", Function::Floor),
    ("ceil", Function::Ceiling),
    ("min", Function::Least),
    ("max", Function::Most),
    ("ln", Function::NaturalLog),
    ("log", Function::Log),
    ("log2", Function::BinaryLog),
    ("exp", Function::Exp),
    ("sin", Function::Sine),
    ("cos", Function::Cosine),
    ("tan", Function::Tangent),
    ("asin", Function::ArcSine),
    ("acos", Function::ArcCosine),
    ("atan", Function::ArcTangent),
];

impl Function {
    pub(crate) fn name(self) -> &'static str {
        FUNCTIONS.iter().find(|(_, function)| *function == self).map_or("", |(name, _)| name)
    }

    /// Whether it is given an angle.
    pub(crate) const fn takes_angle(self) -> bool {
        matches!(self, Self::Sine | Self::Cosine | Self::Tangent)
    }

    /// Whether what it gives is in the unit of what it is given.
    pub(crate) const fn keeps_unit(self) -> bool {
        matches!(
            self,
            Self::Size | Self::Round | Self::Floor | Self::Ceiling | Self::Least | Self::Most
        )
    }

    /// Whether it gives one.
    pub(crate) const fn gives_angle(self) -> bool {
        matches!(self, Self::ArcSine | Self::ArcCosine | Self::ArcTangent)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Constant {
    Pi,
    E,
    /// The last answer.
    Answer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Number {
    Whole { digits: String, base: u32 },
    Decimal { whole: String, fraction: String, exponent: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Number(Number),
    Function(Function),
    Constant(Constant),
    Plus,
    Minus,
    Times,
    Over,
    Modulo,
    Power,
    Factorial,
    Percent,
    Degrees,
    Radians,
    Open,
    Close,
    Comma,
}

#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub(crate) kind: Kind,
    /// Where it is, in bytes.
    pub(crate) at: Range<usize>,
}

/// An exponent with more digits than an `i64` holds is far beyond any number that is worked out: this one is too.
const ENDLESS: i64 = i64::MAX >> 1;

struct Scanner<'a> {
    text: &'a str,
    at: usize,
    words: Vec<Word>,
    /// For each open parenthesis, whether it is a function's, or inside of one: there a comma separates.
    open: Vec<bool>,
}

pub(crate) fn scan(text: &str) -> Result<Vec<Word>, Fault> {
    let mut scanner = Scanner { text, at: 0, words: Vec::new(), open: Vec::new() };
    while let Some(next) = scanner.rest().chars().next() {
        if next.is_whitespace() {
            scanner.at = scanner.at.saturating_add(next.len_utf8());
        } else {
            scanner.word(next)?;
        }
    }
    Ok(scanner.words)
}

impl<'a> Scanner<'a> {
    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// The characters from here on that `is_part`.
    fn run(&mut self, is_part: impl Fn(char) -> bool) -> &'a str {
        let rest = self.rest();
        let end = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
        self.at = self.at.saturating_add(end);
        rest.get(..end).unwrap_or_default()
    }

    fn skip(&mut self, start: &str) -> bool {
        let is_there = self.rest().starts_with(start);
        if is_there {
            self.at = self.at.saturating_add(start.len());
        }
        is_there
    }

    fn word(&mut self, next: char) -> Result<(), Fault> {
        let from = self.at;
        let kind = if next.is_ascii_digit() || next == '.' {
            Kind::Number(self.number()?)
        } else if next.is_alphabetic() {
            self.name()?
        } else {
            self.sign(next)?
        };
        match kind {
            Kind::Open => {
                let is_function =
                    matches!(self.words.last(), Some(Word { kind: Kind::Function(_), .. }));
                self.open.push(is_function || self.open.last() == Some(&true));
            }
            Kind::Close => {
                self.open.pop();
            }
            Kind::Number(_)
            | Kind::Function(_)
            | Kind::Constant(_)
            | Kind::Plus
            | Kind::Minus
            | Kind::Times
            | Kind::Over
            | Kind::Modulo
            | Kind::Power
            | Kind::Factorial
            | Kind::Percent
            | Kind::Degrees
            | Kind::Radians
            | Kind::Comma => {}
        }
        self.words.push(Word { kind, at: from..self.at });
        Ok(())
    }

    fn sign(&mut self, next: char) -> Result<Kind, Fault> {
        let from = self.at;
        if self.skip("**") {
            return Ok(Kind::Power);
        }
        self.at = self.at.saturating_add(next.len_utf8());
        Ok(match next {
            '+' => Kind::Plus,
            // The hyphen, and the minus sign of typeset text.
            '-' | '\u{2212}' => Kind::Minus,
            '*' | '×' | '·' | '⋅' => Kind::Times,
            '/' | '÷' => Kind::Over,
            '^' => Kind::Power,
            '!' => Kind::Factorial,
            '%' => Kind::Percent,
            '°' => Kind::Degrees,
            '√' => Kind::Function(Function::SquareRoot),
            '(' => Kind::Open,
            ')' => Kind::Close,
            ',' => Kind::Comma,
            _ => {
                let what = next.escape_debug();
                return Err(Fault::new(format!("{what} has no meaning here"), from..self.at));
            }
        })
    }

    fn name(&mut self) -> Result<Kind, Fault> {
        let from = self.at;
        let word = self.run(char::is_alphanumeric);
        let name = word.to_lowercase();
        if let Some((_, function)) = FUNCTIONS.iter().find(|(known, _)| *known == name) {
            return Ok(Kind::Function(*function));
        }
        Ok(match name.as_str() {
            "pi" | "π" => Kind::Constant(Constant::Pi),
            "e" => Kind::Constant(Constant::E),
            "ans" => Kind::Constant(Constant::Answer),
            "mod" => Kind::Modulo,
            "deg" => Kind::Degrees,
            "rad" => Kind::Radians,
            _ => return Err(Fault::new(format!("{word} is not a name I know"), from..self.at)),
        })
    }

    fn number(&mut self) -> Result<Number, Fault> {
        let from = self.at;
        for (start, base) in [("0x", 16), ("0b", 2), ("0o", 8)] {
            if self.skip(start) || self.skip(&start.to_uppercase()) {
                let digits = self.run(|c| c.is_ascii_alphanumeric());
                if digits.is_empty() || !digits.chars().all(|c| c.is_digit(base)) {
                    let message = format!("this is not a number to base {base}");
                    return Err(Fault::new(message, from..self.at));
                }
                return Ok(Number::Whole { digits: digits.to_owned(), base });
            }
        }
        let mut whole = self.run(|c| c.is_ascii_digit()).to_owned();
        if self.open.last() != Some(&true) {
            self.thousands(from, &mut whole)?;
        }
        let has_point = self.skip(".");
        let fraction = if has_point { self.run(|c| c.is_ascii_digit()) } else { "" };
        if whole.is_empty() && fraction.is_empty() {
            return Err(Fault::new("a point without digits".to_owned(), from..self.at));
        }
        if self.rest().starts_with('.') {
            let at = self.at..self.at.saturating_add(1);
            return Err(Fault::new("a second point in one number".to_owned(), at));
        }
        let fraction = fraction.to_owned();
        Ok(Number::Decimal { whole, fraction, exponent: self.exponent() })
    }

    /// The groups after `1,` in 1,234,567.
    fn thousands(&mut self, from: usize, whole: &mut String) -> Result<(), Fault> {
        // 0,500 is a half to many people, and no thousands to anyone.
        let mut is_right = (1..=3).contains(&whole.len()) && !whole.starts_with('0');
        while self.rest().starts_with(',') {
            self.skip(",");
            let group = self.run(|c| c.is_ascii_digit());
            is_right &= group.len() == 3;
            if !is_right {
                let message = "a comma separates thousands, as in 1,234.5; a fraction has a point";
                return Err(Fault::new(message.to_owned(), from..self.at));
            }
            whole.push_str(group);
        }
        Ok(())
    }

    /// `e` is an exponent's only if digits follow: `2e` is twice the constant.
    fn exponent(&mut self) -> i64 {
        let mut after = self.rest().chars();
        if !matches!(after.next(), Some('e' | 'E')) {
            return 0;
        }
        let sign = after.clone().next().filter(|c| matches!(c, '+' | '-' | '\u{2212}'));
        if sign.is_some() {
            after.next();
        }
        if !after.next().is_some_and(|c| c.is_ascii_digit()) {
            return 0;
        }
        let skipped = 1_usize.saturating_add(sign.map_or(0, char::len_utf8));
        self.at = self.at.saturating_add(skipped);
        let size = self.run(|c| c.is_ascii_digit()).parse().unwrap_or(ENDLESS).min(ENDLESS);
        if sign.is_some_and(|sign| sign != '+') { size.saturating_neg() } else { size }
    }
}
