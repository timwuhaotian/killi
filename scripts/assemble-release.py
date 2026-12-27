#!/usr/bin/env python3
"""Validate release artifacts and assemble the release directory."""

import argparse
import hashlib
import json
import re
import shutil
import stat
import tomllib
from pathlib import Path

ARTIFACTS = (
    ("macos-arm64", "killi-arm64", "sha256-arm64"),
    ("linux-x64", "killi-linux-x64", "sha256-linux-x64"),
    ("linux-arm64", "killi-linux-arm64", "sha256-linux-arm64"),
)
VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")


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


def validate_versions(version, published, merge=False):
    if not VERSION.fullmatch(version) or not VERSION.fullmatch(published):
        raise ValueError("versions must be three numeric components")
    current = tuple(map(int, version.split(".")))
    old = tuple(map(int, published.split(".")))
    if current < old or (current == old and not merge):
        raise ValueError("release version must be newer than the published version" if not merge else "merge version must match the published version")


def input_artifact(input_dir, directory, binary, version, source_sha):
    artifact = input_dir / directory
    metadata = json.loads((artifact / "metadata.json").read_text(), object_pairs_hook=metadata_object)
    if not isinstance(metadata, dict) or set(metadata) != {"version", "source_sha", "sha256"}:
        raise ValueError(f"invalid metadata fields: {artifact}")
    if metadata["version"] != version or metadata["source_sha"] != source_sha:
        raise ValueError(f"version or source SHA mismatch: {artifact}")
    expected = metadata["sha256"]
    if not isinstance(expected, str) or not re.fullmatch(r"[0-9a-fA-F]{64}", expected):
        raise ValueError(f"invalid SHA-256: {artifact}")
    path = artifact / binary
    if not path.is_file() or not path.stat().st_mode & (stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH):
        raise ValueError(f"binary missing or not executable: {path}")
    digest = file_sha256(path)
    if digest != expected.lower():
        raise ValueError(f"SHA-256 mismatch: {path}")
    return path, digest


def assemble(input_dir, output_dir, version, source_sha, published, merge=False, published_dir=None):
    validate_versions(version, published, merge)
    if not re.fullmatch(r"[0-9a-fA-F]{40}", source_sha):
        raise ValueError("source_sha must be a full 40-hex SHA")
    if output_dir.exists() and (not output_dir.is_dir() or any(output_dir.iterdir())):
        raise ValueError(f"output directory is not empty: {output_dir}")

    sources = {}
    sums = {}
    for directory, binary, key in ARTIFACTS:
        if (input_dir / directory).is_dir():
            sources[key], sums[key] = input_artifact(input_dir, directory, binary, version, source_sha)

    if merge:
        published_dir = Path(published_dir)
        previous = tomllib.loads((published_dir / "latest.toml").read_text())
        if previous.get("version") != version:
            raise ValueError(f"published manifest is not for {version}")
        for _, binary, key in ARTIFACTS:
            if key not in previous:
                continue
            old_path = published_dir / binary
            old_digest = file_sha256(old_path) if old_path.is_file() else None
            if old_digest != previous[key].lower():
                raise ValueError(f"published {binary} does not match its manifest")
            if key in sums:
                if sums[key] != old_digest:
                    raise ValueError(f"{key} cannot change in an already published version")
            else:
                sums[key] = old_digest
                sources[key] = old_path

    if "sha256-arm64" not in sums:
        raise ValueError("macOS arm64 artifact is required")

    output_dir.mkdir(parents=True, exist_ok=True)
    for _, binary, key in ARTIFACTS:
        if key not in sources:
            continue
        with sources[key].open("rb") as source, (output_dir / binary).open("xb") as dest:
            shutil.copyfileobj(source, dest)
        (output_dir / binary).chmod(0o755)
    with (output_dir / "latest.toml").open("x") as manifest:
        manifest.write(f'version = "{version}"\n')
        for _, _, key in ARTIFACTS:
            if key in sums:
                manifest.write(f'{key} = "{sums[key]}"\n')
        manifest.write(f'sha256 = "{sums["sha256-arm64"]}"\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input_dir", type=Path)
    parser.add_argument("output_dir", type=Path)
    parser.add_argument("version")
    parser.add_argument("source_sha")
    parser.add_argument("published_version")
    parser.add_argument("--merge", action="store_true", help="add platforms to an already published version, keeping its existing binaries")
    parser.add_argument("--published-dir", type=Path, help="the published releases directory to merge with (--merge only)")
    args = parser.parse_args()
    if args.merge != (args.published_dir is not None):
        parser.exit(1, "error: --merge and --published-dir go together\n")
    try:
        assemble(args.input_dir, args.output_dir, args.version, args.source_sha, args.published_version, args.merge, args.published_dir)
    except (OSError, UnicodeError, ValueError, KeyError, tomllib.TOMLDecodeError) as error:
        parser.exit(1, f"error: {error}\n")


if __name__ == "__main__":
    main()
