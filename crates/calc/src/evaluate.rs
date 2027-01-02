//! Works out a tree.

use para_number::{Error, Value, Work};

use crate::Fault;
use crate::read::{Form, Join, Node};
use crate::scan::{Constant, Function, Number};

/// What a percentage is divided by.
const HUNDRED: i64 = 100;

pub(crate) struct Evaluator<'a> {
    pub(crate) last: Option<&'a Value>,
    pub(crate) work: &'a mut Work,
}

/// Whether it is a percentage by itself, or a sum of some.
fn is_percentage(node: &Node) -> bool {
    match &node.form {
        Form::Percent(_) => true,
        Form::Sum(parts) => parts.iter().all(|(_, part)| is_percentage(part)),
        Form::Negative(of) | Form::Degrees(of) => is_percentage(of),
        Form::Number(_)
        | Form::Constant(_)
        | Form::Product(_)
        | Form::Power(..)
        | Form::Factorial(_)
        | Form::Radians(_)
        | Form::Group(_)
        | Form::Call(..) => false,
    }
}

impl Evaluator<'_> {
    pub(crate) fn value(&mut self, node: &Node) -> Result<Value, Fault> {
        let told = |error: Error| Fault::from_error(error, node.at.clone());
        match &node.form {
            Form::Number(Number::Whole { digits, base }) => Ok(Value::whole(digits, *base)),
            Form::Number(Number::Decimal { whole, fraction, exponent }) => {
                Value::decimal(whole, fraction, *exponent, self.work).map_err(told)
            }
            Form::Constant(Constant::Pi) => Ok(Value::pi()),
            Form::Constant(Constant::E) => Value::e(self.work).map_err(told),
            Form::Constant(Constant::Answer) => self
                .last
                .cloned()
                .ok_or_else(|| Fault::new("there is no answer yet".to_owned(), node.at.clone())),
            Form::Group(of) | Form::Degrees(of) => self.value(of),
            Form::Sum(parts) => self.sum(parts),
            Form::Product(parts) => self.product(parts),
            Form::Negative(of) => self.value(of)?.negated(self.work).map_err(told),
            Form::Power(base, exponent) => {
                let (base, exponent) = (self.value(base)?, self.value(exponent)?);
                base.power(&exponent, self.work).map_err(told)
            }
            Form::Factorial(of) => self.value(of)?.factorial(self.work).map_err(told),
            Form::Percent(of) => {
                self.value(of)?.divided_by(&Value::from(HUNDRED), self.work).map_err(told)
            }
            Form::Radians(of) => self.value(of)?.to_degrees(self.work).map_err(told),
            Form::Call(function, of) => {
                let mut values = Vec::new();
                for part in of {
                    values.push(self.value(part)?);
                }
                self.call(*function, &values).map_err(told)
            }
        }
    }

    fn sum(&mut self, parts: &[(bool, Node)]) -> Result<Value, Fault> {
        let mut sum = Value::from(0);
        // Of percentages alone the sum is one too: 10% + 5% is 15%.
        let mut is_share = true;
        for (is_less, part) in parts {
            let told = |error| Fault::from_error(error, part.at.clone());
            let mut value = self.value(part)?;
            let is_percentage = is_percentage(part);
            if is_percentage && !is_share {
                // 200 + 10% is 10% more than 200.
                value = value.times(&sum, self.work).map_err(told)?;
            }
            is_share &= is_percentage;
            let next =
                if *is_less { sum.minus(&value, self.work) } else { sum.plus(&value, self.work) };
            sum = next.map_err(told)?;
        }
        Ok(sum)
    }

    fn product(&mut self, parts: &[(Join, Node)]) -> Result<Value, Fault> {
        let mut product = Value::from(1);
        for (join, part) in parts {
            let value = self.value(part)?;
            let next = match join {
                Join::Times => product.times(&value, self.work),
                Join::Over => product.divided_by(&value, self.work),
                Join::Modulo => product.modulo(&value, self.work),
            };
            product = next.map_err(|error| Fault::from_error(error, part.at.clone()))?;
        }
        Ok(product)
    }

    fn call(&mut self, function: Function, of: &[Value]) -> Result<Value, Error> {
        let zero = Value::from(0);
        let first = of.first().unwrap_or(&zero);
        let work = &mut *self.work;
        match function {
            Function::SquareRoot => first.square_root(work),
            Function::CubeRoot => first.cube_root(work),
            Function::Size => first.size(work),
            Function::Round => first.rounded(work),
            Function::Floor => first.floor(work),
            Function::Ceiling => first.ceiling(work),
            Function::Least => {
                of.iter().skip(1).try_fold(first.clone(), |least, next| least.least(next, work))
            }
            Function::Most => {
                of.iter().skip(1).try_fold(first.clone(), |most, next| most.most(next, work))
            }
            Function::NaturalLog => first.log(work),
            Function::Log => first.log_to(10, work),
            Function::BinaryLog => first.log_to(2, work),
            Function::Exp => first.exp(work),
            Function::Sine => first.sine(work),
            Function::Cosine => first.cosine(work),
            Function::Tangent => first.tangent(work),
            Function::ArcSine => first.arc_sine(work),
            Function::ArcCosine => first.arc_cosine(work),
            Function::ArcTangent => first.arc_tangent(work),
        }
    }
}
