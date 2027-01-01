# Dependencies

The rule is to build from scratch. A package from outside the paranoid family is a review finding until it is
justified here (TC-7).

## In the programs

From outside the paranoid family: none.

From [paranoid-codecs](https://github.com/odclcslkrpb5k/paranoid-codecs), the same owner's, at one commit, for `para-convert`:
`paranoid-avif`, `paranoid-bmp`, `paranoid-dds`, `paranoid-exr`, `paranoid-font`, `paranoid-gif`, `paranoid-hdr`, `paranoid-heic`, `paranoid-ico`, `paranoid-inflate`, `paranoid-jpeg`, `paranoid-jxl`, `paranoid-pixels`, `paranoid-png`, `paranoid-pnm`, `paranoid-psd`, `paranoid-qoi`, `paranoid-raw`, `paranoid-svg`, `paranoid-tga`, `paranoid-tiff`, `paranoid-togif`, `paranoid-tojpeg`, `paranoid-topng`, `paranoid-webp`, `paranoid-xcf`.
They have no dependencies, no `unsafe` and no panics that their gate does not list. HEIC is always built in: this program's only
user decided that releases have it (2027-01-01), and a second build without it would be one more thing to check.

## In tests only

| Crate | Version | Used by | Why | Instead |
| --- | --- | --- | --- | --- |
| `proptest` | =1.12.0 | every parser's tests | Property tests (TS-16): makes random input and cuts a failing one down to the smallest. The same pin and features as in the whole paranoid family. Never linked into a program. | A generator of our own has no shrinking, so its failures are hard to read |
| `libfuzzer-sys` | =0.4.13 | `fuzz/`, a workspace of its own | The binding of `cargo-fuzz`, which the whole family uses (TS-16). It builds libFuzzer, C++ under the NCSA licence, and brings `cc` and `arbitrary`. Never linked into a program. | honggfuzz, AFL: no reason to differ from the family |

`strace` 6.17 (LGPL-2.1-or-later), in the build image, makes one system call after another fail while files are written (TS-25). To do that ourselves
would take `ptrace`, and so `unsafe` code, to test code that has none. It is not shipped.

Python's `json` module, in the build image, judges our JSON: a second reading of the format that shares no code and no
author with ours. It is not shipped.
