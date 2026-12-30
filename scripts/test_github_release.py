import hashlib
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("github_release", Path(__file__).resolve().with_name("github-release.py"))
github_release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(github_release)

CHANGELOG = """# Changelog

## Unreleased

## 1.2.3 — 2026-11-16

- Newest change,
  wrapped.

## 1.2.2 — 2026-11-15

- Older change.
"""
VERSION = "1.2.3"
SOURCE_SHA = "0123456789abcdef0123456789abcdef01234567"


class NotesTests(unittest.TestCase):
    def test_takes_only_that_versions_section(self):
        body = github_release.notes(CHANGELOG, "1.2.3")
        self.assertTrue(body.startswith("- Newest change,\n  wrapped.\n\nInstall: "))
        self.assertNotIn("Older change", body)

    def test_last_section_runs_to_the_end(self):
        self.assertTrue(github_release.notes(CHANGELOG, "1.2.2").startswith("- Older change.\n\nInstall: "))

    def test_install_text_names_windows_and_keeps_shell_platforms(self):
        body = github_release.notes(CHANGELOG, "1.2.3")
        self.assertIn("macOS Apple silicon and Intel, Linux x64 and arm64", body)
        self.assertIn("`killi update`", body)
        self.assertIn("Windows x64 and arm64: download `killi-windows-x64.exe` or `killi-windows-arm64.exe`", body)

    def test_missing_or_empty_section_is_refused(self):
        for version in ("9.9.9", "Unreleased", "1.2"):
            with self.assertRaises(ValueError):
                github_release.notes(CHANGELOG, version)


class GhTests(unittest.TestCase):
    def test_command_output_is_decoded_as_utf8_with_replacement(self):
        with patch.object(github_release.subprocess, "run") as run:
            run.return_value.stdout = "release"
            self.assertEqual(github_release.gh("release", "list", capture=True), "release")
            self.assertEqual(run.call_args.kwargs["encoding"], "utf-8")
            self.assertEqual(run.call_args.kwargs["errors"], "replace")


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.bundle = self.root / "bundle"
        (self.root / "Cargo.toml").write_text('[workspace.package]\nversion = "1.2.3"\n')
        (self.root / "CHANGELOG.md").write_text(CHANGELOG)
        for directory, binary in github_release.ARTIFACTS:
            artifact = self.bundle / directory
            artifact.mkdir(parents=True)
            (artifact / binary).write_bytes(binary.encode())
            self.write_metadata(
                directory,
                {"version": VERSION, "source_sha": SOURCE_SHA, "sha256": hashlib.sha256(binary.encode()).hexdigest()},
            )

    def write_metadata(self, directory, metadata):
        (self.bundle / directory / "metadata.json").write_text(json.dumps(metadata))

    def metadata_path(self, directory):
        return self.bundle / directory / "metadata.json"


class SourceTests(Fixture):
    def test_source_files_are_read_as_utf8(self):
        with patch.object(Path, "read_text", return_value='[workspace.package]\nversion = "1.2.3"\n') as read:
            self.assertEqual(github_release.cargo_version(self.root), VERSION)
            self.assertEqual(read.call_args.kwargs["encoding"], "utf-8")

    def test_matching_tag_cargo_version_and_notes(self):
        self.assertEqual(github_release.check_source(self.root, "v1.2.3"), VERSION)

    def test_tag_must_match_cargo_version(self):
        with self.assertRaisesRegex(ValueError, "tag v1.2.4 does not match"):
            github_release.check_source(self.root, "v1.2.4")

    def test_notes_are_required(self):
        (self.root / "CHANGELOG.md").write_text("# Changelog\n\n## Unreleased\n")
        with self.assertRaisesRegex(ValueError, "1.2.3"):
            github_release.check_source(self.root, "v1.2.3")


class BundleTests(Fixture):
    def test_all_six_binaries_are_verified(self):
        assets = github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)
        self.assertEqual(
            [path.name for path in assets],
            [
                "killi-arm64", "killi-macos-x64", "killi-linux-x64", "killi-linux-arm64",
                "killi-windows-x64.exe", "killi-windows-arm64.exe",
            ],
        )
        for path, digest in assets.items():
            self.assertEqual(digest, hashlib.sha256(path.read_bytes()).hexdigest())

    def test_missing_windows_artifact_is_refused(self):
        (self.bundle / "windows-x64").rename(self.bundle / "missing")
        with self.assertRaisesRegex(ValueError, "bundle artifacts must be exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_missing_or_extra_artifact_is_refused(self):
        (self.bundle / "linux-arm64").rename(self.bundle / "missing")
        with self.assertRaisesRegex(ValueError, "bundle artifacts must be exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)
        (self.bundle / "missing").rename(self.bundle / "linux-arm64")
        (self.bundle / "extra").mkdir()
        with self.assertRaisesRegex(ValueError, "bundle artifacts must be exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_extra_artifact_file_is_refused(self):
        (self.bundle / "linux-x64" / "checksum.txt").write_text("extra")
        with self.assertRaisesRegex(ValueError, "linux-x64 must contain exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_missing_binary_is_refused(self):
        (self.bundle / "linux-x64" / "killi-linux-x64").unlink()
        with self.assertRaisesRegex(ValueError, "linux-x64 must contain exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_missing_windows_binary_is_refused(self):
        (self.bundle / "windows-x64" / "killi-windows-x64.exe").unlink()
        with self.assertRaisesRegex(ValueError, "windows-x64 must contain exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_missing_windows_arm64_binary_is_refused(self):
        (self.bundle / "windows-arm64" / "killi-windows-arm64.exe").unlink()
        with self.assertRaisesRegex(ValueError, "windows-arm64 must contain exactly"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_mismatched_version_or_source_sha_is_refused(self):
        directory = "linux-x64"
        metadata = json.loads(self.metadata_path(directory).read_text())
        for field, value in (("version", "1.2.4"), ("source_sha", "f" * 40)):
            with self.subTest(field=field):
                changed = dict(metadata)
                changed[field] = value
                self.write_metadata(directory, changed)
                with self.assertRaisesRegex(ValueError, "version or source SHA mismatch"):
                    github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_invalid_metadata_is_refused(self):
        directory = "linux-x64"
        digest = hashlib.sha256(b"killi-linux-x64").hexdigest()
        cases = (
            ("{", "Expecting property name"),
            ("[]", "invalid metadata fields"),
            (json.dumps({"version": VERSION, "source_sha": SOURCE_SHA}), "invalid metadata fields"),
            (json.dumps({"version": VERSION, "source_sha": SOURCE_SHA, "sha256": "bad"}), "invalid SHA-256"),
            (
                f'{{"version": "{VERSION}", "version": "{VERSION}", "source_sha": "{SOURCE_SHA}", "sha256": "{digest}"}}',
                "duplicate metadata field",
            ),
        )
        for content, error in cases:
            with self.subTest(content=content):
                self.metadata_path(directory).write_text(content)
                with self.assertRaisesRegex(ValueError, error):
                    github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_corrupt_binary_is_refused(self):
        (self.bundle / "linux-x64" / "killi-linux-x64").write_bytes(b"corrupt")
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)

    def test_invalid_source_sha_is_refused(self):
        with self.assertRaisesRegex(ValueError, "source_sha must be a full 40-hex SHA"):
            github_release.verified_bundle(self.bundle, VERSION, "short")


class PublishTests(Fixture):
    def setUp(self):
        super().setUp()
        assets = github_release.verified_bundle(self.bundle, VERSION, SOURCE_SHA)
        self.live = {
            "list": [{"tagName": "v1.2.3", "isLatest": True}],
            "view": {
                "name": "killi 1.2.3",
                "body": github_release.notes(CHANGELOG, VERSION),
                "assets": [{"name": path.name, "digest": f"sha256:{digest}"} for path, digest in assets.items()],
            },
        }
        self.calls = []
        original = github_release.gh
        self.addCleanup(setattr, github_release, "gh", original)
        github_release.gh = self.fake_gh

    def fake_gh(self, *args, capture=False):
        self.calls.append(args)
        if args[:2] == ("release", "list"):
            return json.dumps(self.live["list"])
        if args[:2] == ("release", "view"):
            return json.dumps(self.live["view"])
        return ""

    def writes(self):
        return [call[:2] for call in self.calls if call[1] not in ("list", "view")]

    def publish(self):
        github_release.publish(self.root, self.bundle, VERSION, SOURCE_SHA)

    def test_up_to_date_release_is_left_alone(self):
        self.publish()
        self.assertEqual(self.writes(), [])

    def test_corrected_notes_are_pushed_without_reuploading(self):
        self.live["view"]["body"] = "old notes"
        self.publish()
        self.assertEqual(self.writes(), [("release", "edit")])
        self.assertIn("--verify-tag", self.calls[-1])
        self.assertIn("--latest", self.calls[-1])

    def test_changed_binary_is_reuploaded(self):
        self.live["view"]["assets"][0]["digest"] = "sha256:" + "0" * 64
        self.publish()
        self.assertEqual(self.writes(), [("release", "upload")])
        self.assertIn("--clobber", self.calls[-1])

    def test_missing_release_asset_is_uploaded(self):
        self.live["view"]["assets"].pop()
        self.publish()
        self.assertEqual(self.writes(), [("release", "upload")])

    def test_extra_release_asset_is_deleted_without_deleting_older_pages(self):
        self.live["list"].append({"tagName": "v1.2.2", "isLatest": False})
        self.live["view"]["assets"].append({"name": "latest.toml", "digest": "sha256:" + "0" * 64})
        self.publish()
        self.assertEqual(self.writes(), [("release", "delete-asset")])
        self.assertFalse(any(call[:2] == ("release", "delete") for call in self.calls))

    def test_existing_release_is_marked_latest(self):
        self.live["list"][0]["isLatest"] = False
        self.publish()
        self.assertEqual(self.writes(), [("release", "edit")])
        self.assertIn("--latest", self.calls[-1])

    def test_new_release_is_created_for_existing_tag_without_deleting_older_pages(self):
        self.live["list"] = [{"tagName": "v1.2.2", "isLatest": True}, {"tagName": "v1.0.0", "isLatest": False}]
        self.publish()
        self.assertEqual([call[:2] for call in self.writes()], [("release", "create")])
        create = self.calls[-1]
        self.assertIn("--verify-tag", create)
        self.assertIn("--latest", create)
        self.assertEqual(
            {argument for argument in create if argument.startswith(str(self.bundle))},
            {str(self.bundle / directory / binary) for directory, binary in github_release.ARTIFACTS},
        )


if __name__ == "__main__":
    unittest.main()
