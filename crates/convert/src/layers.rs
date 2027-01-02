//! The pictures of an animation as they are seen: each is drawn onto what the ones before it left.

use paranoid_pixels::{Channels, Raster, Size};

use crate::fault::{Code, Fault};
use crate::picture::{room, whole};

/// Samples a pixel of the canvas: RGBA.
const SAMPLES: usize = 4;

/// For how long a picture is shown, in seconds, as a fraction. Nothing below it means nothing above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Time {
    pub(crate) above: u32,
    pub(crate) below: u32,
}

impl Time {
    /// In thousandths, as most formats have it.
    pub(crate) fn milliseconds(own: u32) -> Self {
        Self { above: own, below: 1_000 }
    }

    /// To the billionth, which no sum of them here shows.
    pub(crate) fn nanoseconds(self) -> u64 {
        let all = u64::from(self.above).saturating_mul(1_000_000_000);
        all.checked_div(self.below.into()).unwrap_or(0)
    }
}

/// One picture as the file has it.
pub(crate) struct Layer {
    pub(crate) at: (u32, u32),
    pub(crate) raster: Raster,
    pub(crate) is_whole: bool,
    /// Over what is there, by its alpha; else in its place.
    pub(crate) is_over: bool,
    pub(crate) after: After,
    pub(crate) time: Time,
}

/// What becomes of a picture's place once it was shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    Stays,
    Cleared,
    PutBack,
}

/// The pictures of a file in turn, and `None` after the last.
pub(crate) type Layers<'a> = Box<dyn FnMut() -> Result<Option<Layer>, Fault> + 'a>;

/// What is to be seen, clear at first.
pub(crate) struct Canvas {
    size: Size,
    samples: Vec<u8>,
    /// What is put into the last picture's place before the next one is drawn.
    undo: Option<((u32, u32), Raster)>,
}

impl Canvas {
    pub(crate) fn new((width, height): (u32, u32)) -> Result<Self, Fault> {
        let size = Size::new(width, height)
            .ok_or_else(|| Fault::new(Code::Corrupt, "a picture of no pixels"))?;
        let length = samples_of(size)?;
        let mut samples = room(length)?;
        samples.resize(length, 0);
        Ok(Self { size, samples, undo: None })
    }

    pub(crate) fn add(&mut self, layer: &Layer) -> Result<(), Fault> {
        if let Some((at, raster)) = self.undo.take() {
            self.put(at, &raster);
        }
        self.undo = match layer.after {
            After::Stays => None,
            After::Cleared => {
                let own = layer.raster.size();
                let length = samples_of(own)?;
                let mut clear = room(length)?;
                clear.resize(length, 0);
                Some((layer.at, whole(own, Channels::RGBA, clear)?))
            }
            After::PutBack => Some((layer.at, place_of(&self.samples, self.size, layer)?)),
        };
        draw(&mut self.samples, self.size, layer);
        Ok(())
    }

    /// Puts pixels of RGBA in the place of what is there.
    fn put(&mut self, at: (u32, u32), raster: &Raster) {
        let (stride, left) = (bytes(self.size.width()), bytes(at.0));
        let lines = self.samples.chunks_exact_mut(stride).skip(usize_of(at.1));
        for (line, own) in lines.zip(raster.samples().chunks_exact(bytes(raster.size().width()))) {
            let place = line.get_mut(left..).unwrap_or_default();
            place.iter_mut().zip(own).for_each(|(to, own)| *to = *own);
        }
    }

    /// What is seen now.
    pub(crate) fn seen(&self) -> Result<Raster, Fault> {
        let mut samples = room(self.samples.len())?;
        samples.extend_from_slice(&self.samples);
        whole(self.size, Channels::RGBA, samples)
    }

    pub(crate) fn into_seen(self) -> Result<Raster, Fault> {
        whole(self.size, Channels::RGBA, self.samples)
    }
}

fn usize_of(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

fn bytes(pixels: u32) -> usize {
    usize_of(pixels).saturating_mul(SAMPLES)
}

fn samples_of(size: Size) -> Result<usize, Fault> {
    paranoid_pixels::sample_len(size, Channels::RGBA)
        .map_err(|error| Fault::new(Code::TooLarge, error.to_string()))
}

/// What is to be seen at picture `frame` of `count`, on a canvas of `size`, and whether all up to there was whole. Every one before
/// it has to be drawn, and a damaged one leaves its mark on those after it.
pub(crate) fn composed(
    size: (u32, u32),
    frame: u32,
    count: u32,
    mut next: impl FnMut() -> Result<Option<Layer>, Fault>,
) -> Result<(Raster, bool), Fault> {
    if frame == 0 || frame > count {
        return Err(no_such_frame(count));
    }
    let mut canvas = Canvas::new(size)?;
    let mut is_whole = true;
    for _ in 0..frame {
        let Some(layer) = next()? else {
            return Err(Fault::new(Code::Corrupt, "the file ends before this picture"));
        };
        is_whole &= layer.is_whole;
        canvas.add(&layer)?;
    }
    Ok((canvas.into_seen()?, is_whole))
}

pub(crate) fn no_such_frame(count: u32) -> Fault {
    Fault::new(Code::NoSuchFrame, format!("the file has {count}, counted from 1"))
}

/// What is on the canvas where a layer is to be. What of it lies outside is clear, and is never drawn.
fn place_of(canvas: &[u8], size: Size, layer: &Layer) -> Result<Raster, Fault> {
    let own = layer.raster.size();
    let length = samples_of(own)?;
    let mut samples = room(length)?;
    let (stride, left, wide) = (bytes(size.width()), bytes(layer.at.0), bytes(own.width()));
    let lines = canvas.chunks_exact(stride).skip(usize_of(layer.at.1));
    for (line, _) in lines.zip(0..own.height()) {
        let line = line.get(left..).unwrap_or_default();
        let line = line.get(..wide).unwrap_or(line);
        samples.extend_from_slice(line);
        samples.resize(samples.len().saturating_add(wide.saturating_sub(line.len())), 0);
    }
    samples.resize(length, 0);
    whole(own, Channels::RGBA, samples)
}

/// Draws a layer. What lies outside the canvas is not drawn.
fn draw(canvas: &mut [u8], size: Size, layer: &Layer) {
    let count = layer.raster.channels().count();
    let has_alpha = layer.raster.channels().alpha();
    let stride = bytes(size.width());
    let left = bytes(layer.at.0);
    let lines = canvas.chunks_exact_mut(stride).skip(usize_of(layer.at.1));
    for (line, own) in lines.zip(0..layer.raster.size().height()) {
        let own = layer.raster.row(own).unwrap_or_default().chunks_exact(count);
        let places = line.get_mut(left..).unwrap_or_default().as_chunks_mut::<SAMPLES>().0;
        for (place, pixel) in places.iter_mut().zip(own) {
            let (colour, alpha) = match pixel {
                [colour @ .., alpha] if has_alpha => (colour, *alpha),
                colour => (colour, u8::MAX),
            };
            let [r, g, b] = match colour {
                [r, g, b] => [*r, *g, *b],
                [grey, ..] => [*grey; 3],
                [] => [0; 3],
            };
            *place = if layer.is_over { over([r, g, b, alpha], *place) } else { [r, g, b, alpha] };
        }
    }
}

/// One pixel over another, both with straight alpha.
fn over(own: [u8; 4], below: [u8; 4]) -> [u8; 4] {
    let ([r, g, b, alpha], [below_r, below_g, below_b, below_alpha]) = (own, below);
    if alpha == u8::MAX || below_alpha == 0 {
        return own;
    }
    // In 255ths of 255ths, so that nothing is rounded before the end.
    let mine = u32::from(alpha).saturating_mul(255);
    let theirs = u32::from(below_alpha).saturating_mul(255_u32.saturating_sub(alpha.into()));
    let all = mine.saturating_add(theirs);
    let half = all / 2;
    let mix = |own: u8, below: u8| {
        let sum = u32::from(own).saturating_mul(mine);
        let sum = sum.saturating_add(u32::from(below).saturating_mul(theirs)).saturating_add(half);
        u8::try_from(sum.checked_div(all).unwrap_or(0)).unwrap_or(u8::MAX)
    };
    let alpha = u8::try_from(all.saturating_add(127) / 255).unwrap_or(u8::MAX);
    [mix(r, below_r), mix(g, below_g), mix(b, below_b), alpha]
}

#[cfg(test)]
mod tests {
    use paranoid_pixels::{Channels, Raster, Size};

    use super::{After, Layer, Time, composed, over};
    use crate::fault::{Code, Fault};

    fn layer(at: (u32, u32), pixel: [u8; 4], width: u32, is_over: bool, after: After) -> Layer {
        let samples = pixel.repeat(usize::try_from(width).unwrap());
        let raster = Raster::new(Size::new(width, 1).unwrap(), Channels::RGBA, samples).unwrap();
        Layer {
            at,
            raster,
            is_whole: pixel != DAMAGED,
            is_over,
            after,
            time: Time::milliseconds(1),
        }
    }

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR: [u8; 4] = [0; 4];
    /// Stands for a picture that is not whole.
    const DAMAGED: [u8; 4] = [1, 2, 3, 255];

    /// What is seen at each picture of an animation three pixels wide.
    fn seen(layers: impl Fn() -> Vec<Layer>, frame: u32) -> (Vec<u8>, bool) {
        let mut all = layers().into_iter();
        let count = u32::try_from(layers().len()).unwrap();
        let (raster, is_whole) =
            composed((3, 1), frame, count, || Ok::<_, Fault>(all.next())).unwrap();
        (raster.into_samples(), is_whole)
    }

    #[test]
    fn an_animation_is_drawn_up_to_the_picture_asked_for() {
        let layers = || {
            vec![
                layer((0, 0), RED, 2, true, After::Stays),
                layer((1, 0), BLUE, 1, true, After::PutBack),
                layer((2, 0), BLUE, 9, true, After::Cleared),
                layer((0, 0), CLEAR, 1, true, After::Stays),
                layer((0, 0), CLEAR, 1, false, After::Stays),
            ]
        };
        assert_eq!(seen(layers, 1).0, [RED, RED, CLEAR].concat());
        assert_eq!(seen(layers, 2).0, [RED, BLUE, CLEAR].concat());
        assert_eq!(seen(layers, 3).0, [RED, RED, BLUE].concat());
        assert_eq!(seen(layers, 4).0, [RED, RED, CLEAR].concat());
        assert_eq!(seen(layers, 5).0, [CLEAR, RED, CLEAR].concat());
    }

    #[test]
    fn damage_is_told_of_every_later_picture() {
        let layers = || {
            vec![
                layer((0, 0), RED, 3, true, After::Stays),
                layer((0, 0), DAMAGED, 1, true, After::Stays),
                layer((0, 0), BLUE, 1, true, After::Stays),
            ]
        };
        assert_eq!([1, 2, 3].map(|frame| seen(layers, frame).1), [true, false, false]);
    }

    #[test]
    fn a_picture_that_is_not_there_is_an_error() {
        for (frame, code) in [(0, Code::NoSuchFrame), (3, Code::NoSuchFrame), (2, Code::Corrupt)] {
            let mut one = Some(layer((0, 0), RED, 1, true, After::Stays));
            let error = composed((1, 1), frame, 2, || Ok(one.take())).unwrap_err();
            assert_eq!(error.code, code);
        }
    }

    #[test]
    fn alpha_over_alpha() {
        // By hand, in 255ths of 255ths: the upper has a share of 128 · 255 = 32640, the lower 128 · 127 =
        // 16256, together 48896. 200 · 32640 / 48896 = 133.5, 100 · 16256 / 48896 = 33.2, 48896 / 255 = 191.7.
        assert_eq!(over([200, 0, 0, 128], [0, 100, 0, 128]), [134, 33, 0, 192]);
        assert_eq!(over([1, 2, 3, 0], RED), RED);
        assert_eq!(over([1, 2, 3, 7], CLEAR), [1, 2, 3, 7]);
    }
}
