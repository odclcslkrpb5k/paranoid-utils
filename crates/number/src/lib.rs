//! Numbers for a calculator: exact where they can be, and else right in every digit that is shown.
//!
//! A [`Value`] is a fraction of whole numbers of any length, a fraction of pi, or the steps that lead to it. Of the last, two bounds are
//! worked out with the true value between them, and again with twice as many digits until both are the same in all that is to be
//! shown. So no error is estimated, and none is passed on.
//!
//! Every calculation takes a [`Work`], which bounds the time it may take.
#![deny(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::string_slice,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented
)]

mod bounds;
mod decimal;
mod functions;
mod natural;
mod ratio;
mod value;
mod work;

pub use decimal::Decimal;
pub use value::Value;
pub use work::{Error, Work};
