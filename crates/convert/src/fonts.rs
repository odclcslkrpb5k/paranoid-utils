//! The fonts that are installed, for drawings that name them. The parent looks for them, since the child may open nothing:
//! it reads the few tables of each that say what it is called, how it looks and which characters it has, and hands a whole
//! file over only when that is the one. Fonts are the machine's own and no stranger's, and what is read of them is read
//! within bounds all the same.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use paranoid_font::Face;

use crate::parent::OPEN_FLAGS;
use crate::talk::{Ask, Family};

/// What is in files of these extensions is looked at.
const EXTENSIONS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];
/// How deep folders are looked into: distributions have two or three, and a link may go round.
const DEEPEST: u32 = 8;
/// The most files that are looked at. A machine for design work has some thousands.
const MOST_FILES: usize = 20_000;
/// The longest table that is read, in bytes. The largest character maps have some hundred thousand.
const LONGEST_TABLE: u32 = 1 << 22;
/// The longest font that is handed over, in bytes: the largest there are, of Chinese, Japanese and Korean, have some 100 MB.
const LONGEST_FONT: u64 = 1 << 28;

/// What tells a font from others, and what a font has to have to be read at all.
const NAMING: [[u8; 4]; 5] = [*b"head", *b"hhea", *b"maxp", *b"name", *b"OS/2"];
/// The same with its characters.
const MAPPING: [[u8; 4]; 4] = [*b"head", *b"hhea", *b"maxp", *b"cmap"];

/// Which fonts stand for each generic family, the first that is installed: the usual ones of Linux desktops.
const SERIF: [&str; 5] =
    ["DejaVu Serif", "Noto Serif", "Liberation Serif", "Times New Roman", "FreeSerif"];
/// See [`SERIF`].
const SANS_SERIF: [&str; 6] =
    ["DejaVu Sans", "Noto Sans", "Liberation Sans", "Cantarell", "Arial", "FreeSans"];
/// See [`SERIF`].
const MONOSPACE: [&str; 5] =
    ["DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono", "Courier New", "FreeMono"];
/// Fonts that drawings name and Linux seldom has, and those made to take exactly their place, letter by letter.
const ALIKE: [(&str, &[&str]); 7] = [
    ("Arial", &["Liberation Sans", "Arimo"]),
    ("Helvetica", &["Liberation Sans", "Arimo", "Nimbus Sans"]),
    ("Times New Roman", &["Liberation Serif", "Tinos"]),
    ("Times", &["Liberation Serif", "Tinos", "Nimbus Roman"]),
    ("Courier New", &["Liberation Mono", "Cousine"]),
    ("Courier", &["Liberation Mono", "Cousine", "Nimbus Mono PS"]),
    ("Calibri", &["Carlito"]),
];

/// One font of a file.
struct Known {
    /// Its file's place in [`Installed::files`].
    file: usize,
    /// Its place in the file, 0 but in a collection.
    index: u32,
    families: Vec<String>,
    weight: u16,
    width: u16,
    is_italic: bool,
    /// The tables of its characters, once they were asked for; empty if they cannot be read.
    map: OnceLock<Vec<u8>>,
}

/// Every font there is.
#[derive(Default)]
pub(crate) struct Installed {
    files: Vec<PathBuf>,
    fonts: Vec<Known>,
}

/// A font that was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) file: usize,
    pub(crate) index: u32,
    /// It is one that was asked for, and no other in its place.
    pub(crate) is_exact: bool,
}

impl Installed {
    /// The fonts of the system and of the user, looked for once, when the first drawing wants one.
    pub(crate) fn here() -> &'static Self {
        static HERE: OnceLock<Installed> = OnceLock::new();
        HERE.get_or_init(|| Self::among(&folders(|name| std::env::var_os(name))))
    }

    fn among(folders: &[PathBuf]) -> Self {
        let mut files = BTreeSet::new();
        for folder in folders {
            gather(folder, 0, &mut files);
        }
        let mut all = Self::default();
        for path in files {
            let number = all.files.len();
            let before = all.fonts.len();
            // What cannot be read is no font that could be used.
            drop(look_into(&path, number, &mut all.fonts));
            if all.fonts.len() > before {
                all.files.push(path);
            }
        }
        all
    }

    /// A whole font file, and its length.
    pub(crate) fn open(&self, file: usize) -> io::Result<(File, u64)> {
        let path = self.files.get(file).ok_or(io::ErrorKind::NotFound)?;
        let file = open(path)?;
        let length = file.metadata()?.len();
        if length > LONGEST_FONT {
            Err(io::ErrorKind::FileTooLarge.into())
        } else {
            Ok((file, length))
        }
    }

    pub(crate) fn find(&self, ask: &Ask) -> Option<Found> {
        match ask.character {
            None => self.named(ask),
            Some(character) => self.with(character, ask),
        }
    }

    /// The first family asked for that is there; else one made to take its place; else the usual one.
    fn named(&self, ask: &Ask) -> Option<Found> {
        for family in &ask.families {
            let names: &[&str] = match family {
                Family::Named(name) => {
                    if let Some(found) = self.of_family(name, ask) {
                        return Some(Found { is_exact: true, ..found });
                    }
                    let alike = ALIKE.iter().find(|(own, _)| own.eq_ignore_ascii_case(name));
                    let places = alike.map_or(&[][..], |(_, places)| places);
                    if let Some(found) = places.iter().find_map(|name| self.of_family(name, ask)) {
                        return Some(found);
                    }
                    continue;
                }
                Family::Serif => &SERIF,
                Family::SansSerif => &SANS_SERIF,
                Family::Monospace => &MONOSPACE,
                // Linux has no usual ones.
                Family::Cursive | Family::Fantasy => continue,
            };
            if let Some(found) = self.usual(names, ask) {
                return Some(Found { is_exact: true, ..found });
            }
        }
        let found = self.usual(&SERIF, ask).or_else(|| nearest(self.fonts.iter(), ask))?;
        // A drawing that names none has what every program takes then.
        Some(Found { is_exact: ask.families.is_empty(), ..found })
    }

    /// The first of some families that is there, those before others that have letters of the slant asked for.
    fn usual(&self, names: &[&str], ask: &Ask) -> Option<Found> {
        let slanted = |name: &&&str| {
            let is_it = |font: &Known| is_named(font, name) && font.is_italic == ask.is_italic;
            self.fonts.iter().any(is_it)
        };
        let first = names.iter().find(slanted).or_else(|| {
            names.iter().find(|name| self.fonts.iter().any(|font| is_named(font, name)))
        });
        self.of_family(first?, ask)
    }

    fn of_family(&self, name: &str, ask: &Ask) -> Option<Found> {
        nearest(self.fonts.iter().filter(|font| is_named(font, name)), ask)
    }

    /// The nearest font that has a character.
    fn with(&self, character: char, ask: &Ask) -> Option<Found> {
        let has = |font: &&Known| {
            let map = font.map.get_or_init(|| {
                let path = self.files.get(font.file);
                let file = path.and_then(|path| open(path).ok());
                file.and_then(|file| tables(&file, font.index, &MAPPING).ok()).unwrap_or_default()
            });
            Face::parse(map, 0).is_ok_and(|face| face.glyph(character).is_some())
        };
        nearest(self.fonts.iter().filter(has), ask)
    }
}

fn is_named(font: &Known, name: &str) -> bool {
    font.families.iter().any(|own| own.eq_ignore_ascii_case(name))
}

/// The nearest of some fonts as CSS has it (CSS Fonts 3, 5.2): by width, then slant, then weight.
fn nearest<'a>(among: impl Iterator<Item = &'a Known>, ask: &Ask) -> Option<Found> {
    let distance = |font: &&Known| {
        // Of two that are as far, the one on the side that CSS looks at first.
        let is_width_wrong =
            if ask.width <= 5 { font.width > ask.width } else { font.width < ask.width };
        let is_weight_right = match ask.weight {
            400..=500 if (ask.weight..=500).contains(&font.weight) => 2_u8,
            0..=500 => u8::from(font.weight <= ask.weight),
            _ => u8::from(font.weight >= ask.weight),
        };
        (
            (is_width_wrong, font.width.abs_diff(ask.width)),
            font.is_italic != ask.is_italic,
            (font.weight != ask.weight, Reverse(is_weight_right), font.weight.abs_diff(ask.weight)),
        )
    };
    let font = among.min_by_key(distance)?;
    Some(Found { file: font.file, index: font.index, is_exact: false })
}

/// Where fonts are, by the XDG Base Directory Specification and by older custom.
fn folders(variable: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    // A path that is not absolute is to be taken for none, as the specification has it.
    let path = |name| variable(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let home = path("HOME");
    let own = path("XDG_DATA_HOME").or_else(|| Some(home.as_ref()?.join(".local/share")));
    let shared = variable("XDG_DATA_DIRS").filter(|own| !own.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let shared = std::env::split_paths(&shared).filter(|path| path.is_absolute());
    let mut all: Vec<PathBuf> =
        own.into_iter().chain(shared).map(|own| own.join("fonts")).collect();
    all.extend(home.map(|home| home.join(".fonts")));
    all
}

/// Every file below `folder` that is a font by its name. They come in order, so that the same is chosen each time.
fn gather(folder: &Path, depth: u32, files: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        if files.len() >= MOST_FILES {
            return;
        }
        let extension = path.extension().and_then(|own| own.to_str()).unwrap_or_default();
        if EXTENSIONS.iter().any(|own| own.eq_ignore_ascii_case(extension)) {
            files.insert(path);
        } else if depth < DEEPEST && path.is_dir() {
            gather(&path, depth.saturating_add(1), files);
        }
    }
}

fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(OPEN_FLAGS).open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::ErrorKind::InvalidInput.into()) }
}

fn look_into(path: &Path, number: usize, fonts: &mut Vec<Known>) -> io::Result<()> {
    let file = open(path)?;
    for index in 0..count(&file)? {
        let naming = tables(&file, index, &NAMING)?;
        let Ok(face) = Face::parse(&naming, 0) else { continue };
        let mut families = Vec::new();
        // A name is no longer than this in any font that is meant to be found by it.
        face.families(|name| families.push(name.take(128).collect()));
        let style = face.style();
        fonts.push(Known {
            file: number,
            index,
            families,
            weight: style.weight,
            width: style.width,
            is_italic: style.italic,
            map: OnceLock::new(),
        });
    }
    Ok(())
}

fn number(file: &File, at: u64) -> io::Result<u32> {
    let mut bytes = [0; 4];
    file.read_exact_at(&mut bytes, at)?;
    Ok(u32::from_be_bytes(bytes))
}

/// How many fonts a file has: one, but for a collection.
fn count(file: &File) -> io::Result<u32> {
    /// The most of a collection that are looked at. The largest have some dozens.
    const MOST: u32 = 256;
    let is_collection = number(file, 0)?.to_be_bytes() == *b"ttcf";
    if is_collection { Ok(number(file, 8)?.min(MOST)) } else { Ok(1) }
}

/// A font of the `wanted` tables of a font alone, as far as it has them.
fn tables(file: &File, index: u32, wanted: &[[u8; 4]]) -> io::Result<Vec<u8>> {
    /// The length of what is before the list of tables, and of an entry in it.
    const LENGTHS: (u32, u32) = (12, 16);
    /// The most tables that a font is thought to have. Few have 30.
    const MOST: u16 = 256;
    let is_collection = number(file, 0)?.to_be_bytes() == *b"ttcf";
    let place = u64::from(index).saturating_mul(4).saturating_add(12);
    let start = if is_collection { u64::from(number(file, place)?) } else { 0 };
    let kind = number(file, start)?;
    let mut count = [0; 2];
    file.read_exact_at(&mut count, start.saturating_add(4))?;
    let mut found = Vec::new();
    for entry in 0..u16::from_be_bytes(count).min(MOST) {
        let entry = u64::from(entry).saturating_mul(LENGTHS.1.into());
        let at = start.saturating_add(LENGTHS.0.into()).saturating_add(entry);
        let tag = number(file, at)?.to_be_bytes();
        let length = number(file, at.saturating_add(12))?;
        if wanted.contains(&tag) && length <= LONGEST_TABLE {
            let mut table = vec![0; usize::try_from(length).unwrap_or_default()];
            file.read_exact_at(&mut table, number(file, at.saturating_add(8))?.into())?;
            found.push((tag, length, table));
        }
    }
    let count = u16::try_from(found.len()).unwrap_or(u16::MAX);
    let mut font = kind.to_be_bytes().to_vec();
    font.extend(count.to_be_bytes());
    // Three numbers that help to search the list, which nobody here does.
    font.extend([0; 6]);
    let mut at = LENGTHS.0.saturating_add(LENGTHS.1.saturating_mul(count.into()));
    for (tag, length, _) in &found {
        font.extend(tag);
        font.extend([0; 4]);
        font.extend(at.to_be_bytes());
        font.extend(length.to_be_bytes());
        at = at.saturating_add(*length);
    }
    for (_, _, table) in found {
        font.extend(table);
    }
    Ok(font)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use super::{Ask, Family, Installed, Known, folders};

    fn ask(families: &[Family], weight: u16, is_italic: bool) -> Ask {
        Ask { families: families.to_vec(), weight, width: 5, is_italic, character: None }
    }

    fn named(name: &str) -> Family {
        Family::Named(name.to_owned())
    }

    /// Fonts by family, weight, width and slant, each in a file of its own.
    fn installed(fonts: &[(&str, u16, u16, bool)]) -> Installed {
        let known = |(file, own): (usize, &(&str, u16, u16, bool))| Known {
            file,
            index: 0,
            families: vec![own.0.to_owned()],
            weight: own.1,
            width: own.2,
            is_italic: own.3,
            map: OnceLock::new(),
        };
        let fonts = fonts.iter().enumerate().map(known).collect();
        Installed { files: Vec::new(), fonts }
    }

    fn found(all: &Installed, ask: &Ask) -> Option<(usize, bool)> {
        all.find(ask).map(|found| (found.file, found.is_exact))
    }

    #[test]
    fn the_first_family_that_is_there_is_taken() {
        let all = installed(&[
            ("DejaVu Serif", 400, 5, false),
            ("Liberation Sans", 400, 5, false),
            ("Mine", 400, 5, false),
        ]);
        for (families, wanted) in [
            (vec![named("mine"), Family::Serif], (2, true)),
            (vec![named("none"), Family::SansSerif], (1, true)),
            (vec![named("Arial"), named("Mine")], (1, false)),
            (vec![named("none")], (0, false)),
            (vec![Family::Cursive], (0, false)),
            (vec![], (0, true)),
        ] {
            assert_eq!(found(&all, &ask(&families, 400, false)), Some(wanted), "{families:?}");
        }
        assert_eq!(found(&installed(&[]), &ask(&[], 400, false)), None);
        assert_eq!(
            found(&installed(&[("x", 400, 5, false)]), &ask(&[], 400, false)),
            Some((0, true))
        );
    }

    #[test]
    fn a_generic_family_is_one_with_the_slant_asked_for() {
        let all = installed(&[("DejaVu Serif", 400, 5, false), ("Liberation Serif", 400, 5, true)]);
        assert_eq!(found(&all, &ask(&[Family::Serif], 400, true)), Some((1, true)));
        assert_eq!(found(&all, &ask(&[Family::Serif], 400, false)), Some((0, true)));
        let all = installed(&[("DejaVu Serif", 400, 5, false)]);
        assert_eq!(found(&all, &ask(&[Family::Serif], 400, true)), Some((0, true)));
    }

    /// The order in which CSS has the weights looked through.
    #[test]
    fn the_nearest_style_is_taken() {
        let weights = |all: &[u16], wanted| {
            let fonts: Vec<_> = all.iter().map(|weight| ("x", *weight, 5, false)).collect();
            let (file, _) = found(&installed(&fonts), &ask(&[named("x")], wanted, false)).unwrap();
            all[file]
        };
        assert_eq!(weights(&[300, 500, 700], 400), 500);
        assert_eq!(weights(&[300, 600], 400), 300);
        assert_eq!(weights(&[600, 900], 400), 600);
        assert_eq!(weights(&[200, 400], 300), 200);
        assert_eq!(weights(&[500, 900], 700), 900);
        assert_eq!(weights(&[500, 600], 700), 600);
        let all = installed(&[("x", 400, 3, true), ("x", 700, 5, true), ("x", 400, 5, false)]);
        assert_eq!(found(&all, &ask(&[named("x")], 400, true)), Some((1, true)));
        assert_eq!(found(&all, &ask(&[named("x")], 700, false)), Some((2, true)));
    }

    #[test]
    fn a_font_is_known_by_its_own_tables() {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
        let all = Installed::among(&[fonts]);
        assert_eq!(all.files.len(), 1);
        let with = |character| Ask { character: Some(character), ..ask(&[], 400, false) };
        assert_eq!(found(&all, &ask(&[named("para test")], 400, false)), Some((0, true)));
        assert_eq!(found(&all, &with('A')), Some((0, false)));
        assert_eq!(found(&all, &with('\u{4e00}')), None);
        assert_eq!(all.open(0).unwrap().1, 628);
        assert!(all.open(1).is_err());
    }

    #[test]
    fn fonts_are_where_the_specification_says() {
        let here = |own: &'static [(&str, &str)]| {
            let all =
                folders(|name| own.iter().find(|(own, _)| *own == name).map(|(_, own)| own.into()));
            all.iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>()
        };
        let usual = ["/usr/local/share/fonts", "/usr/share/fonts"];
        assert_eq!(here(&[]), usual);
        assert_eq!(here(&[("HOME", "here"), ("XDG_DATA_DIRS", "")]), usual);
        let own = [&["/h/.local/share/fonts"], &usual[..], &["/h/.fonts"]].concat();
        assert_eq!(here(&[("HOME", "/h")]), own);
        let all = here(&[("HOME", "/h"), ("XDG_DATA_HOME", "/d"), ("XDG_DATA_DIRS", "/a:b:/c")]);
        assert_eq!(all, ["/d/fonts", "/a/fonts", "/c/fonts", "/h/.fonts"]);
        assert!(Installed::among(&[PathBuf::from("/nonexistent")]).fonts.is_empty());
    }
}
