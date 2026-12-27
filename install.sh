#!/bin/sh
set -eu

dest="${KILLI_INSTALL_DIR:-$HOME/.local/bin}"
api="https://api.github.com/repos/timwuhaotian/killi/releases/latest"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) binary=killi-arm64 ;;
  Darwin-x86_64) binary=killi-macos-x64 ;;
  Linux-x86_64) binary=killi-linux-x64 ;;
  Linux-aarch64|Linux-arm64) binary=killi-linux-arm64 ;;
  *) echo "killi runs on macOS (arm64, Intel) and Linux (x64, arm64) only" >&2; exit 1 ;;
esac

if ! command -v python3 >/dev/null 2>&1; then
  echo "python3 is required to validate release metadata; not installing" >&2
  exit 1
fi

fetch() {
  curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --retry-all-errors --retry-delay 1 --connect-timeout 10 --max-time 300 "$1" -o "$2"
}

mkdir -p "$dest"
tmp=$(mktemp "$dest/.killi.tmp.XXXXXX")
meta=$(mktemp "$dest/.killi.meta.XXXXXX")
trap 'rm -f "$tmp" "$meta"' EXIT

if [ "${KILLI_RELEASES_URL+x}" = x ]; then
  base="${KILLI_RELEASES_URL%/}"
  fetch "$base/latest.toml" "$meta"
  tag=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$meta")
  case "$tag" in
    [0-9]*.[0-9]*.[0-9]*|v[0-9]*.[0-9]*.[0-9]*) ;;
    *) echo "invalid version in release manifest; not installing" >&2; exit 1 ;;
  esac
  if ! printf '%s\n' "$tag" | grep -Eq '^v?[0-9]+\.[0-9]+\.[0-9]+$'; then
    echo "invalid version in release manifest; not installing" >&2
    exit 1
  fi
  key=sha256
  case "$binary" in
    killi-arm64) key=sha256-arm64 ;;
    killi-macos-x64) key=sha256-macos-x64 ;;
    killi-linux-x64) key=sha256-linux-x64 ;;
    killi-linux-arm64) key=sha256-linux-arm64 ;;
  esac
  digest=$(sed -n "s/^$key = \"\([^\"]*\)\"/\1/p" "$meta")
  if [ "$binary" = killi-arm64 ] && [ -z "$digest" ]; then
    digest=$(sed -n 's/^sha256 = "\([^"]*\)"/\1/p' "$meta")
  fi
  case "$digest" in
    ''|*[!0-9A-Fa-f]*) echo "missing or invalid sha256 in release manifest; not installing" >&2; exit 1 ;;
  esac
  [ "${#digest}" -eq 64 ] || { echo "missing or invalid sha256 in release manifest; not installing" >&2; exit 1; }
  url="$base/$binary"
else
  fetch "$api" "$meta"
  release=$(python3 -c '
import json
import re
import sys

try:
    release = json.load(sys.stdin)
except (ValueError, UnicodeError):
    raise SystemExit("invalid release JSON; not installing")
if not isinstance(release, dict):
    raise SystemExit("invalid release JSON; not installing")
tag = release.get("tag_name")
if not isinstance(tag, str) or not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
    raise SystemExit("invalid release tag; not installing")
assets = release.get("assets")
if not isinstance(assets, list):
    raise SystemExit("invalid release assets; not installing")
matches = [asset for asset in assets if isinstance(asset, dict) and asset.get("name") == sys.argv[1]]
if len(matches) != 1:
    raise SystemExit("release must contain exactly one asset for this platform; not installing")
asset = matches[0]
url = asset.get("browser_download_url")
digest = asset.get("digest")
if not isinstance(url, str) or not url.startswith("https://") or any(c.isspace() or ord(c) < 32 for c in url):
    raise SystemExit("invalid asset download URL; not installing")
if not isinstance(digest, str) or not re.fullmatch(r"sha256:[0-9A-Fa-f]{64}", digest):
    raise SystemExit("missing or invalid asset SHA-256 digest; not installing")
print(tag)
print(url)
print(digest)
' "$binary" < "$meta")
  tag=$(printf '%s\n' "$release" | sed -n '1p')
  url=$(printf '%s\n' "$release" | sed -n '2p')
  digest=$(printf '%s\n' "$release" | sed -n '3p')
  digest=${digest#sha256:}
fi

fetch "$url" "$tmp"
digest=$(printf '%s' "$digest" | tr 'A-F' 'a-f')
if command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
elif command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp" | cut -d' ' -f1)
elif command -v openssl >/dev/null 2>&1; then
  actual=$(openssl dgst -sha256 "$tmp" | sed 's/.*= //')
else
  actual=$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$tmp")
fi
[ -n "$digest" ] && [ "$digest" = "$actual" ] || { echo "checksum mismatch; not installing" >&2; exit 1; }

chmod 755 "$tmp"
version=$("$tmp" --version)
[ "$version" = "killi ${tag#v}" ] || { echo "installed version does not match release tag; not installing" >&2; exit 1; }

mkdir -p "$HOME/.killi"
mv "$tmp" "$dest/killi"
trap - EXIT
rm -f "$meta"
echo "Installed $version to $dest/killi"

case ":$PATH:" in
  *":$dest:"*) ;;
  *) case "${SHELL:-}" in
    *zsh*) rc='~/.zshrc' ;;
    *) rc='~/.bashrc' ;;
  esac
  echo "Add it to your PATH: echo 'export PATH=\"$dest:\$PATH\"' >> $rc" ;;
esac
[ -f "$HOME/.killi/config.toml" ] || echo "Next: run \`killi init\` to write ~/.killi/config.toml and add your API keys, or \`killi import\` to copy another agent's"
