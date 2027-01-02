//! Animations to bytes: as a GIF, which paranoid-codecs writes, and as an animated PNG, whose pictures it writes and which are put
//! together here (PNG, third edition, 11.3.6).

use std::num::{NonZeroU16, NonZeroU64};

use paranoid_inflate::crc32;
use paranoid_pixels::{Channels, Raster};

use crate::encode::{count, fault, png_facts};
use crate::fault::{Code, Fault};
use crate::layers::Time;
use crate::notes::Notes;
use crate::picture::{is_colourful, is_same_in_a_gif, no_memory};

/// How much longer or shorter pictures are shown than they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timing {
    AsItWas,
    /// One was left out, or is not shown for as long.
    Changed,
}

/// A hundredth of a second, in billionths.
const HUNDREDTH: u64 = 10_000_000;
/// The longest time that a GIF has, in billionths of a second.
const LONGEST: u64 = 65_535 * HUNDREDTH;

/// A GIF's times, in hundredths of a second.
#[derive(Debug, Default)]
struct Clock {
    /// When the next picture is due, in billionths of a second, and when it comes, in hundredths.
    due: u64,
    comes: u64,
}

impl Clock {
    /// For how long a picture is shown that is to be shown for `own` billionths of a second; `None` if the one after it is due before this one could come. What is rounded is made good by
    /// those after it, so that a long film does not get slower or faster.
    fn next(&mut self, own: u64) -> (Option<u16>, Timing) {
        /// What is shown for less, browsers and others show for ten times as long.
        const LEAST: u64 = 2;
        if own <= HUNDREDTH {
            // So briefly in any format: programs take it for "as you like", and here it says the same to them.
            return (Some(u16::from(own > 0)), Timing::AsItWas);
        }
        self.due = self.due.saturating_add(own);
        let end = self.due.saturating_add(HUNDREDTH / 2) / HUNDREDTH;
        let rest = end.saturating_sub(self.comes);
        if rest == 0 {
            return (None, Timing::Changed);
        }
        if let Ok(shown) = u16::try_from(rest.max(LEAST)) {
            self.comes = self.comes.saturating_add(shown.into());
            (Some(shown), Timing::AsItWas)
        } else {
            self.comes = end;
            (Some(u16::MAX), Timing::Changed)
        }
    }
}

/// Makes a GIF of pictures.
pub(crate) struct Gif {
    writer: paranoid_togif::Writer,
    clock: Clock,
    /// What is seen.
    seen: Option<Raster>,
    /// What comes next, and for how many billionths of a second: the same may come again, and then it is shown longer.
    next: Option<(Raster, u64)>,
    /// Whether it is to be shown more often than a GIF can say.
    is_endless: bool,
    file: Vec<u8>,
    /// Whether any had more colours than it can have.
    is_colourful: bool,
}

impl Gif {
    /// `plays` is how often it is shown, 0 for ever.
    pub(crate) fn new(first: &Raster, plays: u32) -> Result<Self, Fault> {
        /// Once, and again as often as 16 bits can say.
        const MOST_PLAYS: u32 = 65_536;
        // How often again: a GIF that is shown once says nothing.
        let again = match plays {
            0 => Some(0),
            1 => None,
            more => Some(u16::try_from(more.saturating_sub(1)).unwrap_or(u16::MAX)),
        };
        let (width, height) = (first.size().width(), first.size().height());
        let ways = paranoid_togif::Ways::default();
        let writer = paranoid_togif::Writer::new(width, height, again, ways);
        Ok(Self {
            writer: writer.map_err(fault!(paranoid_togif))?,
            clock: Clock::default(),
            seen: None,
            next: None,
            is_endless: plays > MOST_PLAYS,
            file: Vec::new(),
            is_colourful: false,
        })
    }

    /// Takes the next picture. What is told is of the one before, which is written.
    pub(crate) fn picture(&mut self, raster: Raster, time: Time) -> Result<Timing, Fault> {
        let time = time.nanoseconds();
        if let Some((next, all)) = &mut self.next
            // (What is shown "as you like" has no time to add to.)
            && time.min(*all) > HUNDREDTH
            && all.saturating_add(time) <= LONGEST
            && is_same_in_a_gif(next, &raster)
        {
            *all = all.saturating_add(time);
            return Ok(Timing::AsItWas);
        }
        let Some((before, time)) = self.next.replace((raster, time)) else {
            return Ok(if self.is_endless { Timing::Changed } else { Timing::AsItWas });
        };
        let (shown, timing) = self.clock.next(time);
        if let Some(shown) = shown {
            self.write(before, shown)?;
        }
        Ok(timing)
    }

    fn write(&mut self, raster: Raster, shown: u16) -> Result<(), Fault> {
        // Once is enough, as it is told once.
        self.is_colourful = self.is_colourful || is_colourful(&raster, self.seen.as_ref());
        let picture = paranoid_togif::Picture {
            width: raster.size().width(),
            height: raster.size().height(),
            channels: count(raster.channels()),
            samples: raster.samples(),
        };
        self.writer.picture(&picture, shown, &mut self.file).map_err(fault!(paranoid_togif))?;
        self.seen = Some(raster);
        Ok(())
    }

    /// The file, how many pictures it has, whether any had more colours than it can have, and what is to be told of the last one.
    pub(crate) fn finish(mut self) -> Result<(Vec<u8>, u32, bool, Timing), Fault> {
        let mut timing = Timing::AsItWas;
        if let Some((last, time)) = self.next.take() {
            let (shown, own) = self.clock.next(time);
            // It is what stays, and so it is never left out.
            self.write(last, shown.unwrap_or(2))?;
            if shown.is_some() {
                timing = own;
            }
        }
        self.writer.finish(&mut self.file).map_err(fault!(paranoid_togif))?;
        // Pictures that are the same again were written as one that is shown longer. The file is ours, so nothing in it needs a limit.
        let limits =
            paranoid_gif::Limits { max_side: u32::MAX, max_pixels: u64::MAX, max_work: u64::MAX };
        let info = paranoid_gif::probe(&self.file, limits).map_err(|error| {
            Fault::new(Code::ConverterCrashed, format!("a fault of ours: {error}"))
        })?;
        let number = u32::try_from(info.images).unwrap_or(u32::MAX);
        Ok((self.file, number, self.is_colourful, timing))
    }
}

/// What the pixels of an animated PNG are: the same for all its pictures, and told before the first. So the smallest is tried, and when
/// a picture comes that does not fit, all is begun again with the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// Numbers of up to 256 colours.
    Few,
    /// Without alpha.
    Opaque,
    /// As they are.
    Whole,
}

/// Whether a picture could be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fit {
    Written(Timing),
    /// It takes this form.
    Needs(Form),
}

/// The colours of a picture that has few, and the number of each.
struct Colours {
    all: Vec<[u8; 4]>,
    /// One more than the number of the colour that was put here; 0 is a free place.
    places: [u16; Self::PLACES],
}

impl Colours {
    /// The most that a PNG's palette has.
    const MOST: usize = 256;
    /// Four times as many places, so that few colours are in the way of others.
    const PLACES: usize = 1 << Self::BITS;
    /// Bits that tell a place.
    const BITS: u32 = 10;

    fn new() -> Self {
        Self { all: Vec::new(), places: [0; Self::PLACES] }
    }

    /// The number of a colour, a new one if it has none yet; `None` if there are too many.
    fn number(&mut self, colour: [u8; 4]) -> Option<u8> {
        // 2^32 divided by the golden ratio, which spreads them (Knuth, 6.4).
        let spread = u32::from_le_bytes(colour).wrapping_mul(0x9e37_79b1);
        let from = usize::try_from(spread >> (u32::BITS - Self::BITS)).ok()?;
        let (before, after) = self.places.split_at_mut_checked(from)?;
        for place in after.iter_mut().chain(before) {
            if let Some(number) = place.checked_sub(1) {
                if self.all.get(usize::from(number)) == Some(&colour) {
                    return u8::try_from(number).ok();
                }
                continue;
            }
            if self.all.len() >= Self::MOST {
                return None;
            }
            let number = u8::try_from(self.all.len()).ok()?;
            self.all.push(colour);
            *place = u16::from(number).saturating_add(1);
            return Some(number);
        }
        None
    }
}

/// A part of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    left: usize,
    top: usize,
    wide: usize,
    high: usize,
}

/// The smallest place that has all in which two pictures of one size differ. One pixel where they do not, as there has to be something.
fn changed(own: &Raster, before: &Raster) -> Place {
    let count = own.channels().count();
    let stride = own.samples().len().checked_div(usize_of(own.size().height())).unwrap_or(0);
    let stride = stride.max(1);
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    let lines = own.samples().chunks_exact(stride).zip(before.samples().chunks_exact(stride));
    for (line, (own, before)) in (0_usize..).zip(lines) {
        if own == before {
            continue;
        }
        let pairs = || own.chunks_exact(count).zip(before.chunks_exact(count));
        let differs = |(own, before): (&[u8], &[u8])| own != before;
        left = left.min(pairs().position(differs).unwrap_or(usize::MAX));
        right = right.max(pairs().rposition(differs).unwrap_or(0));
        top = top.min(line);
        bottom = line;
    }
    if top == usize::MAX {
        return Place { left: 0, top: 0, wide: 1, high: 1 };
    }
    let length = |from: usize, to: usize| to.saturating_sub(from).saturating_add(1);
    Place { left, top, wide: length(left, right), high: length(top, bottom) }
}

fn usize_of(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

/// A number that is a side or a place in a picture, and so fits.
fn number(own: usize) -> [u8; 4] {
    u32::try_from(own).unwrap_or(u32::MAX).to_be_bytes()
}

/// A PNG's times: two numbers of 16 bits each, a fraction of a second.
#[derive(Debug, Default)]
struct Fractions {
    /// How much later than its pictures were to come this one comes, in billionths of a second; less than nothing if earlier.
    late: i64,
}

impl Fractions {
    /// The time as it is, where that can be told. Else to the nearest, and what is rounded is made good by the next that has to be.
    fn next(&mut self, time: Time) -> ([u16; 2], Timing) {
        /// Billionths of a second in one.
        const SECOND: u64 = 1_000_000_000;
        let most = common(time.above, time.below);
        let least = |own: u32| own.checked_div(most).and_then(|own| u16::try_from(own).ok());
        if let (Some(above), Some(below)) = (least(time.above), least(time.below)) {
            return ([above, below], Timing::AsItWas);
        }
        let wanted = time.nanoseconds().saturating_add_signed(self.late.saturating_neg());
        // Ever coarser, as it is ever longer: to 65.535 seconds there are thousandths.
        for below in [1_000_u16, 100, 10, 1] {
            let each = SECOND / NonZeroU64::from(NonZeroU16::new(below).unwrap_or(NonZeroU16::MIN));
            let above = wanted.saturating_add(each / 2).checked_div(each).unwrap_or(0);
            if let Ok(own) = u16::try_from(above) {
                let told = above.saturating_mul(each);
                self.late = told.checked_signed_diff(wanted).unwrap_or(0);
                return ([own, below], Timing::AsItWas);
            }
        }
        self.late = 0;
        ([u16::MAX, 1], Timing::Changed)
    }
}

/// The greatest number that divides both (Euclid), or 1.
fn common(mut own: u32, mut other: u32) -> u32 {
    while let Some(rest) = own.checked_rem(other) {
        (own, other) = (other, rest);
    }
    own.max(1)
}

/// Puts a chunk behind what is in `file`.
fn chunk(file: &mut Vec<u8>, name: [u8; 4], parts: [&[u8]; 2]) -> Result<(), Fault> {
    let [first, second] = parts;
    let length = first.len().saturating_add(second.len());
    // Its length, its name and its sum, of four bytes each.
    file.try_reserve(length.saturating_add(12)).map_err(|_too_much| no_memory())?;
    file.extend_from_slice(&number(length));
    file.extend_from_slice(&name);
    file.extend_from_slice(first);
    file.extend_from_slice(second);
    file.extend_from_slice(&crc32(&[&name, first, second]).to_be_bytes());
    Ok(())
}

/// What every PNG begins with.
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The chunks of a PNG: their names, and what is in each.
pub(crate) fn chunks(mut png: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    png = png.strip_prefix(SIGNATURE).unwrap_or_default();
    std::iter::from_fn(move || {
        let (length, rest) = png.split_first_chunk::<4>()?;
        let (name, rest) = rest.split_first_chunk::<4>()?;
        let (own, rest) = rest.split_at_checked(usize_of(u32::from_be_bytes(*length)))?;
        // Its sum.
        png = rest.get(4..)?;
        Some((*name, own))
    })
}

/// Makes an animated PNG of pictures.
pub(crate) struct Png {
    notes: Notes,
    plays: u32,
    form: Form,
    colours: Colours,
    /// The chunks before the pixels, and all those of the pictures.
    head: Vec<([u8; 4], Vec<u8>)>,
    pictures: Vec<u8>,
    /// The next number of a chunk that has one.
    sequence: u32,
    times: Fractions,
    seen: Option<Raster>,
    /// Pictures written.
    pub(crate) number: u32,
}

impl Png {
    /// `plays` is how often it is shown, 0 for ever. `notes` are those that go along: [`Notes::fitted`].
    pub(crate) fn new(form: Form, channels: Channels, notes: Notes, plays: u32) -> Self {
        // A profile of greys may not stand beside a palette, which is of colours.
        let is_grey_by_profile = channels.count() < 3 && notes.icc.is_some();
        let form = if form == Form::Few && is_grey_by_profile { Form::Opaque } else { form };
        Self {
            notes,
            // The most that PNG can say.
            plays: plays.min(i32::MAX.unsigned_abs()),
            form,
            colours: Colours::new(),
            head: Vec::new(),
            pictures: Vec::new(),
            sequence: 0,
            times: Fractions::default(),
            seen: None,
            number: 0,
        }
    }

    pub(crate) fn picture(&mut self, raster: Raster, time: Time) -> Result<Fit, Fault> {
        let place = match &self.seen {
            Some(seen) => changed(&raster, seen),
            None => Place {
                left: 0,
                top: 0,
                wide: usize_of(raster.size().width()),
                high: usize_of(raster.size().height()),
            },
        };
        let Some(png) = self.part(&raster, place)? else {
            let is_opaque = !crate::picture::is_transparent(&raster);
            let next = if self.form == Form::Few && is_opaque { Form::Opaque } else { Form::Whole };
            return Ok(Fit::Needs(next));
        };
        let ([above, below], timing) = self.times.next(time);
        let mut control = Vec::new();
        for own in [place.wide, place.high, place.left, place.top] {
            control.extend(number(own));
        }
        control.extend(above.to_be_bytes());
        control.extend(below.to_be_bytes());
        // It stays (0), and takes the place of what was there, alpha and all (0).
        control.extend([0, 0]);
        let sequence = self.next_number();
        chunk(&mut self.pictures, *b"fcTL", [&sequence, &control])?;
        for (name, own) in chunks(&png) {
            match (&name, &self.seen) {
                (b"IDAT", None) => chunk(&mut self.pictures, name, [own, &[]])?,
                (b"IDAT", Some(_)) => {
                    let sequence = self.next_number();
                    chunk(&mut self.pictures, *b"fdAT", [&sequence, own])?;
                }
                (b"IEND", _) | (_, Some(_)) => {}
                (_, None) => self.head.push((name, own.to_vec())),
            }
        }
        self.seen = Some(raster);
        self.number = self.number.saturating_add(1);
        Ok(Fit::Written(timing))
    }

    fn next_number(&mut self) -> [u8; 4] {
        let own = self.sequence;
        self.sequence = own.saturating_add(1);
        own.to_be_bytes()
    }

    /// A part of a picture as a PNG of its own; `None` if its pixels do not fit the form.
    fn part(&mut self, raster: &Raster, place: Place) -> Result<Option<Vec<u8>>, Fault> {
        use paranoid_topng::{Effort, Facts, Form as Kind, Pixels, Samples, Writer};
        /// Stands for the colours, which are only known at the end.
        const PALETTE: [[u8; 4]; Colours::MOST] = [[u8::MAX; 4]; Colours::MOST];
        let count = raster.channels().count();
        let has_alpha = raster.channels().alpha();
        let is_grey = count < 3;
        let pixels = match (self.form, is_grey) {
            (Form::Few, _) => Pixels::Palette(&PALETTE),
            (Form::Whole, true) if has_alpha => Pixels::GreyAlpha,
            (Form::Whole, false) if has_alpha => Pixels::Rgba,
            (Form::Whole | Form::Opaque, true) => Pixels::Grey,
            (Form::Whole | Form::Opaque, false) => Pixels::Rgb,
        };
        let side = |own: usize| u32::try_from(own).unwrap_or(u32::MAX);
        let form = Kind { width: side(place.wide), height: side(place.high), pixels, depth: 8 };
        let facts = if self.seen.is_none() { png_facts(&self.notes) } else { Facts::default() };
        let mut png = Vec::new();
        let writer = Writer::new(&form, &facts, Effort::Normal, &mut png);
        let mut writer = writer.map_err(fault!(paranoid_topng))?;
        let stride = usize_of(raster.size().width()).saturating_mul(count).max(1);
        let from = place.left.saturating_mul(count);
        let until = from.saturating_add(place.wide.saturating_mul(count));
        let mut made = Vec::new();
        made.try_reserve(stride).map_err(|_too_much| no_memory())?;
        for line in raster.samples().chunks_exact(stride).skip(place.top).take(place.high) {
            let line = line.get(from..until).unwrap_or_default();
            made.clear();
            let line = match self.form {
                Form::Few => {
                    let mut last = None;
                    for pixel in line.chunks_exact(count) {
                        let colour = match *pixel {
                            [grey] => [grey, grey, grey, u8::MAX],
                            [grey, alpha] => [grey, grey, grey, alpha],
                            [r, g, b] => [r, g, b, u8::MAX],
                            [r, g, b, alpha] => [r, g, b, alpha],
                            _ => return Ok(None),
                        };
                        // Most pixels are as the one before.
                        let number = match last {
                            Some((own, number)) if own == colour => number,
                            _ => match self.colours.number(colour) {
                                Some(number) => number,
                                None => return Ok(None),
                            },
                        };
                        last = Some((colour, number));
                        made.push(number);
                    }
                    &made
                }
                Form::Opaque if has_alpha => {
                    for pixel in line.chunks_exact(count) {
                        let [colour @ .., u8::MAX] = pixel else { return Ok(None) };
                        made.extend_from_slice(colour);
                    }
                    &made
                }
                Form::Opaque | Form::Whole => line,
            };
            writer.row(Samples::Eight(line), &mut png).map_err(fault!(paranoid_topng))?;
        }
        writer.finish(&mut png).map_err(fault!(paranoid_topng))?;
        Ok(Some(png))
    }

    pub(crate) fn finish(self) -> Result<Vec<u8>, Fault> {
        if self.number == 0 {
            return Err(Fault::new(Code::ConverterCrashed, "a fault of ours: no pictures"));
        }
        let mut file = Vec::new();
        file.try_reserve(self.pictures.len()).map_err(|_too_much| no_memory())?;
        file.extend_from_slice(SIGNATURE);
        for (name, own) in &self.head {
            if name == b"PLTE" {
                let colours: Vec<u8> = self.colours.all.iter().flat_map(|[c @ .., _]| *c).collect();
                chunk(&mut file, *name, [&colours, &[]])?;
                let alphas: Vec<u8> = self.colours.all.iter().map(|[.., alpha]| *alpha).collect();
                if alphas.iter().any(|alpha| *alpha < u8::MAX) {
                    chunk(&mut file, *b"tRNS", [&alphas, &[]])?;
                }
                continue;
            }
            chunk(&mut file, *name, [own, &[]])?;
            if name == b"IHDR" {
                let (pictures, plays) = (self.number.to_be_bytes(), self.plays.to_be_bytes());
                chunk(&mut file, *b"acTL", [&pictures, &plays])?;
            }
        }
        file.try_reserve(self.pictures.len()).map_err(|_too_much| no_memory())?;
        file.extend_from_slice(&self.pictures);
        chunk(&mut file, *b"IEND", [&[], &[]])?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Raster, Size};

    use super::{Clock, Colours, Fractions, Place, Timing, changed};
    use crate::layers::Time;

    #[test]
    fn a_png_tells_a_time_as_finely_as_it_can() {
        for (above, below, wanted) in [
            (1001, 24_000, [1001, 24_000]),
            (1500, 90_000, [1, 60]),
            (3003, 90_000, [1001, 30_000]),
            (0, 1000, [0, 1]),
            (65_535, 1000, [13_107, 200]),
            (65_537, 1000, [6554, 100]),
            (4_000_000_000, 100_000, [40_000, 1]),
            (65_535_499, 1000, [65_535, 1]),
        ] {
            let own = Fractions::default().next(Time { above, below });
            assert_eq!(own, (wanted, Timing::AsItWas), "{above}");
        }
        let too_long = Fractions::default().next(Time { above: 65_536_000, below: 1000 });
        assert_eq!(too_long, ([65_535, 1], Timing::Changed));
    }

    /// A clock so fine that no time of it can be told exactly: 60 and a bit in a second.
    #[test]
    fn what_a_png_rounds_is_made_good() {
        let mut times = Fractions::default();
        let time = Time { above: 1_499_999, below: 90_000_001 };
        let mut all = 0;
        for number in 1..=1000 {
            let ([above, below], _) = times.next(time);
            all += u64::from(above) * 1_000_000_000 / u64::from(below);
            assert!(all.abs_diff(number * time.nanoseconds()) <= 500_000, "{number}");
        }
    }

    /// A thousand pictures of 33 thousandths each are shown in 33 seconds, and never one of them a hundredth too early or late.
    #[test]
    fn a_rounded_time_is_made_good() {
        let mut clock = Clock::default();
        let mut all = 0_u64;
        for number in 1..=1000 {
            let (shown, timing) = clock.next(33_000_000);
            all += u64::from(shown.unwrap());
            assert_eq!(timing, Timing::AsItWas);
            assert!((all * 10).abs_diff(number * 33) <= 5, "{number}: {all}");
        }
    }

    #[test]
    fn the_place_that_changed_is_the_smallest() {
        let raster = |samples: &[u8]| {
            Raster::new(Size::new(4, 3).unwrap(), Channels::GREY, samples.to_vec()).unwrap()
        };
        let before = raster(&[0; 12]);
        let own = raster(&[0, 0, 0, 0, 0, 0, 5, 0, 0, 5, 0, 0]);
        let place = |left, top, wide, high| Place { left, top, wide, high };
        assert_eq!(changed(&own, &before), place(1, 1, 2, 2));
        assert_eq!(changed(&before, &before), place(0, 0, 1, 1));
        assert_eq!(changed(&raster(&[1; 12]), &before), place(0, 0, 4, 3));
    }

    #[test]
    fn a_palette_has_256_colours() {
        let mut colours = Colours::new();
        for _ in 0..2 {
            for own in 0..=255 {
                assert_eq!(colours.number([own, 0, own, 255]), Some(own));
            }
        }
        assert_eq!(colours.number([0, 0, 0, 0]), None);
        assert_eq!(colours.number([255, 0, 255, 255]), Some(255));
    }
}
