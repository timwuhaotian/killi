#!/bin/sh
set -eu

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

check_source() {
    [ "$(git branch --show-current)" = main ] || fail 'Release from main only'
    [ "$(git rev-parse HEAD)" = "$sha" ] || fail 'Source commit changed'
    changes=$(git status --porcelain --untracked-files=normal)
    [ -z "$changes" ] || fail 'Release requires a clean working tree'
}

usage='Usage: sh scripts/release.sh <linux-run-id>'
[ "$#" -eq 1 ] || fail "$usage"
case $1 in ''|*[!0-9]*) fail "$usage" ;; esac
[ "$(uname -s)-$(uname -m)" = Darwin-arm64 ] || fail 'Release requires macOS arm64'
CDPATH= cd "$(dirname "$0")/.."
sha=$(git rev-parse HEAD)
check_source
bundle=target/release-bundle
[ ! -L "$bundle" ] || fail "$bundle must not be a symlink"
if [ -e "$bundle" ]; then
    [ -d "$bundle" ] && [ -z "$(ls -A "$bundle")" ] || fail "$bundle must be empty"
fi
python3 scripts/github-release.py --check

export GH_HOST=github.com
repo=timwuhaotian/killi
run_sha=$(gh api "repos/$repo/actions/runs/$1" --jq '
    select(.path == ".github/workflows/release-binaries.yml" and .event == "workflow_dispatch"
        and .head_branch == "main" and .head_repository.id == .repository.id
        and .status == "completed" and .conclusion == "success") | .head_sha')
[ "$run_sha" = "$sha" ] || fail "Expected a successful Release binaries run on main at $sha"
ci=$(gh run list -R "$repo" --workflow ci.yml --event push --branch main --commit "$sha" \
    --limit 1 --json databaseId --jq '.[0].databaseId // empty')
[ -n "$ci" ] || fail "No main CI run for $sha"
missing=$(gh run view "$ci" -R "$repo" --json jobs --jq '
    (["check-linux", "audit", "msrv"] - [.jobs[] | select(.conclusion == "success") | .name]) | join(", ")')
[ -z "$missing" ] || fail "CI jobs not yet successful: $missing"

mkdir -p target
stage=$(mktemp -d target/release.XXXXXXXX)
trap 'rm -rf "$stage"' 0
trap 'exit 1' HUP INT TERM
for platform in linux-x64 linux-arm64; do
    gh run download "$1" -R "$repo" -n "$platform" -D "$stage/$platform"
    chmod +x "$stage/$platform/killi-$platform"
done

export CARGO_TARGET_DIR="$PWD/target" CARGO_BUILD_TARGET=aarch64-apple-darwin
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked -p killi
python3 scripts/live_check.py --killi "target/$CARGO_BUILD_TARGET/debug/killi"
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --release --locked -p killi
check_source

version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')
published=$(python3 -c 'import tomllib; print(tomllib.load(open("releases/latest.toml", "rb"))["version"])')
mkdir "$stage/macos-arm64"
cp "target/$CARGO_BUILD_TARGET/release/killi" "$stage/macos-arm64/killi-arm64"
python3 - "$stage/macos-arm64/killi-arm64" "$version" "$sha" <<'PY'
import hashlib
import json
import subprocess
import sys
from pathlib import Path

binary = Path(sys.argv[1])
version, sha = sys.argv[2:]
if subprocess.check_output([binary, '--version']) != f'killi {version}\n'.encode():
    raise SystemExit('Unexpected binary version')
metadata = {'version': version, 'source_sha': sha, 'sha256': hashlib.sha256(binary.read_bytes()).hexdigest()}
binary.with_name('metadata.json').write_text(json.dumps(metadata))
PY
python3 scripts/assemble-release.py "$stage" "$bundle" "$version" "$sha" "$published"
printf 'Review %s for %s before publishing per RELEASING.md. Nothing was pushed.\n' "$bundle" "$sha"
