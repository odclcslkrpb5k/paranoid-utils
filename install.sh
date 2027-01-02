#!/usr/bin/env bash
# Installs paranoid-utils into ~/.local (no root needed), or updates them:
#
#   curl -fsSL https://raw.githubusercontent.com/odclcslkrpb5k/paranoid-utils/main/install.sh | bash
#
# Environment (all optional, set before `bash`):
#   PARA_ONLY="para-convert ..."   install these utilities instead of all
#   PARA_VERSION=<hash>            install that release instead of the latest
#   PARA_PREFIX=<dir>              install under <dir> instead of ~/.local
#   PARA_FROM=<dir>                install files from <dir> instead of downloading
#
# Everything is inside main(), called on the last line: if the download of this script is cut short, bash
# has nothing complete to run.
set -euo pipefail

main() {
  local repo=odclcslkrpb5k/paranoid-utils
  local prefix=${PARA_PREFIX:-$HOME/.local} version=${PARA_VERSION:-} only=${PARA_ONLY:-}

  say() { printf '%s\n' "$*" >&2; }
  die() { say "paranoid-utils install: $*"; exit 1; }

  [[ $prefix == /* ]] || die "PARA_PREFIX must be an absolute path: $prefix"
  [[ -z $version || $version =~ ^[0-9a-f]{12}$ ]] \
    || die "PARA_VERSION must be a 12-character build hash, got: $version"
  [[ $(uname -s) == Linux && $(uname -m) == x86_64 ]] \
    || die "the programs are for Linux on x86_64 only (this is $(uname -s) on $(uname -m))"
  command -v sha256sum >/dev/null || die "sha256sum is required"

  # Not local: they are looked at as the script ends, when main's own variables are gone.
  downloads='' made=()
  # shellcheck disable=SC2317,SC2329 # called by the trap
  tidy() {
    [[ -z $downloads ]] || rm -rf -- "$downloads"
    ((${#made[@]} == 0)) || rm -f -- "${made[@]}"
  }
  trap tidy EXIT

  local src base=""
  if [[ -n ${PARA_FROM:-} ]]; then
    src=$PARA_FROM
  else
    command -v curl >/dev/null || die "curl is required"
    if [[ -n $version ]]; then
      base=https://github.com/$repo/releases/download/$version
    else
      base=https://github.com/$repo/releases/latest/download
    fi
    src=$(mktemp -d)
    downloads=$src
    fetch() {
      curl -fsSL --proto '=https' --tlsv1.2 -o "$src/$1" "$base/$1" || die "download failed: $base/$1"
    }
    fetch SHA256SUMS
  fi

  # Each release says itself what it consists of, as they differ. Only files that this script knows, so that
  # a list can't name a place of its own choice.
  [[ -f $src/SHA256SUMS ]] || die "missing files in $src"
  local line name listed=" " programs=()
  while IFS= read -r line; do
    [[ $line =~ ^[0-9a-f]{64}\ [\ *]([A-Za-z0-9._-]+)$ ]] || die "the release's list is damaged"
    name=${BASH_REMATCH[1]}
    [[ $listed != *" $name "* ]] || die "the release lists $name twice"
    listed+="$name "
    case $name in
      para-calc | para-convert) programs+=("$name") ;;
      para-calc.desktop.in) ;;
      third-party-licences.txt) ;;
      *) die "this installer doesn't know what to do with $name" ;;
    esac
  done < "$src/SHA256SUMS"

  if [[ -n $only ]]; then
    programs=()
    local wanted=()
    read -ra wanted <<<"${only//$'\n'/ }"
    for name in "${wanted[@]}"; do
      [[ $listed == *" $name "* && $name == para-* && $name != *.* ]] || die "the release has no utility called $name"
      [[ " ${programs[*]:-} " == *" $name "* ]] || programs+=("$name")
    done
  fi
  ((${#programs[@]} > 0)) || die "the release has no utilities"

  # Catches corrupted or truncated downloads. (The sums come from the same release, so this is not a defence
  # against a compromised GitHub account.)
  local got said build=""
  local wanted_files=("${programs[@]}")
  for name in "${programs[@]}"; do
    [[ $listed != *" $name.desktop.in "* ]] || wanted_files+=("$name.desktop.in")
  done
  for name in "${wanted_files[@]}"; do
    [[ -z $base ]] || fetch "$name"
    (cd "$src" && grep -E "^[0-9a-f]{64} [ *]${name//./[.]}\$" SHA256SUMS | sha256sum --quiet --strict -c -) \
      || die "checksum mismatch: $name (if a release came out just now, try again)"
  done

  # Puts a program into the desktop's menu. Without it the program still runs, so nothing here ends the script.
  launcher() {
    local entries=$prefix/share/applications new
    # What these mean in such an entry, and in sed, is not what they are in a path.
    if [[ ! $bindir/$1 =~ ^[A-Za-z0-9/._+-]+$ ]]; then
      say "$1 is not in the desktop's menu: its path has characters that an entry there can't hold"
      return 0
    fi
    if mkdir -p "$entries" && new=$(mktemp "$entries/.$1.XXXXXX") && made+=("$new") \
      && sed "s|@BIN@|$bindir/$1|g" "$src/$1.desktop.in" > "$new" && chmod 644 "$new" \
      && mv -fT -- "$new" "$entries/$1.desktop"; then
      say "  $entries/$1.desktop"
    else
      say "$1 is not in the desktop's menu: $entries can't be written"
    fi
  }

  # All of it is written beside its place first and has to run there, and is only then renamed: a full disk
  # or a wrong file leaves what was there, and running programs keep the old files.
  local bindir=$prefix/bin place places=()
  mkdir -p "$bindir"
  for name in "${programs[@]}"; do
    # Renaming into a folder would put it inside.
    [[ ! -d $bindir/$name ]] || die "$bindir/$name is a folder"
    place=$(mktemp "$bindir/.$name.XXXXXX")
    made+=("$place")
    places+=("$place")
    cp "$src/$name" "$place"
    chmod 755 "$place"
    said=$("$place" --version) || die "$name doesn't run here"
    got=${said#"$name "}
    [[ $said == "$name "* && ${build:-$got} == "$got" ]] || die "$name is of another build: $said"
    build=$got
  done
  [[ -z $version || $version == "$build" ]] || die "asked for $version and got $build"
  local i
  for ((i = 0; i < ${#programs[@]}; i += 1)); do
    mv -f -- "${places[i]}" "$bindir/${programs[i]}"
  done

  say "installed paranoid-utils $build"
  for name in "${programs[@]}"; do say "  $bindir/$name"; done
  for name in "${programs[@]}"; do
    [[ $listed != *" $name.desktop.in "* ]] || launcher "$name"
  done
  case ":$PATH:" in
    *":$bindir:"*) ;;
    *) say "$bindir is not in your PATH: add it, or call the programs by their full names" ;;
  esac
}

main "$@"
