# paranoid-utils

Small Linux utilities, CLI and GUI, in Rust, named `para-<function>`.

Read `claude-notes/INDEX.md` at the start of every session and follow it. Durable context goes in
`claude-notes/` (gitignored), one topic per file, indexed in `INDEX.md`. If the folder is missing (a
fresh clone or a new cloud machine), restore it from this project's shared notes: `agora read paranoid-utils`.

Plans are in `docs/`: [para-convert](docs/para-convert.md), [para-calc](docs/para-calc.md).

## House standard (RP-6)

[Paranoid](https://github.com/odclcslkrpb5k/paranoid-typescript), core plus the Rust appendix. Last read
at `dfc7fb194f228b44b0803eebe7ae02eff48c19c4` (2027-01-01: README, Rust appendix, chapter 08, every rule's heading, and most of
chapters 04 to 07 and 10; the rest is still to be read). Send it proposals, never edit it.

Everything is built from scratch or on the paranoid family. Any other import is a review finding until
`docs/dependencies.md` justifies it (TC-7).

Deviations:
- **RP-3:** notes are a gitignored folder of several files, by the owner's decision.
- **RP-8** (proposed): `main` has no branch protection or rulesets on GitHub, so none are recorded. A gate that passed locally is asked for by
  the pre-push hook, and CI runs after the push.
- **RP-7:** a Cargo workspace under `crates/`, as in the family's other Rust projects.

This repository is public: no names of private projects or of the owner's machines, in files or commits.
