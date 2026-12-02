#!/bin/sh
# Installs the latest killi into ~/.local/bin:
#   curl -fsSL https://raw.githubusercontent.com/timwuhaotian/killi/main/install.sh | sh
set -eu

base="${KILLI_RELEASES_URL:-https://raw.githubusercontent.com/timwuhaotian/killi/main/releases}"
dest="${KILLI_INSTALL_DIR:-$HOME/.local/bin}"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) binary=killi-arm64; key=sha256-arm64 ;;
  Linux-x86_64) binary=killi-linux-x64; key=sha256-linux-x64 ;;
  Linux-aarch64|Linux-arm64) binary=killi-linux-arm64; key=sha256-linux-arm64 ;;
  *) echo "killi runs on macOS (arm64) and Linux (x64, arm64) only" >&2; exit 1 ;;
esac

mkdir -p "$dest"
# Stage beside the target so the last step is a same-directory atomic rename.
tmp=$(mktemp "$dest/.killi.tmp.XXXXXX")
trap 'rm -f "$tmp"' EXIT
curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --retry-all-errors --retry-delay 1 --connect-timeout 10 --max-time 300 "$base/$binary" -o "$tmp"
toml=$(curl -fsSL --proto '=https' --proto-redir '=https' --retry 3 --retry-all-errors --retry-delay 1 --connect-timeout 10 --max-time 300 "$base/latest.toml")
expected=$(printf '%s\n' "$toml" | sed -n "s/^$key = \"\(.*\)\"/\1/p")
if [ "$binary" = "killi-arm64" ] && [ -z "$expected" ]; then
  expected=$(printf '%s\n' "$toml" | sed -n 's/^sha256 = "\(.*\)"/\1/p')
fi
if command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$tmp" | cut -d' ' -f1)
elif command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$tmp" | cut -d' ' -f1)
elif command -v openssl >/dev/null 2>&1; then
  actual=$(openssl dgst -sha256 "$tmp" | sed 's/.*= //')
elif command -v python3 >/dev/null 2>&1; then
  actual=$(python3 -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$tmp")
else
  echo "no sha256 tool found (need shasum, sha256sum, openssl or python3); not installing" >&2; exit 1
fi
[ -n "$expected" ] && [ "$expected" = "$actual" ] || { echo "checksum mismatch; not installing" >&2; exit 1; }

# Skill and MCP installers (npx skills, add-mcp) detect killi by this folder.
mkdir -p "$HOME/.killi"
chmod 755 "$tmp"
mv "$tmp" "$dest/killi"
trap - EXIT
echo "Installed $("$dest/killi" --version) to $dest/killi"

case ":$PATH:" in
  *":$dest:"*) ;;
  *) case "${SHELL:-}" in
    *zsh*) rc='~/.zshrc' ;;
    *) rc='~/.bashrc' ;;
  esac
  echo "Add it to your PATH: echo 'export PATH=\"$dest:\$PATH\"' >> $rc" ;;
esac
[ -f "$HOME/.killi/config.toml" ] || echo "Next: run \`killi init\` to write ~/.killi/config.toml and add your API keys, or \`killi import\` to copy another agent's"
