# Releasing killi

Users install from `releases/killi-arm64`, `releases/killi-linux-x64` or
`releases/killi-linux-arm64` through `install.sh` or `killi update`. Both read
`releases/latest.toml` for the version and the SHA-256 of each binary.

## Prepare and build

1. Start with a clean `main` and commit the changes to ship. Bump `[workspace.package] version`
   in `Cargo.toml` to a newer three-number version than `releases/latest.toml`, run
   `cargo update -p killi --offline`, and add a `## x.y.z — YYYY-MM-DD` heading under
   `## Unreleased` in `CHANGELOG.md`. This also applies when adding a missing platform: users
   already on the current version otherwise would not receive the replacement binary.
2. Push the source commit to `main` and record its full SHA: `git rev-parse HEAD`. Wait for
   `check-linux`, `audit` and `msrv` to pass in CI for that commit. CI still runs the macOS
   `check` and `live-check` jobs, but the release script runs both locally, so there is no
   need to wait for a macOS runner.
3. Run the **Release binaries** workflow on `main` using GitHub Actions or
   `gh workflow run release-binaries.yml --ref main`. Wait for it to succeed and record the
   run ID. The workflow runs the dependency audit, clippy, tests and native release builds
   for Linux x64 and Linux arm64. Each runner checks its binary's version. Linux builds use
   Ubuntu 22.04's glibc baseline. The workflow has read-only repository permissions and
   uploads only the two Linux artifacts.
4. On macOS arm64, from a clean `main` at the recorded commit, run
   `sh scripts/release.sh <linux-run-id>`. Leave `target/release-bundle` empty or absent.
   The script verifies that the run was a successful **Release binaries** dispatch on `main`
   at the local HEAD, then downloads both Linux artifacts. It runs clippy, tests and
   `scripts/live_check.py` locally, builds the macOS release binary and checks its version.
   `scripts/assemble-release.py` verifies the source SHA, version and hashes of all three
   binaries and writes the bundle to `target/release-bundle`. The script does not push.

## Publish

1. Review `target/release-bundle/latest.toml`, recompute the SHA-256 of each binary, and
   confirm the manifest version matches `Cargo.toml`.
2. Copy the binaries and manifest together into `releases/`, preserving executable bits.
3. Review `git diff` and confirm all three binaries and their hashes belong to the recorded
   source commit. Commit and push the four files to `main` in one commit. Never publish a
   manifest with an old binary or a missing platform.
4. Check a fresh install and `killi update` on each architecture. `killi update` reads the
   manifest and binary at the release tag `vX.Y.Z`, so a tag must contain `releases/`: push it
   at the publish commit, or let the GitHub release workflow create it there. A
   `KILLI_RELEASES_URL` pinned to a commit is used exactly as given. `install.sh` reads
   mutable `main`, where raw-file caches may take about five minutes to propagate; mismatched
   cached files fail the checksum check rather than install.
5. The push of `releases/latest.toml` runs the **GitHub release** workflow: it rechecks the
   binaries against the manifest, publishes them as release `vX.Y.Z` with that
   version's `CHANGELOG.md` notes (using the tag if one was pushed, otherwise tagging the
   publish commit), marks it latest and deletes every older release page; tags stay. Check
   that run succeeded; rerun it with `gh workflow run github-release.yml --ref main`. It also
   runs on `CHANGELOG.md` pushes, so corrected notes reach the page, and daily, so a missed or
   failed run is repaired; a run that finds the page current changes nothing. The Release
   binaries workflow refuses a version with no `CHANGELOG.md` notes before building.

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
