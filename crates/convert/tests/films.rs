//! Animations, from outside: each picture that is written, for how long it is shown, and how often all are.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "helpers of tests, whose failure is the test's"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use para_json::{Limits, Object, Value, parse};
use paranoid_png::{Blend, Dispose};

/// A folder of a test's own, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("para-films-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// Converts `data` with these arguments. Its result, `ok` and the warnings' codes or the error's, and what was written.
    fn convert(&self, data: &[u8], to: &str, more: &[&str]) -> (Object, String, Vec<u8>) {
        fs::write(self.0.join("in"), data).unwrap();
        let out = self.0.join("out");
        drop(fs::remove_file(&out));
        let output = Command::new(env!("CARGO_BIN_EXE_para-convert"))
            .args(["in", "-o", "out", "--json", "-t", to])
            .args(more)
            .current_dir(&self.0)
            .output()
            .unwrap();
        let Value::Object(answer) = parse(&output.stdout, Limits::default()).unwrap() else {
            panic!("{output:?}")
        };
        let Some(Value::Array(results)) = answer.get("results") else { panic!("{answer}") };
        let [Value::Object(result)] = results.as_slice() else { panic!("{answer}") };
        let code = |own: &Value| {
            let Value::Object(own) = own else { panic!("{answer}") };
            let Some(Value::String(code)) = own.get("code") else { panic!("{answer}") };
            code.clone()
        };
        let codes = match (result.get("error"), result.get("warnings")) {
            (Some(Value::Null), Some(Value::Array(all))) => {
                let all = all.iter().map(code);
                std::iter::once("ok".to_owned()).chain(all).collect::<Vec<_>>().join(" ")
            }
            (Some(error), _) => code(error),
            _ => panic!("{answer}"),
        };
        (result.clone(), codes, fs::read(out).unwrap_or_default())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn sample(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/films").join(name);
    fs::read(path).unwrap()
}

type Pixel = [u8; 4];

fn rgba(raster: &paranoid_pixels::Raster) -> Vec<Pixel> {
    let pixel = |own: &[u8]| match *own {
        [grey] => [grey, grey, grey, 255],
        [grey, alpha] => [grey, grey, grey, alpha],
        [r, g, b] => [r, g, b, 255],
        [r, g, b, alpha] => [r, g, b, alpha],
        _ => panic!("{own:?}"),
    };
    raster.samples().chunks_exact(raster.channels().count()).map(pixel).collect()
}

/// What an animation shows: its pictures, for how many thousandths of a second each, and how often all.
#[derive(Debug)]
struct Seen {
    pictures: Vec<Vec<Pixel>>,
    times: Vec<u32>,
    plays: u32,
}

/// An animated PNG as it is written here: each picture takes the place of what was there, and stays.
fn png(file: &[u8]) -> Seen {
    let mut frames = paranoid_png::Frames::new(file, paranoid_png::Limits::default()).unwrap();
    let info = frames.info().clone();
    let animation = info.animation.unwrap();
    assert_eq!(usize::try_from(animation.frames).unwrap(), frames.count());
    assert!(animation.default_is_first);
    let wide = usize::try_from(info.width).unwrap();
    let mut canvas = vec![[0; 4]; wide * usize::try_from(info.height).unwrap()];
    let (mut pictures, mut times) = (Vec::new(), Vec::new());
    while let Some(frame) = frames.next_frame().unwrap() {
        assert!(frame.image.complete);
        assert_eq!((frame.blend, frame.dispose), (Blend::Source, Dispose::None));
        put(&mut canvas, wide, (frame.x, frame.y), &frame.image.raster, |_| true);
        pictures.push(canvas.clone());
        times.push(u32::from(frame.delay_num) * 1000 / u32::from(frame.delay_den));
    }
    Seen { pictures, times, plays: animation.plays }
}

fn put(
    canvas: &mut [Pixel],
    wide: usize,
    at: (u32, u32),
    raster: &paranoid_pixels::Raster,
    is_drawn: fn(Pixel) -> bool,
) {
    let (left, top) = (usize::try_from(at.0).unwrap(), usize::try_from(at.1).unwrap());
    let own = usize::try_from(raster.size().width()).unwrap();
    for (number, pixel) in rgba(raster).into_iter().enumerate() {
        if is_drawn(pixel) {
            canvas[(top + number / own) * wide + left + number % own] = pixel;
        }
    }
}

fn gif(file: &[u8]) -> Seen {
    let limits = paranoid_gif::Limits::default();
    let info = paranoid_gif::probe(file, limits).unwrap();
    let mut frames = paranoid_gif::Frames::new(file, limits).unwrap();
    let wide = usize::from(info.width);
    let mut canvas = vec![[0; 4]; wide * usize::from(info.height)];
    let (mut pictures, mut times) = (Vec::new(), Vec::new());
    while let Some(frame) = frames.next_frame().unwrap() {
        assert!(frame.complete());
        let at = (frame.rect.left.into(), frame.rect.top.into());
        let raster = frame.rgba().unwrap();
        put(&mut canvas, wide, at, &raster, |[.., alpha]| alpha > 0);
        pictures.push(canvas.clone());
        times.push(u32::from(frame.delay) * 10);
        if frame.dispose == paranoid_gif::Dispose::Background {
            assert_eq!(raster.samples().len(), canvas.len() * 4);
            canvas.fill([0; 4]);
        }
    }
    let plays = info.loops.map_or(1, |again| if again == 0 { 0 } else { u32::from(again) + 1 });
    Seen { pictures, times, plays }
}

/// The most that two pictures differ in what comes to the eye: where hardly anything is seen, its colour hardly matters.
fn worst(own: &[Pixel], wanted: &[Pixel]) -> u32 {
    assert_eq!(own.len(), wanted.len());
    let light = |[colour @ .., alpha]: Pixel| {
        colour.map(|own| (u32::from(own) * u32::from(alpha) + 127) / 255)
    };
    let pairs = own.iter().zip(wanted).flat_map(|(own, wanted)| {
        let alphas = u32::from(own[3].abs_diff(wanted[3]));
        light(*own).into_iter().zip(light(*wanted)).map(move |(a, b)| a.abs_diff(b).max(alphas))
    });
    pairs.max().unwrap()
}

/// Every picture of each animated format, by composers that are not of this family.
#[test]
fn an_animation_stays_one() {
    let folder = Folder::new();
    for (name, strip, most, plays, times, warnings) in [
        ("disposal.gif", "disposal.png", 0, 2, &[0, 20, 100, 10][..], ""),
        ("blend.apng", "blend.png", 1, 2, &[5, 20, 100, 1], ""),
        ("compose.webp", "compose.png", 4, 1, &[70, 30, 40, 50, 60, 20], ""),
        ("compose-avif.avif", "compose-avif.png", 1, 3, &[5, 20, 100, 1], ""),
        ("compose-jxl.jxl", "compose-jxl.png", 1, 3, &[5, 20, 100, 1], ""),
        ("moving-heic.heic", "moving-heic.png", 1, 0, &[40; 6], ""),
        ("default-image.apng", "default-image.png", 0, 0, &[50, 50], " cover_dropped"),
    ] {
        let (result, codes, file) = folder.convert(&sample(name), "png", &[]);
        assert_eq!(codes, format!("ok{warnings}"), "{name}");
        let own = png(&file);
        assert_eq!((own.plays, own.times.as_slice()), (plays, times), "{name}");
        let frames = u32::try_from(times.len()).unwrap();
        assert_eq!(result.get("frames"), Some(&Value::from(frames)), "{name}");
        let limits = paranoid_png::Limits::default();
        let strip = rgba(&paranoid_png::decode(&sample(strip), limits).unwrap().raster);
        let wanted: Vec<_> = strip.chunks_exact(own.pictures[0].len()).collect();
        assert_eq!(own.pictures.len(), wanted.len(), "{name}");
        for (number, (own, wanted)) in own.pictures.iter().zip(wanted).enumerate() {
            assert!(worst(own, wanted) <= most, "{name}, {number}: {}", worst(own, wanted));
        }
    }
}

#[test]
fn what_a_gif_can_hold_comes_back_as_it_was() {
    let folder = Folder::new();
    let (_, codes, as_png) = folder.convert(&sample("disposal.gif"), "png", &[]);
    assert_eq!(codes, "ok");
    for file in [sample("disposal.gif"), as_png.clone()] {
        let (_, codes, file) = folder.convert(&file, "gif", &[]);
        assert_eq!(codes, "ok");
        let (own, wanted) = (gif(&file), png(&as_png));
        assert_eq!(own.pictures, wanted.pictures);
        assert_eq!((own.times, own.plays), (wanted.times, wanted.plays));
    }
}

#[test]
fn one_picture_is_taken_where_that_was_asked_for() {
    let folder = Folder::new();
    for to in ["png", "gif"] {
        let (result, codes, file) = folder.convert(&sample("disposal.gif"), to, &["--frame", "2"]);
        assert_eq!((codes.as_str(), result.get("frames")), ("ok", Some(&Value::from(1_u32))));
        assert!(!file.windows(4).any(|own| own == b"acTL" || own == b"NETS"));
    }
    let (_, codes, _) = folder.convert(&sample("disposal.gif"), "jpeg", &[]);
    assert_eq!(codes, "ok frames_dropped");
    // Its pictures grow, which no format written here can do.
    let (_, codes, _) = folder.convert(&sample("growing.avif"), "png", &[]);
    assert_eq!(codes, "ok frames_dropped");
}

/// A PNG's chunk.
fn chunk(name: [u8; 4], own: &[u8]) -> Vec<u8> {
    let length = u32::try_from(own.len()).unwrap().to_be_bytes();
    let sum = paranoid_inflate::crc32(&[&name, own]).to_be_bytes();
    [&length, name.as_slice(), own, &sum].concat()
}

/// An animated PNG, one pixel high, of pictures of RGBA, each shown for this fraction of a second.
fn film(pictures: &[Vec<Pixel>], time: (u16, u16)) -> Vec<u8> {
    let pictures: Vec<_> = pictures.iter().map(|own| own.concat()).collect();
    film_of(&pictures, 4, time, &[])
}

/// The same of pictures of grey and alpha or of RGBA, by how many samples a pixel has, with `more` chunks behind the header.
fn film_of(pictures: &[Vec<u8>], count: usize, time: (u16, u16), more: &[u8]) -> Vec<u8> {
    use paranoid_topng::{Effort, Facts, Form, Pixels, Samples, Writer};
    let width = u32::try_from(pictures[0].len() / count).unwrap();
    let (pixels, colour) = if count == 2 { (Pixels::GreyAlpha, 4) } else { (Pixels::Rgba, 6) };
    let form = Form { width, height: 1, pixels, depth: 8 };
    let mut body = Vec::new();
    let mut number = 0_u32;
    for picture in pictures {
        let control = [number, width, 1, 0, 0].map(u32::to_be_bytes).concat();
        let times = [time.0, time.1].map(u16::to_be_bytes).concat();
        body.extend(chunk(*b"fcTL", &[control, times, vec![0, 0]].concat()));
        number += 1;
        let mut png = Vec::new();
        let mut writer = Writer::new(&form, &Facts::default(), Effort::Fast, &mut png).unwrap();
        writer.row(Samples::Eight(picture), &mut png).unwrap();
        writer.finish(&mut png).unwrap();
        // After the signature and the header there is the one chunk of pixels, and the end.
        let data = &png[33 + 8..png.len() - 12 - 4];
        if number == 1 {
            body.extend(chunk(*b"IDAT", data));
        } else {
            body.extend(chunk(*b"fdAT", &[&number.to_be_bytes(), data].concat()));
            number += 1;
        }
    }
    let count = u32::try_from(pictures.len()).unwrap();
    let head = [width.to_be_bytes(), 1_u32.to_be_bytes()].concat();
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(*b"IHDR", &[head, vec![8, colour, 0, 0, 0]].concat()),
        more.to_vec(),
        chunk(*b"acTL", &[count.to_be_bytes(), 0_u32.to_be_bytes()].concat()),
        body,
        chunk(*b"IEND", &[]),
    ]
    .concat()
}

/// A picture of `width` pixels for each number, all of another colour.
fn pictures(count: u8, width: u8) -> Vec<Vec<Pixel>> {
    (0..count).map(|own| (0..width).map(|x| [own, x, 9, 255]).collect()).collect()
}

/// A GIF shows nothing for less than two hundredths of a second. At 60 pictures a second some have to go, and the film is not to get
/// slower for it; and the last one is what stays.
#[test]
fn a_film_keeps_its_speed() {
    let folder = Folder::new();
    for (time, count, left, sum, warnings) in [
        ((1, 60), 60, 50, 1000, " timing_changed"),
        // The last of these is due before it can come.
        ((1, 60), 5, 5, 100, ""),
        ((1, 50), 60, 60, 1200, ""),
        ((1, 30), 60, 60, 2000, ""),
        ((1001, 24000), 24, 24, 1000, ""),
        // So briefly is meant as "as you like", and stays so.
        ((1, 100), 60, 60, 600, ""),
        ((1, 1000), 60, 60, 600, ""),
        ((0, 0), 60, 60, 0, ""),
        ((700, 1), 2, 2, 1_310_700, " timing_changed"),
    ] {
        let all = pictures(count, 2);
        let (_, codes, file) = folder.convert(&film(&all, time), "gif", &[]);
        assert_eq!(codes, format!("ok{warnings}"), "{time:?}");
        let own = gif(&file);
        assert_eq!((own.times.len(), own.times.iter().sum()), (left, sum), "{time:?}");
        assert_eq!(own.pictures.last(), all.last(), "{time:?}");
    }
}

/// The pictures of a PNG are all of one form, which the first does not tell.
#[test]
fn a_later_picture_may_need_more_than_the_first() {
    let folder = Folder::new();
    let few = pictures(2, 100);
    let many = pictures(4, 100);
    let clear = [&many[..], &[vec![[1, 2, 3, 128]; 100]]].concat();
    let clear_at_once = [&[vec![[1, 2, 3, 0]; 100]], &many[..]].concat();
    for (all, colour) in [(few, 3), (many, 2), (clear, 6), (clear_at_once, 6)] {
        let (_, codes, file) = folder.convert(&film(&all, (1, 10)), "png", &[]);
        assert_eq!(codes, "ok");
        assert_eq!(png(&file).pictures, all);
        // Its header says what its pixels are.
        assert_eq!(file[25], colour);
    }
}

/// What is the same as before is not written again, and a warning counts what is new alone.
#[test]
fn only_what_changes_is_written() {
    let folder = Folder::new();
    // 250 colours, and then 250 others in the places of half of them.
    let first: Vec<Pixel> = (0..250).map(|own| [own, 0, 0, 255]).collect();
    let second: Vec<Pixel> = (0..250).map(|own| [own, u8::from(own % 2 == 0), 0, 255]).collect();
    let all = [first, second.clone(), second];
    let (result, codes, file) = folder.convert(&film(&all, (1, 10)), "gif", &[]);
    assert_eq!((codes.as_str(), result.get("frames")), ("ok", Some(&Value::from(2_u32))));
    let own = gif(&file);
    assert_eq!((own.pictures.as_slice(), own.times.as_slice()), (&all[..2], &[100, 200][..]));
    let many: Vec<Pixel> =
        (0..300_u16).map(|own| [own.to_be_bytes()[1], own.to_be_bytes()[0], 7, 255]).collect();
    let all = [vec![[0, 0, 0, 255]; 300], many];
    let (_, codes, _) = folder.convert(&film(&all, (1, 10)), "gif", &[]);
    assert_eq!(codes, "ok colours_reduced");
}

/// A film that is cut short is converted up to there only if that was asked for.
#[test]
fn a_film_that_is_cut_short_is_told_of() {
    let folder = Folder::new();
    let whole = film(&pictures(5, 50), (1, 10));
    // The end, and the last picture with its control: two chunks of 12 bytes more than they hold.
    let last = whole.windows(4).rposition(|own| own == b"fcTL").unwrap() - 4;
    let cut = &whole[..last];
    let (_, codes, file) = folder.convert(cut, "png", &[]);
    assert_eq!((codes.as_str(), file.len()), ("damaged", 0));
    let (_, codes, file) = folder.convert(cut, "png", &["--allow-damaged"]);
    assert_eq!((codes.as_str(), png(&file).pictures.len()), ("ok incomplete", 4));
    // A GIF does not say how many pictures it has, only where it ends; some programs forget that.
    let whole = sample("disposal.gif");
    let (_, codes, file) = folder.convert(&whole[..whole.len() - 1], "png", &[]);
    assert_eq!((codes.as_str(), png(&file).pictures.len()), ("ok incomplete", 4));
}

/// A few bytes that ask for a large picture again and again.
#[test]
fn all_pictures_together_have_a_limit() {
    let folder = Folder::new();
    // 100 pixels are allowed in one picture, and fifty times as many in all.
    for (count, wanted) in [(50, "ok"), (51, "too_large")] {
        let data = film(&pictures(count, 100), (1, 10));
        assert_eq!(folder.convert(&data, "png", &["--max-pixels", "100"]).1, wanted, "{count}");
    }
}

/// A profile of para-color's tests, and its chunk in a PNG.
fn profile(name: &str, channels: u8) -> (Vec<u8>, Vec<u8>) {
    use paranoid_topng::{Effort, Facts, Picture, Samples, encode};
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../color/tests/fixtures").join(name);
    let icc = fs::read(path).unwrap();
    let samples = vec![0; channels.into()];
    let picture = Picture { width: 1, height: 1, channels, samples: Samples::Eight(&samples) };
    let facts = Facts { icc: Some(&icc), ..Facts::default() };
    let png = encode(&picture, &facts, Effort::Fast).unwrap();
    // Behind the signature and the header.
    let length = u32::from_be_bytes(png[33..37].try_into().unwrap());
    let chunk = png[33..33 + 12 + usize::try_from(length).unwrap()].to_vec();
    assert_eq!(&chunk[4..8], b"iCCP");
    (icc, chunk)
}

/// The colours of every picture are made alike, and a profile goes along once.
#[test]
fn a_profile_counts_for_every_picture() {
    let folder = Folder::new();
    let (icc, chunk) = profile("DisplayP3-v4.icc", 3);
    let all = vec![vec![[200, 40, 40, 255]; 4], vec![[40, 200, 40, 255]; 4]];
    let samples: Vec<_> = all.iter().map(|own| own.concat()).collect();
    let told = film_of(&samples, 4, (1, 10), &chunk);
    let (_, codes, file) = folder.convert(&told, "png", &[]);
    assert_eq!((codes.as_str(), png(&file).pictures), ("ok", all));
    let info = paranoid_png::probe(&file, paranoid_png::Limits::default()).unwrap();
    assert_eq!(info.icc, Some(icc));
    let (_, codes, file) = folder.convert(&told, "gif", &[]);
    // Little CMS makes them (218, 0, 26) and (0, 204, 0) in sRGB, and both are beyond it.
    assert_eq!(codes, "ok gamut_reduced");
    for (own, wanted) in gif(&file).pictures.iter().zip([[218, 0, 26, 255], [0, 204, 0, 255]]) {
        assert!(worst(own, &[wanted; 4]) <= 1, "{own:?}");
    }
}

/// A profile of greys is of no use where the pixels are written as colours.
#[test]
fn a_grey_animation_stays_grey() {
    let folder = Folder::new();
    let (icc, chunk) = profile("sGrey-v4.icc", 1);
    let all = [vec![7, 255, 8, 128], vec![9, 255, 10, 0]];
    let told = film_of(&all, 2, (1, 10), &chunk);
    for more in [&[][..], &["--frame", "2"]] {
        let (_, codes, file) = folder.convert(&told, "png", more);
        assert_eq!(codes, "ok", "{more:?}");
        let info = paranoid_png::probe(&file, paranoid_png::Limits::default()).unwrap();
        assert_eq!((info.icc.as_ref(), info.channels().count()), (Some(&icc), 2), "{more:?}");
        if more.is_empty() {
            let wanted = [[[7, 7, 7, 255], [8, 8, 8, 128]], [[9, 9, 9, 255], [10, 10, 10, 0]]];
            assert_eq!(png(&file).pictures, wanted);
        }
    }
}

/// Each is cut short at many places, between two pictures too. None passes for a whole one.
#[test]
fn nothing_that_is_cut_short_passes_for_whole() {
    /// Pieces that each is cut into.
    const PIECES: usize = 60;
    let folder = Folder::new();
    for name in [
        "disposal.gif",
        "blend.apng",
        "compose.webp",
        "compose-avif.avif",
        "compose-jxl.jxl",
        "moving-heic.heic",
        "sixty.avif",
    ] {
        let whole = sample(name);
        for piece in 1..PIECES {
            let cut = &whole[..whole.len() * piece / PIECES];
            let (_, codes, _) = folder.convert(cut, "png", &["--allow-damaged"]);
            let is_told = !codes.starts_with("ok") || codes.contains("incomplete");
            assert!(is_told, "{name}, {} of {}: {codes}", cut.len(), whole.len());
        }
    }
    // Between two pictures, by the chunks and blocks of the files.
    for (name, length) in [
        ("compose.webp", 196),
        ("compose.webp", 818),
        ("compose-jxl.jxl", 170),
        ("moving-heic.heic", 1400),
        // Behind the picture for other programs, before the first of the animation.
        ("default-image.apng", 209),
    ] {
        let (_, codes, _) = folder.convert(&sample(name)[..length], "png", &[]);
        assert_eq!(codes, "damaged", "{name}, {length}");
        let (_, codes, _) = folder.convert(&sample(name)[..length], "gif", &["--allow-damaged"]);
        assert!(
            codes.starts_with("ok incomplete") || codes.contains(" incomplete"),
            "{name}: {codes}"
        );
    }
}

/// A PNG whose animation cannot be read has a still picture, which browsers show. It is not all that was there.
#[test]
fn an_animation_that_makes_no_sense_is_damage() {
    let folder = Folder::new();
    let whole = film(&pictures(4, 3), (1, 10));
    let places: Vec<_> = (0..whole.len())
        .filter(|at| matches!(whole.get(*at..at + 4), Some(b"acTL" | b"fcTL" | b"fdAT")))
        .collect();
    assert_eq!(places.len(), 8);
    for at in places {
        let mut file = whole.clone();
        // A bit of what is in the chunk, so that its sum is wrong.
        file[at + 5] ^= 1;
        assert_eq!(folder.convert(&file, "png", &[]).1, "damaged", "{at}");
    }
    // One picture, by what it says, and four.
    let at = whole.windows(4).position(|own| own == b"acTL").unwrap();
    let one = chunk(*b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]);
    let file = [&whole[..at - 4], &one, &whole[at - 4 + one.len()..]].concat();
    assert_eq!(folder.convert(&file, "png", &[]).1, "damaged");
    assert_eq!(folder.convert(&file, "jpeg", &[]).1, "ok");
}

/// The decoder of AVIF tells times to the thousandth, and there are 60 of these in a second.
#[test]
fn a_film_in_an_avif_keeps_its_speed() {
    let folder = Folder::new();
    let (_, codes, file) = folder.convert(&sample("sixty.avif"), "png", &[]);
    assert_eq!(codes, "ok");
    let mut frames = paranoid_png::Frames::new(&file, paranoid_png::Limits::default()).unwrap();
    for _ in 0..30 {
        let frame = frames.next_frame().unwrap().unwrap();
        assert_eq!(u32::from(frame.delay_num) * 60, u32::from(frame.delay_den));
    }
    let (_, _, file) = folder.convert(&sample("sixty.avif"), "gif", &[]);
    assert_eq!(gif(&file).times.iter().sum::<u32>(), 500);
}

/// What stays the same loses nothing, however often it is told.
#[test]
fn the_same_picture_again_is_shown_longer() {
    let folder = Folder::new();
    let two = pictures(2, 2);
    let all: Vec<_> = two.iter().flat_map(|own| std::iter::repeat_n(own.clone(), 6)).collect();
    let (_, codes, file) = folder.convert(&film(&all, (1, 60)), "gif", &["--strict"]);
    assert_eq!(codes, "ok");
    let own = gif(&file);
    assert_eq!((own.pictures, own.times), (two, vec![100, 100]));
    // What is clear is alike, whatever colour it hides.
    let all: Vec<_> = (0..12).map(|own| vec![[own, 9, own, 0], [own / 6, 1, 1, 255]]).collect();
    let (_, codes, file) = folder.convert(&film(&all, (1, 60)), "gif", &["--strict"]);
    assert_eq!((codes.as_str(), gif(&file).times), ("ok", vec![100, 100]));
    // Longer than one picture of a GIF can be shown.
    let all = vec![two_of(&all); 2].concat();
    let (_, codes, file) = folder.convert(&film(&all, (400, 1)), "gif", &[]);
    assert_eq!((codes.as_str(), gif(&file).times.iter().sum::<u32>()), ("ok", 1_600_000));
}

/// The first picture, twice.
fn two_of(all: &[Vec<Pixel>]) -> Vec<Vec<Pixel>> {
    vec![all[0].clone(); 2]
}

/// One picture for programs that show animations, beside another for those that do not.
#[test]
fn a_hidden_picture_is_not_taken_for_the_animation() {
    let folder = Folder::new();
    let whole = film(&pictures(2, 3), (1, 10));
    // Without the first control the first picture is no part of it. Its chunk has 26 bytes, and 12 more.
    let at = whole.windows(4).position(|own| own == b"fcTL").unwrap() - 4;
    let mut file = [&whole[..at], &whole[at + 38..]].concat();
    for (name, number, count) in [(b"acTL", 1_u32, 8), (b"fcTL", 0, 26), (b"fdAT", 1, 0)] {
        let at = file.windows(4).position(|own| own == name).unwrap();
        let length = usize::try_from(u32::from_be_bytes(file[at - 4..at].try_into().unwrap()));
        let length = length.unwrap();
        assert!(count == 0 || count == length);
        file[at + 4..at + 8].copy_from_slice(&number.to_be_bytes());
        let sum = paranoid_inflate::crc32(&[&file[at..at + 4 + length]]).to_be_bytes();
        file[at + 4 + length..at + 8 + length].copy_from_slice(&sum);
    }
    let (_, codes, made) = folder.convert(&file, "png", &[]);
    assert_eq!(
        (codes.as_str(), png(&made).pictures),
        ("ok cover_dropped", pictures(2, 3)[1..].to_vec())
    );
    assert_eq!(folder.convert(&file, "jpeg", &[]).1, "ok frames_dropped");
}

/// An image of no pixels in a GIF is shown for its time, and changes nothing.
#[test]
fn an_empty_picture_changes_nothing() {
    let folder = Folder::new();
    let head = b"GIF89a\x01\0\x01\0\x80\0\0\x09\x08\x07\xff\xff\xff";
    let picture = b"!\xf9\x04\x04\x05\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0";
    // Its place is to be cleared after it.
    let empty = b"!\xf9\x04\x08\x05\0\0\0,\0\0\0\0\0\0\0\0\0\x02\0";
    let file = [&head[..], picture, empty, empty, b";"].concat();
    let (_, codes, made) = folder.convert(&file, "png", &[]);
    assert_eq!(codes, "ok");
    let own = png(&made);
    assert_eq!((own.pictures, own.times), (vec![vec![[9, 8, 7, 255]]; 3], vec![50; 3]));
    let (_, codes, _) = folder.convert(&[&head[..], b";"].concat(), "png", &[]);
    assert_eq!(codes, "corrupt");
}
