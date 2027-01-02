//! Reads the words of a formula into a tree.
//!
//! ```text
//! line     = sum [rad] [=]
//! sum      = product { (+ | -) product }
//! product  = signed { (* | / | mod) signed }
//! signed   = { - | + } joined
//! joined   = power { power }            only before a name or a parenthesis: 2pi, 2(3+4)
//! power    = postfix [ ^ { - | + } power ]
//! postfix  = atom { ! | % | deg }
//! atom     = number | constant | ( sum [rad] ) | function ( sum [rad] { , sum [rad] } )
//! ```

use std::ops::Range;

use crate::Fault;
use crate::scan::{Constant, Function, Kind, Number, Word, scan};

/// How deep a formula may be nested. Nobody types half as much, and the calls that read and work it out stay within any stack.
const MOST_DEPTH: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    Times,
    Over,
    Modulo,
}

#[derive(Debug)]
pub(crate) struct Node {
    pub(crate) form: Form,
    /// Where it is in the formula, in bytes.
    pub(crate) at: Range<usize>,
}

#[derive(Debug)]
pub(crate) enum Form {
    Number(Number),
    Constant(Constant),
    /// Each with whether it is taken off.
    Sum(Vec<(bool, Node)>),
    /// The first is multiplied.
    Product(Vec<(Join, Node)>),
    Negative(Box<Node>),
    Power(Box<Node>, Box<Node>),
    Factorial(Box<Node>),
    Percent(Box<Node>),
    /// Said to be in degrees, which every angle is anyway.
    Degrees(Box<Node>),
    /// So many radians, as an angle in degrees.
    Radians(Box<Node>),
    /// What is in parentheses.
    Group(Box<Node>),
    Call(Function, Vec<Node>),
}

#[derive(Debug)]
pub(crate) struct Tree {
    pub(crate) root: Node,
    /// The formula as it was read: every angle without a unit has one.
    pub(crate) text: String,
}

struct Reader<'a> {
    text: &'a str,
    words: &'a [Word],
    at: usize,
    depth: u32,
    /// Angles without a unit: where each ends, and whether it is one number, or something in parentheses.
    angles: Vec<(usize, bool)>,
    has_unit: bool,
}

pub(crate) fn read(text: &str) -> Result<Tree, Fault> {
    // Many copy a formula with its equals sign.
    let text = text.trim();
    let text = text.strip_suffix('=').unwrap_or(text).trim_end();
    let words = scan(text)?;
    let mut reader =
        Reader { text, words: &words, at: 0, depth: 0, angles: Vec::new(), has_unit: false };
    let root = reader.sum_with_unit()?;
    if let Some(word) = reader.words.get(reader.at) {
        return Err(unexpected(word));
    }
    let text = with_units(text, reader.angles);
    Ok(Tree { root, text })
}

fn with_units(text: &str, mut angles: Vec<(usize, bool)>) -> String {
    // Angles may be inside of others, which are read to their ends later.
    angles.sort_by_key(|(end, _)| *end);
    let mut whole = String::new();
    let mut from = 0;
    for (end, is_simple) in angles {
        whole.push_str(text.get(from..end).unwrap_or_default());
        // After a sum the word, as with radians: the sign would seem to belong to its last number alone.
        whole.push_str(if is_simple { "°" } else { " deg" });
        from = end;
    }
    whole.push_str(text.get(from..).unwrap_or_default());
    whole
}

/// Whether there is an angle in it that is in degrees, whatever unit follows.
fn is_angle(node: &Node) -> bool {
    match &node.form {
        Form::Degrees(_) | Form::Radians(_) => true,
        Form::Number(_) | Form::Constant(_) => false,
        Form::Sum(parts) => parts.iter().any(|(_, part)| is_angle(part)),
        Form::Product(parts) => parts.iter().any(|(_, part)| is_angle(part)),
        Form::Power(base, exponent) => is_angle(base) || is_angle(exponent),
        Form::Negative(of) | Form::Factorial(of) | Form::Percent(of) | Form::Group(of) => {
            is_angle(of)
        }
        Form::Call(function, of) => {
            function.gives_angle() || function.keeps_unit() && of.iter().any(is_angle)
        }
    }
}

fn over(first: &Node, last: &Node) -> Range<usize> {
    first.at.start..last.at.end
}

impl Reader<'_> {
    fn next(&self) -> Option<&Kind> {
        self.words.get(self.at).map(|word| &word.kind)
    }

    fn step(&mut self) {
        self.at = self.at.saturating_add(1);
    }

    fn skip(&mut self, kind: &Kind) -> bool {
        let is_there = self.next() == Some(kind);
        if is_there {
            self.step();
        }
        is_there
    }

    /// Where the word that was read last ends.
    fn end(&self) -> usize {
        self.at.checked_sub(1).and_then(|at| self.words.get(at)).map_or(0, |word| word.at.end)
    }

    fn start(&self) -> usize {
        self.words.get(self.at).map_or(self.text.len(), |word| word.at.start)
    }

    fn part(&self, at: Range<usize>) -> &str {
        self.text.get(at).unwrap_or_default()
    }

    fn missing(&self, what: &str) -> Fault {
        let at = self.start();
        Fault::new(format!("{what} is missing here"), at..at)
    }

    /// Goes one level deeper for `read`.
    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T, Fault>) -> Result<T, Fault> {
        if self.depth >= MOST_DEPTH {
            let at = self.start();
            return Err(Fault::new("this is nested too deep".to_owned(), at..self.text.len()));
        }
        self.depth = self.depth.saturating_add(1);
        let result = read(self);
        self.depth = self.depth.saturating_sub(1);
        result
    }

    fn sum_with_unit(&mut self) -> Result<Node, Fault> {
        let sum = self.sum()?;
        if self.skip(&Kind::Radians) {
            if is_angle(&sum) {
                let message = "part of this is in degrees: put parentheses around what is in radians, as in 30° + (pi/6 rad)";
                return Err(Fault::new(message.to_owned(), sum.at.start..self.end()));
            }
            self.has_unit = true;
            let at = sum.at.start..self.end();
            return Ok(Node { form: Form::Radians(Box::new(sum)), at });
        }
        Ok(sum)
    }

    fn sum(&mut self) -> Result<Node, Fault> {
        let first = self.product()?;
        let mut parts = vec![(false, first)];
        loop {
            let is_less = match self.next() {
                Some(Kind::Plus) => false,
                Some(Kind::Minus) => true,
                _ => break,
            };
            self.step();
            parts.push((is_less, self.product()?));
        }
        Ok(joined(parts, Form::Sum))
    }

    fn product(&mut self) -> Result<Node, Fault> {
        let first = self.signed(None)?;
        let mut parts = vec![(Join::Times, first)];
        loop {
            let join = match self.next() {
                Some(Kind::Times) => Join::Times,
                Some(Kind::Over) => Join::Over,
                Some(Kind::Modulo) => Join::Modulo,
                _ => break,
            };
            self.step();
            let left = parts.first().map(|(_, first)| first.at.start..self.end());
            parts.push((join, self.signed(left.filter(|_| join != Join::Times))?));
        }
        Ok(joined(parts, Form::Product))
    }

    /// `divided` is what stands before it, with the sign, if that divides.
    fn signed(&mut self, divided: Option<Range<usize>>) -> Result<Node, Fault> {
        let from = self.start();
        if self.skip(&Kind::Plus) {
            return self.deeper(|reader| reader.signed(divided));
        }
        if self.skip(&Kind::Minus) {
            let of = self.deeper(|reader| reader.signed(divided))?;
            let at = from..of.at.end;
            return Ok(Node { form: Form::Negative(Box::new(of)), at });
        }
        let first = self.power()?;
        let mut parts = vec![(Join::Times, first)];
        while let Some(Kind::Open | Kind::Function(_) | Kind::Constant(_)) = self.next() {
            let before = parts.last().map(|(_, last)| self.ambiguous(last, divided.as_ref()));
            let next = self.power()?;
            if let Some(Some(message)) = before {
                let first = parts.first().map_or(next.at.start, |(_, first)| first.at.start);
                let whole = divided.map_or(first, |left| left.start)..next.at.end;
                let (left, right) =
                    (self.part(whole.start..self.before(&next)), self.part(next.at.clone()));
                return Err(Fault::new(message.told(left.trim_end(), right), whole));
            }
            parts.push((Join::Times, next));
        }
        Ok(joined(parts, Form::Product))
    }

    /// Where the word before `node` ends.
    fn before(&self, node: &Node) -> usize {
        let word = self.words.iter().take_while(|word| word.at.end <= node.at.start).last();
        word.map_or(0, |word| word.at.end)
    }

    /// Why what follows `left` without an operator can be read two ways.
    fn ambiguous(&self, left: &Node, divided: Option<&Range<usize>>) -> Option<Ambiguous> {
        if let Form::Percent(_) = left.form {
            return Some(Ambiguous::Percent);
        }
        if let Form::Power(..) = left.form {
            return Some(Ambiguous::Power);
        }
        divided.map(|before| {
            let sign = before.end.saturating_sub(1);
            let is_slash = self.part(sign..before.end) == "/";
            if is_slash { Ambiguous::Slash } else { Ambiguous::Division }
        })
    }

    fn power(&mut self) -> Result<Node, Fault> {
        let base = self.postfix()?;
        if !self.skip(&Kind::Power) {
            return Ok(base);
        }
        let exponent = self.deeper(Self::exponent)?;
        let at = over(&base, &exponent);
        Ok(Node { form: Form::Power(Box::new(base), Box::new(exponent)), at })
    }

    fn exponent(&mut self) -> Result<Node, Fault> {
        let from = self.start();
        if self.skip(&Kind::Plus) {
            return self.deeper(Self::exponent);
        }
        if self.skip(&Kind::Minus) {
            let of = self.deeper(Self::exponent)?;
            let at = from..of.at.end;
            return Ok(Node { form: Form::Negative(Box::new(of)), at });
        }
        self.power()
    }

    fn postfix(&mut self) -> Result<Node, Fault> {
        let mut node = self.atom()?;
        // Each once: 3!! is another function in mathematics, and the others mean nothing twice. So this is never deep.
        let mut seen = Vec::new();
        while let Some(kind @ (Kind::Factorial | Kind::Percent | Kind::Degrees)) = self.next() {
            let kind = kind.clone();
            let sign = self.start();
            self.step();
            if seen.contains(&kind) {
                let message = "twice the same sign: put parentheses around what comes before it";
                return Err(Fault::new(message.to_owned(), sign..self.end()));
            }
            let at = node.at.start..self.end();
            node.at = at.clone();
            if kind == Kind::Factorial {
                node = Node { form: Form::Factorial(Box::new(node)), at };
            } else if kind == Kind::Percent {
                node = Node { form: Form::Percent(Box::new(node)), at };
            } else {
                self.has_unit = true;
                node = Node { form: Form::Degrees(Box::new(node)), at };
            }
            seen.push(kind);
        }
        if let Form::Percent(_) = node.form {
            self.is_remainder(&node)?;
        }
        Ok(node)
    }

    /// Refuses `7 % 3`, and `7 % -3`, which looks like it: with a space before the sign of a number and none after.
    fn is_remainder(&self, percent: &Node) -> Result<(), Fault> {
        let end = percent.at.end;
        let mut next = self.words.get(self.at..).unwrap_or_default().iter();
        let first = next.next();
        let is_one = match first.map(|word| &word.kind) {
            Some(Kind::Number(_)) => true,
            Some(Kind::Plus | Kind::Minus) => {
                let sign = first.map_or(end..end, |word| word.at.clone());
                let number = next.next().filter(|word| matches!(word.kind, Kind::Number(_)));
                sign.start > end && number.is_some_and(|word| word.at.start == sign.end)
            }
            _ => false,
        };
        if is_one {
            let message =
                "% is per cent: write 7 mod 3 for what is left over, or 7% - 3 to take off 3";
            return Err(Fault::new(message.to_owned(), percent.at.clone()));
        }
        Ok(())
    }

    fn atom(&mut self) -> Result<Node, Fault> {
        let Some(word) = self.words.get(self.at) else { return Err(self.missing("a number")) };
        let from = word.at.start;
        self.step();
        let form = match &word.kind {
            Kind::Number(number) => Form::Number(number.clone()),
            Kind::Constant(constant) => Form::Constant(*constant),
            Kind::Open => {
                let inner = self.deeper(Self::sum_with_unit)?;
                self.close(from)?;
                Form::Group(Box::new(inner))
            }
            Kind::Function(function) => self.call(*function, from)?,
            Kind::Close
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
            | Kind::Comma => {
                self.at = self.at.saturating_sub(1);
                return Err(self.missing("a number"));
            }
        };
        Ok(Node { form, at: from..self.end() })
    }

    fn close(&mut self, from: usize) -> Result<(), Fault> {
        if self.skip(&Kind::Close) {
            return Ok(());
        }
        if let Some(word) = self.words.get(self.at) {
            return Err(unexpected(word));
        }
        let message = "this parenthesis is never closed".to_owned();
        Err(Fault::new(message, from..from.saturating_add(1)))
    }

    fn call(&mut self, function: Function, from: usize) -> Result<Form, Fault> {
        let name = function.name();
        let open = self.start();
        if !self.skip(&Kind::Open) {
            let message = format!("{name} needs parentheses: {name}(...)");
            return Err(Fault::new(message, from..self.end()));
        }
        let had_unit = std::mem::take(&mut self.has_unit);
        let mut of = Vec::new();
        loop {
            of.push(self.deeper(Self::sum_with_unit)?);
            if !self.skip(&Kind::Comma) {
                break;
            }
        }
        self.close(open)?;
        let takes_many = matches!(function, Function::Least | Function::Most);
        if of.len() > 1 && !takes_many {
            let message =
                format!("{name} takes one number; inside of a function a comma separates two");
            return Err(Fault::new(message, from..self.end()));
        }
        if let (true, false, [angle]) = (function.takes_angle(), self.has_unit, of.as_slice()) {
            let is_simple = matches!(
                angle.form,
                Form::Number(_) | Form::Constant(_) | Form::Group(_) | Form::Call(..)
            );
            self.angles.push((angle.at.end, is_simple));
        }
        // A unit in here says nothing of what is around.
        self.has_unit = had_unit;
        Ok(Form::Call(function, of))
    }
}

/// What is wrong with a word that can't follow the ones before.
fn unexpected(word: &Word) -> Fault {
    let message = match word.kind {
        Kind::Close => "this parenthesis was never opened",
        Kind::Comma => "a comma stands between a function's numbers, or between thousands",
        Kind::Radians => "rad belongs at the end: of a formula, or of what is in parentheses",
        Kind::Number(_) => "an operator is missing before this number",
        Kind::Function(_)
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
        | Kind::Open => "this can't stand here",
    };
    Fault::new(message.to_owned(), word.at.clone())
}

/// One part alone is itself.
fn joined<T>(mut parts: Vec<(T, Node)>, form: impl FnOnce(Vec<(T, Node)>) -> Form) -> Node {
    if parts.len() == 1
        && let Some((_, only)) = parts.pop()
    {
        return only;
    }
    let at = match (parts.first(), parts.last()) {
        (Some((_, first)), Some((_, last))) => over(first, last),
        _ => 0..0,
    };
    Node { form: form(parts), at }
}

enum Ambiguous {
    Percent,
    Power,
    Slash,
    Division,
}

impl Ambiguous {
    /// `left` is all before what follows without an operator, and `right` is that.
    fn told(&self, left: &str, right: &str) -> String {
        match self {
            Self::Percent => format!("write {left} * {right}, or mod for what is left over"),
            Self::Power | Self::Division => {
                format!("this can be read two ways: put parentheses around {left}, or a * after it")
            }
            Self::Slash => {
                let (top, bottom) = left.rsplit_once('/').unwrap_or((left, ""));
                let (top, bottom) = (top.trim(), bottom.trim());
                format!(
                    "this can be read two ways: {top}/({bottom}*{right}) or ({top}/{bottom})*{right}"
                )
            }
        }
    }
}
