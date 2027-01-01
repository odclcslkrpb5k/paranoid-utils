//! The fonts that are installed, for drawings that name them. The parent looks for them, since the child may open nothing:
//! it reads the few tables of each that say what it is called, how it looks and which characters it has, and hands a whole
//! file over only when that is the one. Fonts are the machine's own and no stranger's, and what is read of them is read
//! within bounds all the same.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_font::Face;

use crate::parent::OPEN_FLAGS;
use crate::talk::{Ask, Family};

/// What is in files of these extensions is looked at.
const EXTENSIONS: [&str; 4] = ["ttf", "otf", "ttc", "otc"];
/// How deep folders are looked into: distributions have two or three, and a link may go round.
const DEEPEST: u32 = 8;
/// The most files that are looked at below each place. A machine for design work has some thousands.
const MOST_FILES: usize = 20_000;
/// The most folders that are looked into below each where fonts are, should a link lead to where there are no fonts but much else. TeX's have some thousand.
const MOST_FOLDERS: usize = 4096;
/// The longest table that is read, in bytes. The largest character maps have some hundred thousand.
const LONGEST_TABLE: u32 = 1 << 22;
/// The most that is read of one file to learn its fonts' names, in bytes. The largest collections take some hundred thousand.
const MOST_NAMING: u64 = 1 << 24;
/// The most that is kept of all fonts' character maps, in bytes. Those of every Noto font take some 50 million. Fonts past that
/// count as having no characters, and are still found by name.
const MOST_MAPS: u64 = 1 << 28;
/// The longest font that is handed over, in bytes: the largest there are, of Chinese, Japanese and Korean, have some 100 MB.
const LONGEST_FONT: u64 = 1 << 28;

/// What tells a font from others, and what a font has to have to be read at all.
const NAMING: [[u8; 4]; 6] = [*b"head", *b"hhea", *b"maxp", *b"name", *b"OS/2", *b"fvar"];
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
    /// What can be set of it, such as `wght`, if it is a variable font.
    axes: Vec<[u8; 4]>,
    /// The tables of its characters, once they were asked for; empty if they cannot be read.
    map: OnceLock<Vec<u8>>,
}

/// Every font there is.
#[derive(Default)]
pub(crate) struct Installed {
    files: Vec<PathBuf>,
    fonts: Vec<Known>,
    /// How much is kept of their character maps.
    kept: AtomicU64,
}

/// Reads so many bytes from a place of a font file, or fails.
type Source<'a> = &'a dyn Fn(&mut [u8], u64) -> io::Result<()>;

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
        // Each is searched by itself: whatever the user's own folder links to takes nothing from the system's.
        let files: BTreeSet<PathBuf> =
            folders.iter().flat_map(|folder| Search::below(folder).files).collect();
        let mut all = Self::default();
        for path in files {
            let number = all.files.len();
            let before = all.fonts.len();
            // What cannot be read is no font that could be used.
            drop(open(&path).and_then(|file| {
                look_into(&|to, at| file.read_exact_at(to, at), number, &mut all.fonts)
            }));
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

    /// The font to draw with; or, where a character is asked for, the one to draw that character with.
    pub(crate) fn find(&self, ask: &Ask) -> Option<Found> {
        match ask.character {
            None => self.choose(ask, &|_| true),
            Some(character) => self.choose(ask, &|font| self.has(font, character)),
        }
    }

    /// The first family asked for that is there; else one made to take its place; else the usual one. Only fonts that are
    /// `fit` count.
    fn choose(&self, ask: &Ask, fit: &dyn Fn(&Known) -> bool) -> Option<Found> {
        for family in &ask.families {
            let mut generic = family.clone();
            if let Family::Named(name) = family {
                if let Some(font) = self.of_family(name, ask, fit) {
                    return Some(font.found(ask, true));
                }
                let alike = ALIKE.iter().find(|(own, _)| own.eq_ignore_ascii_case(name));
                let places = alike.map_or(&[][..], |(_, places)| places);
                if let Some(font) = places.iter().find_map(|name| self.of_family(name, ask, fit)) {
                    return Some(font.found(ask, false));
                }
                // CSS has these in any letter case, which paranoid-svg does not know.
                let Some(own) = Family::generic(name) else { continue };
                generic = own;
            }
            let names: &[&str] = match generic {
                Family::Serif => &SERIF,
                Family::SansSerif => &SANS_SERIF,
                Family::Monospace => &MONOSPACE,
                // Linux has no usual ones.
                Family::Cursive | Family::Fantasy | Family::Named(_) => continue,
            };
            if let Some(font) = self.usual(names, ask, fit) {
                return Some(font.found(ask, true));
            }
        }
        let any = || nearest(self.fonts.iter().filter(|font| fit(font)), ask);
        let font = self.usual(&SERIF, ask, fit).or_else(any)?;
        // A drawing that names none has what every program takes then.
        Some(font.found(ask, ask.families.is_empty()))
    }

    /// The first of some families that is there, those before others that have letters of the slant asked for.
    fn usual(&self, names: &[&str], ask: &Ask, fit: &dyn Fn(&Known) -> bool) -> Option<&Known> {
        let all = || names.iter().filter_map(|name| self.of_family(name, ask, fit));
        all().find(|font| font.is_italic == ask.is_italic).or_else(|| all().next())
    }

    fn of_family(&self, name: &str, ask: &Ask, fit: &dyn Fn(&Known) -> bool) -> Option<&Known> {
        nearest(self.fonts.iter().filter(|font| is_named(font, name) && fit(font)), ask)
    }

    fn has(&self, font: &Known, character: char) -> bool {
        let map = font.map.get_or_init(|| {
            let file = self.files.get(font.file).and_then(|path| open(path).ok());
            let map = file.and_then(|file| {
                let source: Source<'_> = &|to, at| file.read_exact_at(to, at);
                let most = MOST_MAPS.saturating_sub(self.kept.load(Ordering::Relaxed));
                assembled(&tables(source, font.index, &MAPPING, &mut { most }).ok()?).ok()
            });
            let map = map.unwrap_or_default();
            self.kept.fetch_add(u64::try_from(map.len()).unwrap_or(u64::MAX), Ordering::Relaxed);
            map
        });
        has_character(map, character)
    }
}

fn has_character(map: &[u8], character: char) -> bool {
    Face::parse(map, 0).is_ok_and(|face| face.glyph(character).is_some())
}

impl Known {
    fn found(&self, ask: &Ask, is_asked_for: bool) -> Found {
        Found { file: self.file, index: self.index, is_exact: is_asked_for && self.has_style(ask) }
    }

    /// Whether it is italic, bold, condensed or expanded if that is asked for, or can be made so. Nothing else makes it so.
    fn has_style(&self, ask: &Ask) -> bool {
        /// From here on a weight is bold: semi-bold.
        const BOLD: u16 = 600;
        /// Neither condensed nor expanded.
        const NORMAL: u16 = 5;
        let can = |axis: &[u8; 4]| self.axes.contains(axis);
        let is_slanted = self.is_italic || can(b"ital") || can(b"slnt");
        let is_bold = self.weight >= BOLD || can(b"wght");
        let is_wide_right = self.width.cmp(&NORMAL) == ask.width.cmp(&NORMAL) || can(b"wdth");
        (is_slanted || !ask.is_italic)
            && (is_bold || ask.weight < BOLD)
            && (is_wide_right || ask.width == NORMAL)
    }
}

fn is_named(font: &Known, name: &str) -> bool {
    font.families.iter().any(|own| own.eq_ignore_ascii_case(name))
}

/// The nearest of some fonts as CSS has it (CSS Fonts 3, 5.2): by width, then slant, then weight.
fn nearest<'a>(among: impl Iterator<Item = &'a Known>, ask: &Ask) -> Option<&'a Known> {
    among.min_by_key(|font| {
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
    })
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

/// The files that are fonts by their names. They come in order, so that the same is chosen each time.
#[derive(Default)]
struct Search {
    files: BTreeSet<PathBuf>,
    /// The folders looked into, by device and number: links may go round, or lead to one place by many ways.
    seen: BTreeSet<(u64, u64)>,
}

impl Search {
    /// Every one below `folder`, which is looked through level by level: each folder is come to by its shortest way, so that
    /// none is left out as too deep that is not.
    fn below(folder: &Path) -> Self {
        let mut all = Self::default();
        let mut level = vec![folder.to_owned()];
        for _ in 0..=DEEPEST {
            let mut next = Vec::new();
            for folder in level {
                all.look_into(&folder, &mut next);
            }
            level = next;
        }
        all
    }

    /// Adds the files of a folder, and to `next` what may be folders in it.
    fn look_into(&mut self, folder: &Path, next: &mut Vec<PathBuf>) {
        let Ok(own) = fs::metadata(folder) else { return };
        let is_enough = self.seen.len() >= MOST_FOLDERS;
        if !own.is_dir() || is_enough || !self.seen.insert((own.dev(), own.ino())) {
            return;
        }
        let Ok(entries) = fs::read_dir(folder) else { return };
        for entry in entries.filter_map(Result::ok) {
            if self.files.len() >= MOST_FILES {
                return;
            }
            let path = entry.path();
            let extension = path.extension().and_then(|own| own.to_str()).unwrap_or_default();
            if EXTENSIONS.iter().any(|own| own.eq_ignore_ascii_case(extension)) {
                self.files.insert(path);
            } else if next.len() < MOST_FOLDERS
                && entry.file_type().is_ok_and(|own| own.is_dir() || own.is_symlink())
            {
                next.push(path);
            }
        }
    }
}

fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(OPEN_FLAGS).open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(io::ErrorKind::InvalidInput.into()) }
}

/// Adds the fonts of a file.
fn look_into(file: Source<'_>, number: usize, fonts: &mut Vec<Known>) -> io::Result<()> {
    let mut left = MOST_NAMING;
    for index in 0..count(file)? {
        let found = tables(file, index, &NAMING, &mut left)?;
        let naming = assembled(&found)?;
        let Ok(face) = Face::parse(&naming, 0) else { continue };
        let mut families = Vec::new();
        // A name is no longer than this in any font that is meant to be found by it.
        face.families(|name| families.push(name.take(128).collect()));
        let style = face.style();
        let variations = found.list.iter().find(|(tag, _)| tag == b"fvar");
        fonts.push(Known {
            file: number,
            index,
            families,
            weight: style.weight,
            width: style.width,
            is_italic: style.italic,
            axes: variations.and_then(|(_, table)| axes(table)).unwrap_or_default(),
            map: OnceLock::new(),
        });
    }
    Ok(())
}

/// Reads `data` as a font file, each way that files are read here: for what fuzzes it.
pub(crate) fn exercise(data: &[u8]) {
    let source: Source<'_> = &|to, at| {
        let from = usize::try_from(at).ok().and_then(|at| data.get(at..)?.get(..to.len()));
        to.copy_from_slice(from.ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    };
    let mut fonts = Vec::new();
    // What was found before something was amiss is used too.
    drop(look_into(source, 0, &mut fonts));
    for font in fonts {
        let map = tables(source, font.index, &MAPPING, &mut { MOST_NAMING });
        if let Ok(map) = map.and_then(|map| assembled(&map)) {
            has_character(&map, 'A');
            has_character(&map, '\u{1f600}');
        }
    }
}

/// What can be set of a variable font, from its table `fvar`.
fn axes(table: &[u8]) -> Option<Vec<[u8; 4]>> {
    let number = |at: usize| {
        let bytes = table.get(at..)?.first_chunk::<2>()?;
        Some(usize::from(u16::from_be_bytes(*bytes)))
    };
    // Where the axes are, how many, and how long each is.
    let (start, count, length) = (number(4)?, number(8)?, number(10)?);
    let all = table.get(start..)?.chunks_exact(length.max(4)).take(count);
    Some(all.filter_map(|axis| axis.first_chunk::<4>().copied()).collect())
}

fn number(file: Source<'_>, at: u64) -> io::Result<u32> {
    let mut bytes = [0; 4];
    file(&mut bytes, at)?;
    Ok(u32::from_be_bytes(bytes))
}

/// How many fonts a file has: one, but for a collection.
fn count(file: Source<'_>) -> io::Result<u32> {
    /// The most of a collection that are looked at. The largest have some dozens.
    const MOST: u32 = 256;
    let is_collection = number(file, 0)?.to_be_bytes() == *b"ttcf";
    if is_collection { Ok(number(file, 8)?.min(MOST)) } else { Ok(1) }
}

/// Some tables of a font, by their names.
struct Tables {
    /// What the font begins with, which says what kind it is.
    kind: u32,
    list: Vec<([u8; 4], Vec<u8>)>,
}

/// The length of what is before a font's list of tables, and of an entry in it.
const LENGTHS: (u32, u32) = (12, 16);

/// Those of the `wanted` tables that a font has. They may have `left` bytes together, and what they take is taken from it.
fn tables(file: Source<'_>, index: u32, wanted: &[[u8; 4]], left: &mut u64) -> io::Result<Tables> {
    /// The most tables that a font is thought to have. Few have 30.
    const MOST: u16 = 256;
    let is_collection = number(file, 0)?.to_be_bytes() == *b"ttcf";
    let place = u64::from(index).saturating_mul(4).saturating_add(12);
    let start = if is_collection { u64::from(number(file, place)?) } else { 0 };
    let kind = number(file, start)?;
    let mut count = [0; 2];
    file(&mut count, start.saturating_add(4))?;
    let mut list: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for entry in 0..u16::from_be_bytes(count).min(MOST) {
        let entry = u64::from(entry).saturating_mul(LENGTHS.1.into());
        let at = start.saturating_add(LENGTHS.0.into()).saturating_add(entry);
        let tag = number(file, at)?.to_be_bytes();
        let length = number(file, at.saturating_add(12))?;
        let is_had = list.iter().any(|(own, _)| *own == tag);
        if !wanted.contains(&tag) || is_had || length > LONGEST_TABLE {
            continue;
        }
        *left = left.checked_sub(length.into()).ok_or(io::ErrorKind::FileTooLarge)?;
        let length = usize::try_from(length).unwrap_or_default();
        let mut table = Vec::new();
        table.try_reserve_exact(length)?;
        table.resize(length, 0);
        file(&mut table, number(file, at.saturating_add(8))?.into())?;
        list.push((tag, table));
    }
    Ok(Tables { kind, list })
}

/// A font of these tables alone.
fn assembled(tables: &Tables) -> io::Result<Vec<u8>> {
    let count = u16::try_from(tables.list.len()).unwrap_or(u16::MAX);
    let mut at = LENGTHS.0.saturating_add(LENGTHS.1.saturating_mul(count.into()));
    let bytes = tables.list.iter().map(|(_, table)| table.len());
    let whole = bytes.fold(usize::try_from(at).unwrap_or(0), usize::saturating_add);
    let mut font = Vec::new();
    font.try_reserve_exact(whole)?;
    font.extend(tables.kind.to_be_bytes());
    font.extend(count.to_be_bytes());
    // Three numbers that help to search the list, which nobody here does.
    font.extend([0; 6]);
    for (tag, table) in &tables.list {
        let length = u32::try_from(table.len()).unwrap_or(u32::MAX);
        font.extend(tag);
        font.extend([0; 4]);
        font.extend(at.to_be_bytes());
        font.extend(length.to_be_bytes());
        at = at.saturating_add(length);
    }
    for (_, table) in &tables.list {
        font.extend(table);
    }
    Ok(font)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use super::{Ask, Family, Installed, Known, MOST_FOLDERS, NAMING, Search, folders, tables};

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
            axes: Vec::new(),
            map: OnceLock::new(),
        };
        let fonts = fonts.iter().enumerate().map(known).collect();
        Installed { fonts, ..Installed::default() }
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
            (vec![named("Sans-Serif")], (1, true)),
            (vec![named("system-ui")], (1, true)),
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
        assert_eq!(found(&all, &ask(&[Family::Serif], 400, true)), Some((0, false)));
    }

    #[test]
    fn a_style_that_is_not_there_is_told() {
        let mut all = installed(&[("x", 400, 5, false)]);
        let asks = [(700, 5, false), (400, 5, true), (400, 3, false), (400, 7, false)];
        let is_exact = |all: &Installed, (weight, width, is_italic)| {
            let ask = Ask { width, ..ask(&[named("x")], weight, is_italic) };
            found(all, &ask).unwrap().1
        };
        for ask in asks {
            assert!(!is_exact(&all, ask), "{ask:?}");
        }
        assert!(is_exact(&all, (500, 5, false)));
        all.fonts[0].axes = vec![*b"wght", *b"slnt", *b"wdth"];
        for ask in asks {
            assert!(is_exact(&all, ask), "{ask:?}");
        }
        // A family that is bold by nature is what was asked for.
        assert!(is_exact(&installed(&[("x", 900, 3, true)]), (400, 5, false)));
    }

    #[test]
    fn a_character_is_taken_from_the_families_asked_for_first() {
        let all = installed(&[("a", 400, 5, false), ("b", 700, 5, false), ("c", 400, 5, false)]);
        let asked = ask(&[named("c"), named("b")], 400, false);
        // As if only `a` and `b` had it.
        let font = all.choose(&asked, &|font| font.file < 2).unwrap();
        assert_eq!(font.file, 1);
        let font = all.choose(&asked, &|font| font.file < 1).unwrap();
        assert_eq!(font.file, 0);
    }

    /// An empty folder of this test's own.
    fn folder(name: &str) -> PathBuf {
        let own = std::env::temp_dir().join(format!("para-convert-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&own).unwrap();
        own
    }

    #[test]
    fn links_that_go_round_are_followed_once() {
        let folder = folder("links");
        for name in ["a", "b", "c", "d", "e", "f"] {
            std::os::unix::fs::symlink(&folder, folder.join(name)).unwrap();
        }
        std::fs::write(folder.join("x.ttf"), "").unwrap();
        let search = Search::below(&folder);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((search.files.len(), search.seen.len()), (1, 1));
    }

    /// The user's folder links to the system's from where nothing below is looked into, and to very many folders.
    #[test]
    fn what_one_folder_links_to_hides_nothing_of_another() {
        let folder = folder("hidden");
        let (own, system) = (folder.join("own"), folder.join("system"));
        let deep = own.join("1/2/3/4/5/6/7");
        std::fs::create_dir_all(&deep).unwrap();
        for number in 0..MOST_FOLDERS {
            std::fs::create_dir(own.join(format!("x{number}"))).unwrap();
        }
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
        std::fs::create_dir(&system).unwrap();
        std::fs::create_dir(system.join("a")).unwrap();
        std::fs::copy(fonts.join("para-test.ttf"), system.join("a/a.ttf")).unwrap();
        std::os::unix::fs::symlink(&system, deep.join("8")).unwrap();
        let all = Installed::among(&[own, system]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(all.fonts.len(), 1);
    }

    /// A file whose list names one table over and over would otherwise be read over and over.
    #[test]
    fn what_a_damaged_font_makes_us_read_is_limited() {
        const LENGTH: u32 = 1 << 20;
        let entry = [&b"name\0\0\0\0\0\0\0\0"[..], &LENGTH.to_be_bytes()].concat();
        let mut font = b"\0\x01\0\0\x01\0\0\0\0\0\0\0".to_vec();
        font.extend(entry.repeat(256));
        let read = Cell::new(0);
        let source = |to: &mut [u8], at: u64| {
            read.set(read.get() + to.len());
            let from = font.get(usize::try_from(at).unwrap()..).unwrap_or_default();
            let length = from.len().min(to.len());
            to[..length].copy_from_slice(&from[..length]);
            Ok(())
        };
        let mut left = u64::from(LENGTH) + 1;
        assert_eq!(tables(&source, 0, &NAMING, &mut left).unwrap().list.len(), 1);
        assert_eq!(left, 1);
        assert!(read.get() < 2 << 20);
        assert!(tables(&source, 0, &NAMING, &mut left).is_err());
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
        assert_eq!(found(&all, &ask(&[named("x")], 700, false)), Some((2, false)));
    }

    #[test]
    fn a_font_is_known_by_its_own_tables() {
        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts");
        let all = Installed::among(&[fonts]);
        assert_eq!(all.files.len(), 1);
        let with = |character| Ask { character: Some(character), ..ask(&[], 400, false) };
        assert_eq!(found(&all, &ask(&[named("para test")], 400, false)), Some((0, true)));
        assert_eq!(found(&all, &with('A')), Some((0, true)));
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
