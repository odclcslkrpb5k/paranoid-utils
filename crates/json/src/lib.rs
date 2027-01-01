//! JSON as RFC 8259 has it, for text that nobody vouches for: read strictly and within limits, and
//! written so that it is always valid.
//!
//! Stricter than the RFC asks in one way: an object that names a member twice is refused, since
//! programs disagree on which of the two counts.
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

mod read;
mod value;
mod write;

pub use read::{Error, Kind, Limits, parse};
pub use value::{Number, Object, Value};
