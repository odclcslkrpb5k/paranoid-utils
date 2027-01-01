# para-convert: plan

Status: **draft for the owner's review, 2027-01-01.** No code exists yet.

Converts media files from one format to another, from a command line or from a JSON request. Pictures
first; sound and film when [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs) can write them.

## 1. What it stands on

- **Reading is there.** At `9ce692f` paranoid-codecs decodes some 20 picture formats, each with limits on
  size and work.
- **Writing is not on its `main` yet.** That commit has no encoder. Its notes say PNG, JPEG and GIF encoders
  are written and wait for its gate. Their API is unseen, so what this plan says of encoder options is
  provisional.
- **Most decoders return 8 bits a sample.** PNG keeps the high byte of 16, TIFF and PNM round. So a 16-bit
  PNG converted to PNG loses depth, whatever the encoder can do. AVIF, HEIC, JPEG XL, EXR, HDR and DDS also
  offer `Light`, which holds more.
- **Nothing in the family manages colour or resamples to any size.** §6 says what follows from that.

## 2. Use

```sh
para-convert photo.heic -o photo.jpg              # the format comes from the name
para-convert photo.heic -t jpeg                   # writes photo.jpg beside it
para-convert *.png -t jpeg -q 85 -o out/          # many files, into a folder
curl -s "$url" | para-convert - -t png -o - > a.png
para-convert photo.heic -o photo.jpg --json       # the same work, reported as JSON
echo '{"input":"a.png","output":"a.jpg","quality":85}' | para-convert
para-convert --formats --json                     # what can be read and written, and each option
para-convert --schema                             # JSON Schema of request and answer
```

| Option | JSON key | Meaning |
|---|---|---|
| `INPUT...`, `-` | `input` | files; `-` is media on standard input |
| `-o`, `--output` | `output` | a file, a folder (exists, or ends in `/`), or `-` |
| `-t`, `--to` | `to` | format to write; default from the output's extension |
| `--from` | `from` | format to read; default from content. TGA has no signature: extension or this |
| `-q`, `--quality` | `quality` | 1 to 100, for formats that have it |
| `--background` | `background` | `#rrggbb` behind transparency where the target has none; default white |
| `--frame` | `frame` | which frame of an animation or picture of an icon, from 1 |
| `--strip` | `strip` | leave out EXIF and XMP (place, camera); the colour profile stays |
| `--force` | `force` | replace an existing output |
| `--allow-damaged` | `allow_damaged` | convert as much of a damaged file as can be read |
| `--strict` | `strict` | any loss (§5) is an error |
| `--dry-run` | `dry_run` | check everything, write nothing |
| `--max-pixels` | `max_pixels` | raise or lower the size limit |
| `--jobs` | `jobs_at_once` | files converted at once; default the number of processors |
| `--json` | | report as JSON |

An option the target format has no use for (`-q` with PNG) is an error, never ignored. One table in the
code describes each option; arguments, JSON keys, `--help`, `--formats` and `--schema` all come from it, so
they cannot disagree (Eliminate).

## 3. JSON

### When it is on

The decision is made before anything is parsed, from two facts: the arguments, and whether standard input is
a terminal.

| Arguments | Standard input | What happens |
|---|---|---|
| `--help`, `--version` | anything | plain text, as asked |
| no input named | not a terminal | **JSON mode**: the request is read from standard input |
| no input named | a terminal | short usage, exit 2 |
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
   "bytes_in": 90211, "bytes_out": 40127, "warnings": [{"code": "alpha_flattened", "message": "…"}], "error": null},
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
- **Each file is converted in a child process**, this same program started again. A panic, an abort when memory
  runs out, or the kernel killing it takes the child; the parent reports `converter_crashed` for that file and
  goes on with the rest. In one process, a failed allocation in Rust aborts and leaves half an answer or none.
- What remains: the parent itself being killed, or standard output being closed. Nobody can answer then, and
  the exit status is not 0.

Exit status, in both modes: **0** all converted, **1** at least one failed, **2** the request was wrong and
nothing was touched.

## 4. Files

- An existing output is refused without `--force`. Two jobs with one output are refused before any work.
- Output goes to a temporary file beside its place, `sync_all`, then into place: `rename` with `--force`, and
  otherwise `hard_link`, which fails if the name exists (tried: `AlreadyExists`), so there is no moment between
  looking and writing. Where a file system has no hard links, the output is created with `create_new` and removed on failure.
- Converting a file onto itself works with `--force`, by the same route.
- Only regular files are read by name; a FIFO or device is refused, since opening one can hang.
- Every system call of the write path is made to fail once in tests (TS-25).

## 5. What is lost is said

| What the target cannot hold | Default | `--strict` |
|---|---|---|
| transparency (only if a pixel really is transparent) | put on `background`, warn | error |
| more than 8 bits, brighter than white | reduced, warn | error |
| more colours than a GIF has | reduced, warn | error |
| a colour profile, EXIF or XMP | dropped, warn | error |
| CMYK | approximate RGB, warn | error |
| **frames of an animation, other pictures of an icon** | **error that names `--frame`** | error |
| **rest of a damaged file** | **error that names `--allow-damaged`** | error |

Losing shades is what such a conversion is. Losing most of the content is a surprise, so it has to be asked for.

Kept wherever the target can: profile, EXIF, XMP, density. EXIF orientation is applied to the pixels, and the
copied tag set to 1, so no viewer turns the picture twice. **EXIF is kept by default, place included**;
`--strip` removes it.

## 6. Left out, on purpose

- **Resizing.** Likely the next thing wanted, but it needs a resampler written from scratch, and its own
  decisions (gamma, filters). After the first release.
  Until then an SVG is drawn at the size it names itself.
- **Converting between colour profiles.** Needs a colour engine. Until one exists, a profile is carried or
  dropped with a warning. A Display P3 photo made into a GIF will look a little dull.
- **Options for sound and film.** Those need encoders *and* writers of MP4 or Matroska, and none is begun. The
  format table is by family (picture, sound, film), so adding one does not change the JSON; nothing else is built
  ahead.
- **Reporting on a file without converting it.** A utility of its own (`para-info`), if wanted.

## 7. Structure

```
crates/json      JSON reader and writer. Bytes in, values out; depth, size and count limited before spending
crates/cli       what every CLI utility shares: argument table, text or JSON answers, exit codes, safe file writing
crates/convert   para-convert: format registry, job planning, losses, orientation, the child process
```

- `json` and the parts that read files' metadata carry the appendix's no-panic lint block. `unsafe_code = "forbid"`
  everywhere.
- **Dependencies linked in: paranoid-codecs, at one full commit, and nothing else.** No serde, no clap. Tests
  only: `proptest`, as in the whole family.
- HEIC is behind a feature, off in a plain build and on in releases, as in the family's image viewer: HEVC is
  under patents, which is for whoever distributes to weigh.
- Gate: the standard's `starters/rust`, in Docker, with plants, panic sites and test floors, run by GitHub on
  every push. Fuzzed: JSON, the argument parser, the whole conversion.
- The promises above are tested as properties, from outside, on the built program: any bytes at all on standard
  input give one valid JSON object, judged by a JSON parser that is not ours (Python's, in the test image); and
  the same with a child that panics, aborts and is killed.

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
  any recent x86_64 Linux. (GUI utilities may need to differ; decided with the first one.)

## 9. Order of work

1. **Ground.** Workspace, gate, CI, `json` and its fuzzing.
2. **Everything but encoding.** `cli`, every picture format read, planning, losses, child process, file writing,
   `--dry-run`, `--formats`, `--schema`. Tested with a stand-in encoder in the tests.
3. **Encoding and first release.** PNG, JPEG, GIF once they are on paranoid-codecs' `main`. Installer, release.
4. **Animations** (GIF to and from APNG and WebP, as encoders allow), then resizing.

Steps 1 and 2 wait for nobody.

## 10. For the owner to decide

Each has a default, which is what gets built without another word.

1. **EXIF, place included, is kept** unless `--strip`. The other way is safer for pictures put online, and loses
   data silently from archives.
2. **An animation into a still format is an error** that names `--frame`, rather than taking the first frame with a
   warning.
3. **Releases are built and published by GitHub Actions** after the gate passes there. Quoin publishes from a workstation.
   This costs a workflow that may write releases.
4. **HEIC is on in release builds.**
