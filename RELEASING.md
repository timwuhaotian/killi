# Releasing killi

Users install from `releases/killi-arm64`, `releases/killi-linux-x64` or
`releases/killi-linux-arm64` through `install.sh` or `killi update`. Both read
`releases/latest.toml` for the version and the SHA-256 of each binary.

Releases are macOS-first: the macOS arm64 binary is built locally and published immediately,
and the Linux builds follow as soon as GitHub Actions finishes them. Between the two stages,
Linux `install.sh` and `killi update` fail closed (their binary and hash are not published yet).

## Stage 1: macOS now

1. Start with a clean `main` and commit the changes to ship. Bump `[workspace.package] version`
   in `Cargo.toml` to a newer three-number version than `releases/latest.toml`, run
   `cargo update -p killi --offline`, and add a `## x.y.z — YYYY-MM-DD` heading under
   `## Unreleased` in `CHANGELOG.md`.
2. Push the source commit to `main` and record its full SHA: `git rev-parse HEAD`. Trigger the
   **Release binaries** workflow now so Linux builds while macOS is published:
   `gh workflow run release-binaries.yml --ref main`.
3. From a clean `main` at that commit, run `sh scripts/release.sh --macos` (leave
   `target/release-bundle` empty or absent). It runs clippy, tests and `scripts/live_check.py`
   locally, builds the macOS release binary locally, checks its version and writes only
   `killi-arm64` and `latest.toml` (with `sha256-arm64` and legacy `sha256`) to
   `target/release-bundle`. It does not push and does not wait for any GitHub runner.
4. Review the bundle (`latest.toml` version and SHA-256 of `killi-arm64`), then copy both files
   into `releases/` and delete `releases/killi-linux-x64` and `releases/killi-linux-arm64`
   (`releases/` must hold exactly the binaries the manifest names). Commit those four file
   changes to `main`, tag that commit `vX.Y.Z` and push commit and tag together:
   `git push origin main vX.Y.Z`. The tag is what `killi update` reads (`refs/tags/vX.Y.Z`), so
   it must exist on this push; `install.sh` reads `main`.

## Stage 2: Linux follows

1. Wait for main CI (`check-linux`, `audit`, `msrv`) to pass on a commit from the source commit
   up to the current `main` (so a cancelled older run is fine), and for the **Release
   binaries** run started in stage 1 to succeed (it uploads only the two Linux artifacts and
   builds them on Ubuntu 22.04's glibc baseline).
2. From a clean `main` (now holding stage-1's publish commit), run
   `sh scripts/release.sh <linux-run-id> --fill`. It checks the run and source CI, downloads
   the Linux artifacts and merges them with the already-published macOS binary and hashes
   into `target/release-bundle`; already-published hashes are never changed.
3. Copy all three binaries and `latest.toml` into `releases/`, verify the hashes against
   `latest.toml`, and commit and push to `main`.
4. Move the release tag to this completing commit (`killi update` on Linux reads
   `refs/tags/vX.Y.Z`): `git tag -f vX.Y.Z && git push -f origin vX.Y.Z`. After moving a tag,
   `raw.githubusercontent.com/.../refs/tags/...` can keep serving the old tree for a few
   minutes; check that URL serves the Linux hashes before calling Linux updates verified.

The push of `releases/latest.toml` runs the **GitHub release** workflow: it checks each binary
named in `latest.toml`, uploads the listed files (with `--clobber` when the page's assets
differ) and publishes release `vX.Y.Z` with that version's `CHANGELOG.md` notes, marks it
latest and deletes every older release page. Check that both runs succeeded (rerun with
`gh workflow run github-release.yml --ref main`); it also runs on `CHANGELOG.md` pushes and
daily. The Release binaries workflow refuses a version with no `CHANGELOG.md` notes before
building.

`install.sh` reads mutable `main`, where raw-file caches may take about five minutes to
propagate; mismatched cached files fail the checksum check rather than install. Check a fresh
install and `killi update` after each stage. A `KILLI_RELEASES_URL` pinned to a commit is used
exactly as given.

Releasing all platforms in one commit (skipping macOS-first) still works: push the source
commit, wait for CI and **Release binaries**, run `sh scripts/release.sh <linux-run-id>` from
the same clean `main` at that commit, then publish all four files to `releases/`, tag
`vX.Y.Z` on that publish commit and push both.

## Update trust boundary

The checksum proves the binary is the one the manifest names; it says nothing about who wrote
the manifest. Both are fetched over HTTPS from GitHub, and `killi update` reads them at the
release tag `vX.Y.Z` (`main` only names the newest version), so one update installs files from
one commit and cannot pair a manifest with a binary from a different raw-cache state.
`install.sh` reads mutable `main`. Anyone who can push to `main` or move a tag controls what
the next update installs, and a compromised GitHub account or tag cannot be caught by the
checksum; users who need a stronger anchor should pin `KILLI_RELEASES_URL` to a commit they
trust.

To refresh the size, memory and capability charts and the README numbers, follow the
`refresh-metrics` skill. It needs `kimi` and `claude` installed and signed in.

## Bad release

Restoring the previous binaries and manifest stops new installations from taking the bad
release, but `killi update` does not downgrade an already updated installation. Ship a
higher-version fix or explicitly reinstall a pinned older commit. A `KILLI_RELEASES_URL`
pinned to a commit keeps serving that commit's files.
