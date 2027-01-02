# paranoid-utils

Small utilities for Linux, for people and for AI agents, in safe Rust. They are held to the
[Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and built from scratch, or on
the paranoid family: [what comes from elsewhere](docs/dependencies.md) is listed, each with its reason.

In this order, they aim to be **bulletproof** (a corrupt or malicious file is handled cleanly), **accurate**, and **fast**.

## The utilities

| Name | What it does | State |
| --- | --- | --- |
| `para-calc` | a calculator in a window: type a formula, and the history keeps it with its answer. Exact where it can be, and right in every digit shown: [plan](docs/para-calc.md) | works |
| `para-convert` | converts media files from one format to another, from arguments or a JSON request | reads 20 kinds of pictures; writes PNG, JPEG, GIF, PNM and PAM, animations too where the format has them: [plan](docs/para-convert.md) |

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/paranoid-utils/main/install.sh | bash
```

This installs the latest release into `~/.local/bin`, without root, and para-calc into the desktop's menu. Run it again to update. The programs need nothing but Linux on
x86_64: everything else is in them. The installer takes these, set as environment variables before `bash`, as in
`curl … | PARA_ONLY=para-convert bash`:

| Variable | Effect |
| --- | --- |
| `PARA_ONLY="<names>"` | Install these utilities instead of all. |
| `PARA_VERSION=<hash>` | Install that [release](https://github.com/odclcslkrpb5k/paranoid-utils/releases) instead of the latest. |
| `PARA_PREFIX=<dir>` | Install under `<dir>` instead of `~/.local`. |

To uninstall, run `rm ~/.local/bin/para-{calc,convert} ~/.local/share/applications/para-calc.desktop`. The calculator's history is in
`~/.local/state/para-calc`.

## Use

### para-calc

Type a formula, and its answer shows below. Enter puts both into the history, where a double click copies either back into the line, a
right click has more, and Up and Down go through earlier formulas. It is there again the next time.

```
0.1 + 0.2             0.3           fractions are exact
sqrt(2)               ≈ 1.4142135623730950488
200 + 10%             220
sin(30)               0.5           angles are degrees; sin(pi/6 rad)
7 mod 3               1
ans * 2               2             the last answer, with nothing rounded off
1/2pi                               refused: write 1/(2*pi) or (1/2)*pi
```

### para-convert

```sh
para-convert photo.heic -o photo.jpg           # the format comes from the name
para-convert *.webp -t png -o out/             # many files, into a folder
echo '{"input":"a.psd","output":"a.png"}' | para-convert
```

With no file named, it reads a request in JSON from standard input, and then it always answers with one JSON object, whatever it
was sent. `--json` gives the same answer for arguments. `--help` lists the options, `--schema` describes a request, and
`--formats --json` lists formats and the codes of warnings and errors. The exit status is 0 if all were converted, 1 if some were
not, and 2 if the request was wrong and nothing was touched.

Each file is read by a process of its own that can only read that file, write its output and say how it went.

## The crates

| Crate | What it is |
| --- | --- |
| [`para-calc`](crates/calc) | the calculator: its language, its history and its window |
| [`para-number`](crates/number) | numbers without rounding errors: fractions, and bounds that are drawn closer until every digit shown is right. Judged by Python's |
| [`para-confine`](crates/confine) | what a process gives up before it reads a file: limits, and a system-call filter of its own. The one crate with `unsafe`, to call the C library |
| [`para-json`](crates/json) | JSON, read strictly and within limits, and written so that it is always valid. Judged by Python's reader |

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check          # every check
docker compose run --build --rm prove-checks   # plants a bug for each check, and sees it caught
docker compose run --build --rm fuzz 60        # fuzzes what reads what strangers send, for so many seconds
docker compose run --build --rm supply-chain   # known vulnerabilities, from the network
```

Every commit on `main` becomes a release once GitHub has run all of these on it (`.github/workflows/check.yml`).

If your user is not number 1000, set `HOST_UID` and `HOST_GID` as `compose.yaml` shows. What is imported, and why:
[docs/dependencies.md](docs/dependencies.md).

## Licence

[MIT](LICENSE).
