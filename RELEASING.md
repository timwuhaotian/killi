# Releasing killi

Users install through `install.sh` on macOS/Linux or `killi update` on
macOS/Linux/Windows, or manually from the Windows release asset with PowerShell (see
[README.md](README.md#install)). `install.sh`, `killi update` and the PowerShell snippet download
the latest GitHub release from the releases API and verify the selected asset's SHA-256 digest
and installed version.
`install.sh` also checks that `tag_name` has the form `vX.Y.Z` and requires exactly one asset
for the host platform:

| Platform | Release asset |
|---|---|
| macOS Apple silicon | `killi-arm64` |
| macOS Intel | `killi-macos-x64` |
| Linux x64 | `killi-linux-x64` |
| Linux arm64 | `killi-linux-arm64` |
| Windows x64 | `killi-windows-x64.exe` (`killi update` or manual PowerShell install) |
| Windows arm64 | `killi-windows-arm64.exe` (`killi update` or manual PowerShell install) |

No binaries or `latest.toml` are tracked in `releases/`. Release binaries live only as GitHub
Release assets, together with GitHub's `sha256:<digest>` metadata. `releases/` is no longer an
install or update source.

## Release

1. Start with a clean `main`. Bump `[workspace.package] version` in `Cargo.toml` to a newer
   three-number version than the latest GitHub release, run `cargo update -p killi --offline`,
   and add a `## x.y.z — YYYY-MM-DD` heading under `## Unreleased` in `CHANGELOG.md`.
2. Commit the version and changelog to `main` and push it. Do not copy binaries into the
   repository or create `releases/latest.toml`.
3. Tag that source commit `vX.Y.Z` and push the tag:

   ```sh
   git tag vX.Y.Z
   git push origin main vX.Y.Z
   ```

4. Watch the tag-triggered **Release binaries** workflow. It builds all six native binaries,
   including the `x86_64-pc-windows-msvc` Windows x64 and `aarch64-pc-windows-msvc` Windows arm64
   assets, checks each binary's `--version`
   against the source version, and publishes the assets and their SHA-256 digests to GitHub
   Release `vX.Y.Z`. The release is marked latest.
5. Confirm all six assets and their digests are present, then check a fresh `install.sh`
   install and `killi update` on macOS/Linux, plus `killi update` or the manual PowerShell
   install on Windows. The releases API's latest-release response can briefly lag behind the
   tag push; retry after propagation rather than publishing binaries in the repo.

A failed run can be rerun for the same tag. Do not move the tag to a different commit: the
release must correspond to the tagged source. Ship a higher version for fixes.

## Update trust boundary

The digest proves the downloaded bytes are the asset named by GitHub; it does not authenticate
the release author. The installer fetches metadata and assets over HTTPS from GitHub. Anyone
who can publish a release or compromise GitHub can distribute a binary and its matching digest.
The installed version must also match the release tag.

`KILLI_RELEASES_URL` remains an override for old raw-manifest mirrors. It reads `latest.toml`
and the host binary directly from that URL, so a mirror pinned to a commit can keep serving a
known-good release without the GitHub API.

To refresh the size, memory and capability charts and the README numbers, follow the
`refresh-metrics` skill. It needs `kimi` and `claude` installed and signed in.

## Bad release

A newer-version fix restores working installs and updates; neither installer automatically
downgrades an installation that already took the bad release. Reinstall a pinned older release
or use a `KILLI_RELEASES_URL` mirror pinned to a commit you trust. GitHub Release pages may be
edited, but changing an asset requires a new upload and a matching digest; verify both before
calling a repair complete.
