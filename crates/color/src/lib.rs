//! What the numbers in a picture mean, and the same colours in sRGB.
//!
//! Profiles are read as the International Color Consortium's specification has them (ICC.1:2022): those of light, with three
//! colours and a curve for each, as displays and cameras have; and those with tables, as printers have. Colours are made as
//! they are to look under sRGB's white. What sRGB does not reach becomes the nearest it has, each of red, green and blue by itself,
//! as all common programs do, and that is told.
//!
//! Little CMS, which most programs use, is the judge in the tests: a second reading that shares nothing with this one.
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
#![expect(
    clippy::many_single_char_names,
    reason = "the names of colour science: rows of matrices, parameters of curves, X, Y, Z, L, a and b"
)]

mod curve;
mod matrix;
mod profile;
mod srgb;
mod table;

pub use profile::{Error, Kind, Profile, Transfer};
pub use srgb::{Converter, PRIMARIES};
