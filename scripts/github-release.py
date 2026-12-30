#!/usr/bin/env python3

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ARTIFACTS = (
    ("macos-arm64", "killi-arm64"),
    ("macos-x64", "killi-macos-x64"),
    ("linux-x64", "killi-linux-x64"),
    ("linux-arm64", "killi-linux-arm64"),
    ("windows-x64", "killi-windows-x64.exe"),
    ("windows-arm64", "killi-windows-arm64.exe"),
)
SHA256 = re.compile(r"[0-9a-fA-F]{64}")
SOURCE_SHA = re.compile(r"[0-9a-fA-F]{40}")
REPO_URL = "https://github.com/timwuhaotian/killi"


def notes(changelog, version):
    heading = re.compile(r"^## (\S+)", re.M)
    found = list(heading.finditer(changelog))
    for index, match in enumerate(found):
        if match.group(1) == version:
            end = found[index + 1].start() if index + 1 < len(found) else len(changelog)
            body = changelog[match.end():end].partition("\n")[2].strip()
            if not body:
                break
            return (
                f"{body}\n\nInstall: `curl -fsSL {REPO_URL}/raw/main/install.sh | sh` "
                f"(macOS Apple silicon and Intel, Linux x64 and arm64), or `killi update`. "
                f"Windows x64 and arm64: download `killi-windows-x64.exe` or `killi-windows-arm64.exe` from the assets below and verify its SHA-256 digest. "
                f"Full history: [CHANGELOG.md]({REPO_URL}/blob/main/CHANGELOG.md)\n"
            )
    raise ValueError(f"CHANGELOG.md has no notes under ## {version}")


def metadata_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate metadata field: {key}")
        result[key] = value
    return result


def file_sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def cargo_version(root):
    version = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    if not isinstance(version, str) or not version:
        raise ValueError("Cargo.toml has no workspace package version")
    return version


def check_source(root, tag):
    version = cargo_version(root)
    if tag != f"v{version}":
        raise ValueError(f"tag {tag} does not match Cargo.toml version v{version}")
    notes((root / "CHANGELOG.md").read_text(encoding="utf-8"), version)
    return version


def verified_bundle(bundle, version, source_sha):
    if not SOURCE_SHA.fullmatch(source_sha):
        raise ValueError("source_sha must be a full 40-hex SHA")
    expected_directories = {directory for directory, _ in ARTIFACTS}
    actual_directories = {path.name for path in bundle.iterdir()}
    if actual_directories != expected_directories:
        raise ValueError(f"bundle artifacts must be exactly {', '.join(sorted(expected_directories))}")

    assets = {}
    for directory, binary in ARTIFACTS:
        artifact = bundle / directory
        expected_files = {binary, "metadata.json"}
        actual_files = {path.name for path in artifact.iterdir()}
        if actual_files != expected_files:
            raise ValueError(f"{directory} must contain exactly {binary} and metadata.json")
        metadata = json.loads(
            (artifact / "metadata.json").read_text(encoding="utf-8"),
            object_pairs_hook=metadata_object,
        )
        if not isinstance(metadata, dict) or set(metadata) != {"version", "source_sha", "sha256"}:
            raise ValueError(f"invalid metadata fields: {directory}")
        if metadata["version"] != version or metadata["source_sha"] != source_sha:
            raise ValueError(f"version or source SHA mismatch: {directory}")
        expected = metadata["sha256"]
        if not isinstance(expected, str) or not SHA256.fullmatch(expected):
            raise ValueError(f"invalid SHA-256: {directory}")
        path = artifact / binary
        if not path.is_file():
            raise ValueError(f"binary missing: {directory}")
        digest = file_sha256(path)
        if digest != expected.lower():
            raise ValueError(f"SHA-256 mismatch: {directory}")
        assets[path] = digest
    return assets


def gh(*args, capture=False):
    result = subprocess.run(
        ["gh", *args], check=True, text=True, encoding="utf-8", errors="replace", capture_output=capture
    )
    return result.stdout


def publish(root, bundle, version, source_sha):
    assets = verified_bundle(bundle, version, source_sha)
    tag, title = f"v{version}", f"killi {version}"
    body = notes((root / "CHANGELOG.md").read_text(), version)
    releases = json.loads(gh("release", "list", "--limit", "1000", "--json", "tagName,isLatest", capture=True))
    existing = {release["tagName"] for release in releases}
    files = [str(path) for path in assets]
    if tag in existing:
        live = json.loads(gh("release", "view", tag, "--json", "assets,body,name", capture=True))
        uploaded = {asset["name"]: asset.get("digest") for asset in live["assets"]}
        wanted = {path.name: f"sha256:{digest}" for path, digest in assets.items()}
        latest = any(release["tagName"] == tag and release["isLatest"] for release in releases)
        stale_assets = any(uploaded.get(name) != digest for name, digest in wanted.items())
        stale_page = not latest or live["name"] != title or live["body"].strip() != body.strip()
        if stale_assets:
            gh("release", "upload", tag, *files, "--clobber")
        for extra in sorted(set(uploaded) - set(wanted)):
            gh("release", "delete-asset", tag, extra, "--yes")
        if stale_page:
            gh("release", "edit", tag, "--title", title, "--notes", body, "--latest", "--verify-tag")
        changed = stale_assets or stale_page or bool(set(uploaded) - set(wanted))
    else:
        gh(
            "release", "create", tag, *files,
            "--title", title, "--notes", body, "--latest", "--verify-tag",
        )
        changed = True
    print(f"{'published' if changed else 'up to date:'} {tag}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", required=True)
    parser.add_argument("--source-sha", default=os.environ.get("GITHUB_SHA"))
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true")
    group.add_argument("--bundle", type=Path)
    args = parser.parse_args()
    try:
        if args.check:
            version = check_source(ROOT, args.tag)
            print(f"tag {args.tag} and CHANGELOG.md match {version}")
        else:
            if not args.source_sha:
                raise ValueError("--source-sha or GITHUB_SHA is required")
            version = check_source(ROOT, args.tag)
            publish(ROOT, args.bundle, version, args.source_sha)
    except (OSError, UnicodeError, KeyError, ValueError, tomllib.TOMLDecodeError) as error:
        parser.exit(1, f"error: {error}\n")
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)


if __name__ == "__main__":
    main()
