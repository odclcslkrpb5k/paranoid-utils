# para-convert: plan

Status: **approved by the owner, 2027-01-01.** Being built: §9 says how far.

Converts media files from one format to another, from a command line or from a JSON request. Pictures
first; sound and film when [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs) can write them.

## Goals, in order

1. **Bulletproof.** A corrupt or malicious file is handled cleanly, whatever it holds.
2. **Accurate.** Never at the cost of safety.
3. **Fast.** As fast as it can be without giving up accuracy.

They settle conflicts: a check that costs time stays, and a faster way that changes a pixel is not taken.

## 1. What it stands on

- **Reading is there.** paranoid-codecs decodes some 20 picture formats, each with limits on
  size and work.
- **Writing** PNG, JPEG and GIF is there since `c4a219d`. PNM and PAM are written here.
- **Most decoders return 8 bits a sample.** PNG and TIFF also give 16, which are kept in PNG, PNM and PAM. PNM of 16 bits is
  rounded. AVIF, HEIC, JPEG XL, EXR, HDR and DDS also offer `Light`, which holds more and is not used yet.
- **Colour is managed** by a crate of our own, `crates/color` (§5).

## 2. Use

```sh
para-convert photo.heic -o photo.jpg              # the format comes from the name
para-convert photo.heic -t jpeg                   # writes photo.jpg beside it
para-convert *.png -t jpeg -q 85 -o out/          # many files, into a folder
curl -s "$url" | para-convert - -t png -o - > a.png
para-convert photo.heic -o photo.jpg --json       # the same work, reported as JSON
echo '{"input":"a.png","output":"a.jpg","quality":85}' | para-convert
para-convert --formats --json                     # what can be read and written, and the codes of warnings and errors
para-convert --schema                             # JSON Schemas of request and answer, with every option
```

| Option | JSON key | Meaning |
|---|---|---|
| `INPUT...`, `-` | `input` | files; `-` is media on standard input |
| `-o`, `--output` | `output` | a file, a folder (one that exists, or a name that ends in `/`, which is made), or `-` |
| `-t`, `--to` | `to` | format to write; default from the output's extension |
| `--from` | `from` | format to read, whatever the file holds; default from content, and for TGA, which has no signature, from the extension |
| `-q`, `--quality` | `quality` | of a JPEG, 1 to 100; default 90 |
| `--chroma` | `chroma` | colours of a JPEG: `full` (default) or `half` as fine, which is smaller and blurs coloured text |
| `--background` | `background` | `#rrggbb` behind transparency where the target has none; default white |
| `--frame` | `frame` | only this frame of an animation or picture of an icon, from 1. By default a PNG or GIF gets the whole animation, and other formats the picture that programs for still pictures show, with a warning if there are more |
| `--srgb` | `srgb` | make the colours sRGB's, for programs that know no profiles; by default only where the target holds no profile |
| `--strip` | `strip` | leave out EXIF and XMP (place, camera); the colour profile stays |
| `--force` | `force` | replace an existing output |
| `--allow-damaged` | `allow_damaged` | convert as much of a damaged file as can be read |
| `--strict` | `strict` | any loss (§5) is an error |
| `--dry-run` | `dry_run` | read and convert everything, write nothing |
| `--max-pixels` | `max_pixels` | raise or lower the size limit |
| `--jobs` | `jobs_at_once`, beside `jobs` | files converted at once; default the number of processors |
| `--json` | | report as JSON |

An option the target format has no use for (`-q` with PNG) is an error, never ignored. One table in the
code describes each option; arguments, JSON keys, `--help` and `--schema` all come from it, so
they cannot disagree (Eliminate).

## 3. JSON

### When it is on

The decision is made before anything is parsed, from two facts: the arguments, and whether standard input is
a terminal.

| Arguments | Standard input | What happens |
|---|---|---|
| `--help`, `--version` | anything | plain text, as asked |
| no input named | not a terminal | **JSON mode**: the request is read from standard input |
| no input named | a terminal | a line that names `--help`, exit 2 |
| inputs named | anything | the arguments are the request; standard input is not read unless one is `-` |
| `--json` | anything | as the rows above, answer in JSON |
| arguments that do not parse | not a terminal | the error is JSON: when in doubt, JSON |

"Not a terminal" alone cannot mean "JSON was piped": an agent's shell, cron and CI all run programs that
way with nothing piped. So with inputs named, standard input is left alone.
**The one gap:** `echo '{…}' | para-convert a.png -o b.jpg` answers in text, and the JSON is not looked at. Closing
it would mean reading standard input in every run, which hangs wherever a pipe is left open.

### Request

One job, or several with shared defaults:

```json
{"input": "a.png", "output": "a.jpg", "quality": 85}
{"defaults": {"to": "jpeg", "strip": true}, "jobs": [{"input": "a.png"}, {"input": "b.png", "quality": 70}]}
```

Strict: an unknown key, a repeated key, a wrong type, or anything after the document refuses the whole
request before a file is touched, and says where. `output` may not be `-` here: standard output belongs to
the answer.

### Answer

Always exactly one JSON object and a newline on standard output, and always this shape:

```json
{"ok": false,
 "error": null,
 "results": [
  {"ok": true, "input": "a.png", "output": "a.jpg", "from": "png", "to": "jpeg", "width": 800, "height": 600,
   "frames": 1, "bytes_in": 90211, "bytes_out": 40127, "warnings": [{"code": "alpha_flattened", "message": "…"}], "error": null},
  {"ok": false, "input": "b.png", "output": "b.jpg", "warnings": [], "error": {"code": "output_exists", "message": "…"}}
 ]}
```

`{not json` gives `{"ok":false,"error":{"code":"invalid_json","message":"…","line":1,"column":2},"results":[]}`.
Programs branch on `code`, which never changes once released; `message` is for people (ER-8). Results keep the order of
the jobs. A file name that is not UTF-8 cannot be written in JSON exactly: it is written with replacements
and `"input_lossy": true`.

### Why the answer stays valid

- The answer is built whole, then written once. Nothing else can write to standard output: `print_stdout` is
  denied.
- **Each file is converted in a confined child process** (§4), this same program started again. A panic, an abort when memory
  runs out, or the kernel killing it takes the child; the parent reports `converter_crashed` for that file and
  goes on with the rest. In one process, a failed allocation in Rust aborts and leaves half an answer or none.
- What remains: the parent itself being killed, or standard output being a broken pipe or a full disk. Nobody can answer then,
  and the exit status is not 0. (Started with standard output *closed*, which no shell does unasked, a Rust program writes to
  `/dev/null` and cannot tell.)

Exit status, in both modes: **0** all converted, **1** at least one failed, **2** the request was wrong and
nothing was touched.

## 4. Files and the child process

The parent opens files and never looks inside them. The child looks inside and can open nothing:

- Its standard input is the file to read, its standard output the temporary file to write, its standard error a socket for
  its report. The parent opens all three, so the child needs no path and no right to open one.
- A drawing names fonts, and the child asks for each on that socket. The parent looks through the fonts that are installed, when the
  first is wanted, reading the few tables of each that name and describe it, and sends the file of the one that is nearest as CSS has
  it. A child that a hostile file took over could so read fonts, of 512 MB together at most, and nothing else.
- Before it reads a byte it limits its own memory, processor time, output size and how long it may last (an hour), and turns on a
  system-call filter: read from 0, write to 1 and 2, both on the socket, memory of no file, and exit. Limits that were lower already stay. It ends with the
  parent. Any other call kills it. If that cannot be turned on, it ends with
  `not_confined`, and nothing is converted.
- So code run by a hostile file, were a decoder to allow that, could write a bad picture or a false report, and no more. The
  parent parses the report as untrusted, with limits.

Files:


- An existing output is refused without `--force`. Two jobs with one output are refused before any work, under whatever two names, and so
  is an output that is another job's input.
- `--force` replaces regular files only, and keeps their permissions (not their owner). Where the output is a link, what it leads to is
  replaced.
- Killed from outside, or by Ctrl-C, it leaves a `.para-convert-….tmp` beside the output, which may be deleted.
- Output goes to a temporary file beside its place, `sync_all`, then into place: `rename` with `--force`, and
  otherwise `renameat2` with `RENAME_NOREPLACE`, which fails if the name exists, so there is no moment between looking and
  writing. Where a file system lacks that, as NFS does, `hard_link` does the same. Where it lacks both, the output is created empty with
  `create_new` and then replaced: only there, a kill in that moment leaves an empty file.
- Converting a file onto itself works with `--force`, by the same route.
- Only regular files are read by name; a FIFO or device is refused, since opening one can hang.
- Every system call from the first that touches a file is made to fail once in tests, and the program is killed at each (TS-25,
  `tests/faults.rs`); then the same with the child alone. Left out are calls for memory, locks and signals, and `execve`. Within the filter an
  injected error is a kill, so that there reading and writing fail for real: an unreadable file, and one that may not grow.

## 5. What is lost is said

| What the target cannot hold | Default | `--strict` |
|---|---|---|
| transparency (only if a pixel really is transparent) | put on `background`, warn | error |
| more than 8 bits (but 16 go from PNG and TIFF into PNG, PNM and PAM), brighter than white | reduced, warn | error |
| more colours than a GIF has | reduced, warn | error |
| a colour profile | colours made sRGB's; what sRGB does not reach becomes the nearest it has, warn | error |
| a colour profile that cannot be read | dropped, warn | error |
| EXIF or XMP | dropped, warn | error |
| CMYK without a profile that can be read | approximate RGB, warn | error |
| frames of an animation, where the target is neither PNG nor GIF; other pictures of an icon, pages of a TIFF | the one that programs for still pictures show, warn; `--frame` says which is meant, and is silent | error |
| a picture that an animated PNG has beside its animation, for programs that show none | left out, warn | error |
| pictures shown for less time than a GIF has, or for longer than the target can say | some left out, or shown for less, warn | error |
| EXIF or XMP that is there and cannot be read yet: PSD, XCF, raw, GIF | not in the output, warn | error |
| a font that a drawing names and that is not installed, or not in the italic, bold or width asked for | another is used, warn | error |
| what a decoder does not support | left out, warn | error |
| **rest of a damaged file** | **error that names `--allow-damaged`**, with which it is a warning | error |

Mostly the picture shown by default is the first. An icon gives its largest, and an animated PNG or HEIC may have a picture of its own for
this, so there `--frame 1` can be another.

**Animations** (GIF, and animated PNG, WebP, AVIF, HEIC and JPEG XL) stay animations in a GIF and in a PNG, with every picture, for how long each is
shown, and how often all are. `"frames"` in the answer says how many pictures the output has.

- A program that does not know animated PNGs shows the first picture of one.
- A GIF counts in hundredths of a second, and programs show what is there for less than two of them for ten. So the times are rounded, and what is
  rounded is made good by the next picture: a long film is never more than two hundredths early or late. Where pictures come faster than 50 a
  second some are left out, as it would play too slowly otherwise. The last one is never left out. A picture that comes again unchanged is
  shown longer instead.
- A time of a hundredth or less is kept as it is. Programs take it for "as you like" in every format. So a film of 100 pictures a second or more
  is as slow in a GIF as browsers show it anyway.
- The decoders of AVIF, HEIC and JPEG XL round each time to a thousandth of a second. For AVIF and HEIC the exact ones are read from the file's own
  table; where pictures are stored in another order than they are shown in, and their times differ, some stay rounded. A JPEG XL that counts in
  something else than thousandths or hundredths plays too fast or slow, by 2% at 60 pictures a second and 4% at 120, until its decoder tells more.
- A GIF whose first picture is clear at its edges, and opaque within, is shown by FFmpeg and Pillow with a colour at the edges. By the
  specification they are clear; the writer, in paranoid-codecs, could say it so that these see it too.
- Each picture is written as the smallest rectangle that changed. A PNG gets a palette if 256 colours are enough for all its pictures, and
  alpha only if one needs it: that is found out on the way, and then it is begun again.
- Sixteen bits become eight, with a warning.
- All pictures of a file together may have 50 times as many pixels as one may: 10,000,000,000 unless `--max-pixels` says otherwise. What goes
  beyond is an error, or with `--allow-damaged` the end of the animation.
- One that is cut short is damaged, as a picture is, and so is a file that should have an animation by what it says of itself, and of which none can
  be read. A GIF that only lacks its last byte gets a warning: it may have been cut between two pictures, and some programs forget the byte.
- An AVIF or HEIC may have a still picture beside its film. Nothing tells whether that is another than the first of the film, so nothing is
  said of it.
- One whose pictures are of several sizes is taken for a still picture, with a warning.

A file of which nothing can be read is `corrupt`, and `--allow-damaged` does not help it.

A damaged file is the exception, since what is missing cannot be got by asking again with another option.

That a JPEG is not the original to the last bit is not warned of: whoever asks for one knows.

Kept wherever the target can: profile, EXIF, XMP, density. EXIF orientation is applied to the pixels, and the
copied tag set to 1, so no viewer turns the picture twice. **EXIF is kept by default, place included**
(owner, 2027-01-01); `--strip` removes it.

**Colours.** PNG and JPEG carry a profile, so there the numbers stay as they are, and the profile goes along. Where it cannot go (GIF, PNM, PAM;
PNG's own words for colours into a JPEG), and everywhere with `--srgb`, the colours are made sRGB's:

- ICC profiles of versions 2 and 4, for grey, RGB and CMYK: those with curves and a matrix, and those with tables. Of a table that one is used
  that says how things are to look, and the darkest black of any profile becomes sRGB's, as in most programs.
- PNG's `cICP`, and its gamma and primaries. The curve of television is shown as sRGB's, as paranoid-codecs has it. Primaries without a gamma
  are believed, which browsers do not. Light brighter than white (PQ, HLG) is not read.
- Where a file has several words for its colours, the strongest that can be used counts, by PNG's order: `cICP`, a profile, `sRGB`, gamma and
  primaries. Last comes EXIF, as cameras mark Adobe RGB there alone, by the sign `R03`. A PNG keeps every word that can be used, for programs that know only some;
  a JPEG gets the one that counted, and where that is no profile, the colours are made sRGB's.
- Whatever a file says, in whatever contradiction: its colours are the same at once, by a PNG and by a JPEG. A test holds 200 combinations to it.
- The decoders of AVIF, HEIC and JPEG XL make the colours sRGB's by themselves where there is no profile, and nothing is done again.
- **Inks** become colours always, as no format written here has them: by their profile, or else by a rule of thumb, with a warning.
- A picture that is sRGB by its profile, but for rounding, keeps every sample. Then EXIF's own word for colours is set to sRGB too.
- Little CMS is the judge: some 50 profiles of displays, cameras and printing were compared by hand (2027-01-02), 40,000 pixels each,
  and none was off by more than one level of 255. Its answers for seventeen are in the tests.
- Mainsheet's colour code was not taken: it has no tables, so no print profiles, and 8 bits only.

Not done: inks in PSD and JPEG XL, whose decoders make colours of them by themselves; a `--background` that stays in the colours of a profile
that goes along; 16-bit samples that go into an 8-bit format are cut to 8 before the colours are made.

## 6. Left out, on purpose

- **Resizing.** Likely the next thing wanted, but it needs a resampler written from scratch, and its own
  decisions (gamma, filters). After the first release.
  Until then an SVG is drawn at the size it names itself.
- **Options for sound and film.** Those need encoders *and* writers of MP4 or Matroska, and none is begun. The
  format table is by family (picture, sound, film), so adding one does not change the JSON; nothing else is built
  ahead.
- **Reporting on a file without converting it.** A utility of its own (`para-info`), if wanted.

## 7. Structure

```
crates/json      JSON reader and writer. Bytes in, values out; depth, size and count limited before spending
crates/color     colour profiles, and their colours in sRGB
crates/confine   what the child gives up before it reads: limits and the system-call filter
crates/convert   para-convert: options, requests, formats, losses, the two processes
```

- The appendix's no-panic lints hold for the whole workspace, and `json` carries the block itself as well. `unsafe` is forbidden
  everywhere but in `confine`, which also has the one rename that the standard library lacks, and calls a few functions of the C library that Rust programs are linked with anyway.
- **Dependencies linked in: paranoid-codecs, at one full commit, and nothing else.** No serde, no clap. Tests
  only: `proptest`, as in the whole family.
- What every CLI utility will share (the option table, answers, safe writing of files) stays in `convert` until a second
  utility shows what is really common.
- HEIC is always built in: releases are to have it, and a build without it would be one more to check. HEVC is under
  patents, which is for whoever distributes to weigh.
- Gate: the standard's `starters/rust`, in Docker, with plants, panic sites and test floors, run by GitHub on
  `main`, on sessions' branches, and every day. Fuzzed with every push, and longer every day: JSON, requests and arguments, font files, colour profiles, what the
  two processes say to each other, and the whole conversion, whose output has to be read again at the same size.
- The promises above are tested as properties, from outside, on the built program: any bytes at all on standard
  input give one valid JSON object, judged by a JSON parser that is not ours (Python's, in the test image); and
  a child that aborts or is killed is told of.

## 8. Installing

```sh
curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/paranoid-utils/main/install.sh | bash
```

Quoin's pattern: everything in `main()`, called on the last line; releases named by a 12-digit commit hash;
`SHA256SUMS`; only file names the script knows; each program must run and name its build before anything is
replaced; written beside, then renamed. Two differences:

- **One installer for the whole collection.** All utilities by default, `PARA_ONLY="para-convert …"` for some;
  `PARA_VERSION` and `PARA_PREFIX` as in Quoin.
- **No check for an Ubuntu version.** Programs are linked statically, as `quoin-serve` already is, so they run on
  any recent x86_64 Linux. The C library in them is musl, whose licence asks only for a notice; measured beside glibc it was at most 7%
  slower. (GUI utilities may need to differ; decided with the first one.)

## 9. Order of work

1. **Ground.** Done: workspace, gate, CI, `json`, `confine`.
2. **Everything but encoding.** Done but for what is listed below. PNM and PAM are written, a few words and the samples as
   they are, so that the whole way can be used and tested.
3. **Encoding and first release.** Done: PNG, JPEG, GIF; installer; GitHub releases each commit on `main` that passed every check.
4. **Accuracy.** Samples of 16 bits are kept from PNG and TIFF. Colours are made sRGB's by their profiles. To do: the finer samples of AVIF, HEIC and JPEG XL.
5. **Animations.** Done: into GIF and PNG. To do: 16 bits of an animated PNG.
6. **Resizing.**

Still missing from step 2:

- **EXIF and XMP of PSD, XCF and raw, and XMP of GIF** cannot be read yet. A warning says so where there seem to be any.
- **A panic in the child** is caught and told of by the code, and no test makes one.
- **`font-family="inherit"`** is taken for a font of that name by paranoid-svg, so the usual font is used, with a warning.
- **Slanting or thickening a font** that has no italic or bold, as browsers do. It is warned of.
- **Fontconfig's settings** are not read: which fonts stand for `serif` and the like is a list in `fonts.rs`.
- **Threads for one large picture.** Several files are converted at once, one by one processor each.

## 10. Decided by the owner (2027-01-01)

1. EXIF is kept by default, place included.
2. An animation into a still format (one that holds no animations) takes the first frame, with a warning; `--frame 1` avoids the warning. (§5 says where the picture
   shown by default is not the first.)
3. Releases are built and published by GitHub Actions.
4. HEIC is on in release builds.
5. The goals at the top, and their order.
