# paranoid-utils

Small utilities for Linux, for people and for AI agents, in safe Rust. They are held to the
[Paranoid standard](https://github.com/odclcslkrpb5k/paranoid-typescript) and built from scratch: nothing is linked in from
outside the paranoid family.

In this order, they aim to be **bulletproof** (a corrupt or malicious file is handled cleanly), **accurate**, and **fast**.

## The utilities

| Name | What it does | State |
| --- | --- | --- |
| `para-convert` | converts media files from one format to another, from arguments or a JSON request | being built: [plan](docs/para-convert.md) |

There is nothing to install yet.

## The crates

| Crate | What it is |
| --- | --- |
| [`para-confine`](crates/confine) | what a process gives up before it reads a file: limits, and a system-call filter of its own. The one crate with `unsafe`, in four places |
| [`para-json`](crates/json) | JSON, read strictly and within limits, and written so that it is always valid. Judged by Python's reader |

## Development

Only Docker is needed.

```sh
docker compose run --build --rm check          # every check
docker compose run --build --rm prove-checks   # plants a bug for each check, and sees it caught
docker compose run --build --rm supply-chain   # known vulnerabilities, from the network
```

If your user is not number 1000, set `HOST_UID` and `HOST_GID` as `compose.yaml` shows. What is imported, and why:
[docs/dependencies.md](docs/dependencies.md).

## Licence

[MIT](LICENSE).
