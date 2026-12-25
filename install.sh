#!/usr/bin/env sh
# Bootstrap for rs-suite: installs `rsvm`, then lets it install the tools.
#
#   curl -fsSL https://raw.githubusercontent.com/awaiden/rs-suite/main/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- rsdu rstop    # arguments go to `rsvm install`
#
# INSTALL_DIR  where rsvm and the tool links go (default: ~/.local/bin)
set -eu

REPO="awaiden/rs-suite"

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --proto '=https' --proto-redir '=https' "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    fail "neither curl nor wget is installed"
  fi
}

# Everything runs from a function so that a truncated download executes nothing.
main() {
  dir="${INSTALL_DIR:-$HOME/.local/bin}"
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64 | Linux-amd64) target="x86_64-unknown-linux-musl" ;;
    Linux-aarch64 | Linux-arm64) target="aarch64-unknown-linux-gnu" ;;
    Darwin-arm64) target="aarch64-apple-darwin" ;;
    *) fail "no prebuilt rsvm for $(uname -s) $(uname -m); use: cargo install --git https://github.com/$REPO rsvm" ;;
  esac

  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  # Releases are listed newest first; prerelease tags do not match.
  fetch "https://api.github.com/repos/$REPO/releases?per_page=100" "$tmp/releases.json"
  url="$(
    tr ',' '\n' <"$tmp/releases.json" \
      | sed -n "s|.*\"browser_download_url\": *\"\\([^\"]*/rsvm-[^\"/]*-$target\\.tar\\.gz\\)\".*|\\1|p" \
      | grep -E '/download/(rsvm-)?v[0-9]+\.[0-9]+\.[0-9]+/' \
      | head -n 1 || true
  )"
  [ -n "$url" ] || fail "no rsvm release found for $target"
  archive="${url##*/}"
  name="${archive%.tar.gz}"

  printf 'Downloading %s...\n' "$name"
  fetch "$url" "$tmp/$archive"
  fetch "$url.sha256" "$tmp/$archive.sha256"
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c "$archive.sha256")
  elif command -v shasum >/dev/null 2>&1; then
    (cd "$tmp" && shasum -a 256 -c "$archive.sha256")
  else
    fail "neither sha256sum nor shasum is installed"
  fi

  tar -C "$tmp" -xzf "$tmp/$archive" "$name/rsvm"
  mkdir -p "$dir"
  install -m 755 "$tmp/$name/rsvm" "$dir/rsvm"
  printf 'Installed %s/rsvm\n' "$dir"
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) printf 'Note: add it to your PATH: export PATH="%s:$PATH"\n' "$dir" ;;
  esac

  rm -rf "$tmp"
  "$dir/rsvm" install "$@"
}

main "$@"
