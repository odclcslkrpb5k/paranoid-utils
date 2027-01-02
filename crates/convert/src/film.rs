//! An animation: its pictures in turn, whole, and for how long each is shown.

use paranoid_pixels::{Channels, Raster, Size};

use crate::fault::{Code, Fault};
use crate::layers::Time;
use crate::picture::{Missing, Picture, coloured};

/// One picture as it is seen.
pub(crate) struct Shown {
    pub(crate) raster: Raster,
    pub(crate) time: Time,
    pub(crate) missing: Missing,
}

/// The pictures of a file in turn, and `None` after the last.
type Source<'a> = Box<dyn FnMut() -> Result<Option<Shown>, Fault> + 'a>;

/// How many times the most pixels of one picture all of them may have together: if nobody says otherwise, 10,000,000,000, which
/// are 80 seconds of 1920 by 1080 at 60 pictures a second. A few bytes can ask for a large picture again and again, and
/// each costs time here whatever it cost the decoder. While fuzzing, few: an input that is only slow would look like one that hangs.
const PICTURES: u64 = if cfg!(fuzzing) { 4 } else { 50 };

pub(crate) struct Film<'a> {
    /// How often it is played: 0 is for ever.
    pub(crate) plays: u32,
    /// There is another picture, for programs that show no animations.
    pub(crate) has_cover: bool,
    /// The file has no end. All pictures that are there may be all there were.
    pub(crate) is_cut: bool,
    /// It ended because a picture was of another size or kind than the first. No format written here has such animations.
    pub(crate) is_uneven: bool,
    /// What is missing of those that were given, and after them.
    pub(crate) missing: Missing,
    source: Source<'a>,
    size: Size,
    channels: Channels,
    /// How many there should be, and how many were given.
    count: u32,
    number: u32,
    /// Pixels that all further ones may have.
    left: u64,
}

impl<'a> Film<'a> {
    /// Its `count` pictures are to be as the first is, `about`, which has all that is known of the file. `pixels` are the most of one
    /// picture.
    pub(crate) fn new(
        about: &Picture,
        count: u32,
        plays: u32,
        pixels: u64,
        source: Source<'a>,
    ) -> Self {
        Self {
            plays,
            has_cover: false,
            is_cut: false,
            is_uneven: false,
            missing: Missing::default(),
            source,
            size: about.pixels.size(),
            channels: about.pixels.channels(),
            count,
            number: 0,
            left: pixels.saturating_mul(PICTURES),
        }
    }

    /// The next picture, as large as the first and with the same channels. Where one cannot be read, or is over the limits, the film
    /// ends before it, and [`Film::missing`] says so.
    pub(crate) fn next(&mut self) -> Result<Option<Shown>, Fault> {
        let own = match (self.source)() {
            Ok(Some(own)) => own,
            Ok(None) => {
                self.missing.is_damaged |= self.number != self.count;
                return Ok(None);
            }
            Err(fault) if self.number > 0 && fault.code == Code::Corrupt => {
                self.missing.is_damaged = true;
                return Ok(None);
            }
            Err(fault)
                if self.number > 0 && matches!(fault.code, Code::TooLarge | Code::TooMuchWork) =>
            {
                self.missing.is_limited = true;
                return Ok(None);
            }
            Err(fault) => return Err(fault),
        };
        let Some(left) = self.left.checked_sub(own.raster.size().pixels()) else {
            self.missing.is_limited = true;
            return Ok(None);
        };
        self.left = left;
        self.number = self.number.saturating_add(1);
        let missing = own.missing;
        self.missing.is_damaged |= missing.is_damaged;
        self.missing.is_limited |= missing.is_limited;
        self.missing.is_left_out |= missing.is_left_out;
        // Grey among coloured ones. (The other way round would be a file that contradicts itself.)
        let is_grey = own.raster.channels().count() < 3 && self.channels.count() > 2;
        let raster = if is_grey { coloured(own.raster)? } else { own.raster };
        if raster.size() != self.size || raster.channels() != self.channels {
            self.is_uneven = true;
            return Ok(None);
        }
        Ok(Some(Shown { raster, ..own }))
    }
}
