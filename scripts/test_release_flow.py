import base64
import contextlib
import functools
import hashlib
import io
import json
import struct
import tempfile
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import changelog
import compat
import release
import package_common
import release_checks
import release_flow
import release_manifest
from package_common import SERVER_EXTENSION
import update_manifest as manifest
import ed25519

# The setup below replaces it for the tests of the flow; the test of the check itself needs it.
SNAPSHOT_PROBLEMS = release.snapshot_problems

SEED = hashlib.sha256(b"soyeht release flow test key").digest()
KEYS = [{"id": "test-key", "key": base64.b64encode(ed25519.public_key(SEED)).decode()}]
SECRET = base64.b64encode(SEED).decode()
ENVIRONMENT = {release_manifest.KEY_ENVIRONMENT: SECRET}
AARCH64_HOST_VARIABLE = release_flow.LINUX_BUILDERS["aarch64"][0]
HOSTS = {release_flow.LINUX_HOST_VARIABLE: "ci-host", AARCH64_HOST_VARIABLE: "ci-arm"}
VERSION = str(release.current().version)
SHA = "a" * 40
NOTES = f"## [{VERSION}] - 2026-11-01\n\n### Added\n\n- A thing a person can do.\n\n"
DRAFT = f"## [{VERSION}] - 2026-11-01\n\n<!-- draft: generated -->\n\n### Added\n\n- A thing.\n\n"


def pe(signed):
    """The few header bytes of a PE32+ file that the signature check reads."""
    data = bytearray(0x400)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, 0x80)
    data[0x80:0x84] = b"PE\0\0"
    struct.pack_into("<H", data, 0x80 + 24, 0x20B)
    if signed:
        struct.pack_into("<II", data, 0x80 + 24 + 112 + 8 * 4, 0x300, 0x40)
    return bytes(data)


def process(returncode=0, stderr=""):
    return SimpleNamespace(returncode=returncode, stderr=stderr, stdout="")


def developer_id_tool(command):
    return process(stderr=release_checks.DEVELOPER_ID + " Example (ABCDE12345)\n") if command[0] == "codesign" else process()


def ad_hoc_tool(command):
    return process(1 if command[0] != "codesign" else 0, "Signature=adhoc\n")


class Recorder:
    """Stands in for `Runner`: keeps the commands and runs nothing."""

    def __init__(self):
        self.commands = []
        self.inputs = []

    def must(self, command, stdin=None, **_):
        self.commands.append([str(part) for part in command])
        self.inputs.append(stdin)


def probe_for(release_exists=False, dirty=False, on_main=True, gh_fails=False, sha=SHA):
    def probe(command):
        if command[:2] == ["git", "status"]:
            return 0, " M file\n" if dirty else ""
        if command[:2] == ["git", "merge-base"]:
            return (0 if on_main else 1), ""
        if command[:2] == ["git", "rev-parse"]:
            return 0, sha + "\n"
        if command[:3] == ["gh", "release", "list"]:
            if gh_fails:
                return 1, ""
            return 0, json.dumps([{"tagName": f"v{VERSION}", "isDraft": True}] if release_exists else [{"tagName": "v0.0.1", "isDraft": False}])
        return 0, ""

    return probe


class FlowCase(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.dist = self.root / "dist"
        self.dist.mkdir()
        self.write_changelog(NOTES)
        for patch in (
            mock.patch.dict(release_manifest.POLICY["signature"], {"publicKeys": KEYS}),
            mock.patch.object(changelog, "CHANGELOG", self.root / "CHANGELOG.md"),
            mock.patch.object(release_checks, "exception_problems", return_value=[]),
            # Nothing is released yet, so the repository holds no snapshot of the wire contract.
            mock.patch.object(release, "snapshot_problems", return_value=[]),
            # A release is collected on a Mac, whichever system runs the tests.
            mock.patch.object(release_checks, "mac_problems", functools.partial(release_checks.mac_problems, system="darwin")),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def write_changelog(self, text):
        (self.root / "CHANGELOG.md").write_text("# Changelog\n\n## [Unreleased]\n\n" + text)

    def package(self, system, architecture, extension, content=None):
        name = release_checks.package_name(VERSION, system, architecture, extension)
        (self.dist / name).write_bytes(content or f"{system}{architecture}{extension}".encode())
        return name

    def all_packages(self, signed=True):
        (self.dist / release_checks.BUILD_SHA).write_text(SHA + "\n")
        self.package("macos", "aarch64", "dmg")
        for architecture in ("x86_64", "aarch64"):
            for extension in ("AppImage", "deb", SERVER_EXTENSION):
                self.package("linux", architecture, extension)
        self.package("windows", "x86_64", "exe", pe(signed))
        self.package("windows", "aarch64", "exe", pe(signed))

    def options(self, *argv):
        return release_flow.parser().parse_args([*argv, "--dist", str(self.dist)])

    def collect(self, *argv, environment=ENVIRONMENT, fetch=lambda _address: None, tool=developer_id_tool):
        return release_flow.collect(self.options("collect", *argv), environment, fetch, tool, probe_for())

    def quiet(self, function, *args, **kwargs):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            result = function(*args, **kwargs)
        return result, out.getvalue()


class CollectTests(FlowCase):
    def test_collect_writes_the_checksums_the_notes_and_a_manifest_a_client_accepts(self):
        self.all_packages()
        self.quiet(self.collect)
        names = release_flow.package_names(self.dist, VERSION)
        assets = [*names, release_manifest.POLICY["manifest"]["asset"]]
        self.assertEqual(release_checks.checksum_problems(self.dist, assets), [])
        self.assertEqual((self.dist / release_checks.NOTES).read_text(), NOTES.split("\n", 1)[1].strip() + "\n")
        text = (self.dist / "update-manifest.json").read_text()
        offer = manifest.evaluate(text, (0, 0, 1), "linux", "x86_64", "stable", KEYS, now=int(time.time()))
        self.assertTrue(offer["package"]["url"].endswith(".AppImage"))
        self.assertEqual(manifest.evaluate(text, (0, 0, 1), "windows", "aarch64", "stable", KEYS, now=int(time.time()))["status"], "available")
        arm = manifest.evaluate(text, (0, 0, 1), "linux", "aarch64", "stable", KEYS, now=int(time.time()))
        self.assertTrue(arm["package"]["url"].endswith("-linux-aarch64.AppImage"))
        offered = {(p["system"], p["architecture"]) for p in manifest.check_payload(manifest.open_envelope(text, KEYS))["packages"]}
        self.assertEqual(offered, {("macos", "aarch64"), ("linux", "x86_64"), ("linux", "aarch64"), ("windows", "x86_64"), ("windows", "aarch64")})

    def test_a_package_changed_after_collect_no_longer_matches_the_checksums(self):
        self.all_packages()
        self.quiet(self.collect)
        (self.dist / release_checks.package_name(VERSION, "linux", "x86_64", "deb")).write_bytes(b"changed")
        names = release_flow.package_names(self.dist, VERSION)
        self.assertTrue(any("deb" in line for line in release_checks.checksum_problems(self.dist, names)))

    def test_every_missing_or_unsigned_part_is_listed_at_once(self):
        self.package("macos", "aarch64", "dmg")
        self.package("windows", "x86_64", "exe", pe(False))
        with self.assertRaises(release_flow.Refused) as caught:
            self.quiet(self.collect, tool=ad_hoc_tool)
        text = str(caught.exception)
        for part in ("-linux-x86_64.deb is missing", "-linux-x86_64.AppImage is missing", "-linux-aarch64.deb is missing",
                     "-linux-aarch64.AppImage is missing", "-windows-aarch64.exe is missing",
                     "not signed with a Developer ID", "no stapled notarization ticket", "rejected by Gatekeeper",
                     "carries no Authenticode signature"):
            self.assertIn(part, text)

    def test_no_update_key_stops_a_release_but_not_a_pre_release(self):
        self.all_packages()
        with self.assertRaises(release_flow.Refused) as caught:
            self.quiet(self.collect, environment={})
        self.assertIn(release_manifest.KEY_ENVIRONMENT, str(caught.exception))
        self.quiet(self.collect)
        self.assertTrue((self.dist / "update-manifest.json").exists())
        self.quiet(self.collect, "--allow-unsigned", environment={}, tool=ad_hoc_tool)
        self.assertFalse((self.dist / "update-manifest.json").exists())
        self.assertTrue((self.dist / release_checks.CHECKSUMS).is_file())

    def test_a_pre_release_takes_the_ad_hoc_image_and_leaves_a_system_out(self):
        (self.dist / release_checks.BUILD_SHA).write_text(SHA + "\n")
        (self.dist / "ad-hoc").mkdir()
        (self.dist / "ad-hoc" / release_checks.BUILD_SHA).write_text(SHA + "\n")
        (self.dist / "ad-hoc" / release_checks.package_name(VERSION, "macos", "aarch64", "dmg")).write_bytes(b"adhoc")
        for architecture in ("x86_64", "aarch64"):
            for extension in ("AppImage", "deb", SERVER_EXTENSION):
                self.package("linux", architecture, extension)
        with self.assertRaises(release_flow.Refused):
            self.quiet(self.collect, "--without", "windows")  # not allowed for a release
        self.quiet(self.collect, "--allow-unsigned", "--without", "windows", tool=ad_hoc_tool)
        self.assertTrue((self.dist / release_checks.package_name(VERSION, "macos", "aarch64", "dmg")).is_file())

    def test_one_linux_architecture_can_be_left_out_and_the_manifest_lists_the_rest(self):
        self.all_packages()
        for extension in ("deb", "AppImage", SERVER_EXTENSION):
            (self.dist / release_checks.package_name(VERSION, "linux", "aarch64", extension)).unlink()
        with self.assertRaises(release_flow.Refused) as caught:
            self.quiet(self.collect)
        self.assertIn("-linux-aarch64.deb is missing", str(caught.exception))
        with self.assertRaises(release_flow.Refused):
            self.quiet(self.collect, "--without", "linux-aarch64")  # a release has every package
        self.quiet(self.collect, "--allow-unsigned", "--without", "linux-aarch64")
        text = (self.dist / "update-manifest.json").read_text()
        offered = {(p["system"], p["architecture"]) for p in manifest.check_payload(manifest.open_envelope(text, KEYS))["packages"]}
        self.assertEqual(offered, {("macos", "aarch64"), ("linux", "x86_64"), ("windows", "x86_64"), ("windows", "aarch64")})

    def test_without_names_a_system_or_one_architecture_of_it(self):
        folder, names = self.dist, lambda *left: release_checks.missing_packages(folder, VERSION, left)
        self.assertEqual(len(names()), 9)
        self.assertEqual(len(names("linux")), 3)
        self.assertEqual(len(names("linux-aarch64")), 6)
        self.assertEqual(len(names("linux-x86_64", "linux-aarch64")), 3)
        self.assertEqual(len(names("linux", "linux-aarch64")), 3)
        self.assertEqual([n for n in names("macos", "windows", "linux-x86_64")], [
            release_checks.package_name(VERSION, "linux", "aarch64", extension)
            for extension in ("deb", "AppImage", SERVER_EXTENSION)])
        self.assertEqual(release_flow.WITHOUT, ("macos", "linux", "windows", "linux-x86_64", "linux-aarch64"))

    def test_the_other_machines_packages_are_copied_in_and_another_version_is_refused(self):
        self.all_packages()
        windows = self.root / "windows"
        windows.mkdir()
        for arch in ("x86_64", "aarch64"):
            name = release_checks.package_name(VERSION, "windows", arch, "exe")
            (self.dist / name).unlink()
            (windows / name).write_bytes(pe(True))
        (windows / "soyeht-0.0.9-windows-x86_64.exe").write_bytes(pe(True))
        (windows / release_checks.BUILD_SHA).write_text(SHA + "\n")
        with self.assertRaises(release_flow.Refused):
            self.quiet(self.collect, "--from", str(windows))
        (windows / "soyeht-0.0.9-windows-x86_64.exe").unlink()
        _, out = self.quiet(self.collect, "--from", str(windows))
        self.assertIn("copied soyeht-", out)
        self.assertEqual(release_checks.missing_packages(self.dist, VERSION), [])

    def test_packages_from_another_commit_or_without_a_commit_are_refused(self):
        self.all_packages()
        windows = self.root / "windows"
        windows.mkdir()
        (windows / release_checks.package_name(VERSION, "windows", "x86_64", "exe")).write_bytes(pe(True))
        with self.assertRaisesRegex(release_flow.Refused, "no BUILD_SHA"):
            self.quiet(self.collect, "--from", str(windows))
        (windows / release_checks.BUILD_SHA).write_text("b" * 40 + "\n")
        with self.assertRaisesRegex(release_flow.Refused, "built from bbbbbbbbb"):
            self.quiet(self.collect, "--from", str(windows))
        (self.dist / release_checks.BUILD_SHA).write_text("c" * 40 + "\n")
        with self.assertRaisesRegex(release_flow.Refused, "built from cccccccc"):
            self.quiet(self.collect)

    def test_the_marker_is_read_from_what_windows_powershell_writes(self):
        windows = self.root / "windows"
        windows.mkdir()
        marker = windows / release_checks.BUILD_SHA
        for data in (SHA.encode() + b"\n", b"\xef\xbb\xbf" + SHA.encode() + b"\r\n", (SHA + "\r\n").encode("utf-16")):
            marker.write_bytes(data)
            self.assertEqual(release_checks.read_build_sha(marker), SHA)
        for data in (b"\xff\xfe\x00", b"\xc3\x28", b"abc\n", b""):
            marker.write_bytes(data)
            with self.assertRaises(release_checks.MarkerError):
                release_checks.read_build_sha(marker)
        self.all_packages()
        (windows / release_checks.package_name(VERSION, "windows", "x86_64", "exe")).write_bytes(pe(True))
        marker.write_bytes((SHA + "\r\n").encode("utf-16"))
        self.quiet(release_flow.gather, self.dist, VERSION, [windows])
        marker.write_bytes(b"\xc3\x28")
        with self.assertRaisesRegex(release_flow.Refused, "not a commit id"):
            release_flow.gather(self.dist, VERSION, [windows])
        (self.dist / release_checks.BUILD_SHA).write_bytes(b"\xff\xfe\x00")
        self.assertIn("build again", release_flow.build_sha_problems(self.dist, probe_for())[0])

    def test_an_ad_hoc_folder_is_tied_to_the_commit_like_any_other(self):
        self.all_packages()
        adhoc = self.dist / "ad-hoc"
        adhoc.mkdir()
        (adhoc / release_checks.package_name(VERSION, "macos", "aarch64", "dmg")).write_bytes(b"adhoc")
        with self.assertRaisesRegex(release_flow.Refused, "ad-hoc has no BUILD_SHA"):
            self.quiet(self.collect, "--allow-unsigned", tool=ad_hoc_tool)
        (adhoc / release_checks.BUILD_SHA).write_text("f" * 40 + "\n")
        with self.assertRaisesRegex(release_flow.Refused, "built from fffffffff"):
            self.quiet(self.collect, "--allow-unsigned", tool=ad_hoc_tool)
        # A folder named ad-hoc anywhere else is not exempt either.
        elsewhere = self.root / "elsewhere" / "ad-hoc"
        elsewhere.mkdir(parents=True)
        (elsewhere / release_checks.package_name(VERSION, "linux", "x86_64", "deb")).write_bytes(b"x")
        with self.assertRaisesRegex(release_flow.Refused, "has no BUILD_SHA"):
            release_flow.gather(self.dist, VERSION, [elsewhere])

    def test_a_package_of_another_version_is_never_collected_or_uploaded(self):
        self.all_packages()
        (self.dist / "soyeht-0.0.9-macos-aarch64.dmg").write_bytes(b"old")
        self.assertNotIn("soyeht-0.0.9-macos-aarch64.dmg", release_flow.package_names(self.dist, VERSION))
        self.assertEqual([p.name for p in release_flow.publish_files(self.dist, VERSION)].count("soyeht-0.0.9-macos-aarch64.dmg"), 0)
        with self.assertRaisesRegex(release_flow.Refused, "another version than"):
            self.quiet(self.collect)

    def test_a_draft_changelog_stops_the_release(self):
        self.all_packages()
        self.write_changelog(DRAFT)
        with self.assertRaises(release_flow.Refused) as caught:
            self.quiet(self.collect)
        self.assertIn("still a draft", str(caught.exception))

    def test_the_sequence_must_be_above_the_one_the_clients_read_now(self):
        self.all_packages()
        sequence = int(time.time()) + 1000
        old, _ = release_manifest.build(self.dist, ENVIRONMENT, "0.0.0", sequence=sequence)
        with self.assertRaises(release_flow.Refused) as caught:
            self.quiet(self.collect, fetch=lambda _address: old)
        self.assertIn(f"--sequence {sequence + 1}", str(caught.exception))
        self.quiet(self.collect, "--last-sequence", str(sequence - 2000))

    def test_the_way_out_of_a_manifest_published_too_high_is_a_sequence_just_above_it(self):
        self.all_packages()
        bad = int(time.time()) + 3 * 86400
        with self.assertRaises(release_flow.Refused):
            self.quiet(self.collect, "--last-sequence", str(bad))
        self.quiet(self.collect, "--last-sequence", str(bad), "--sequence", str(bad + 1))
        text = (self.dist / "update-manifest.json").read_text()
        self.assertEqual(release_manifest.previous_sequence(text, KEYS), bad + 1)

    def test_the_last_published_manifest_is_read_from_the_address_of_the_contract(self):
        asked = []
        options = self.options("collect")
        self.assertIsNone(release_flow.last_published_sequence(options, lambda address: asked.append(address)))
        self.assertEqual(asked, [release_manifest.POLICY["manifest"]["url"]])
        self.assertIsNone(release_flow.last_published_sequence(self.options("collect", "--first-release"), self.fail))
        self.assertEqual(release_flow.last_published_sequence(self.options("collect", "--last-sequence", "9"), self.fail), 9)


class LicenseExceptionTests(FlowCase):
    def test_a_license_exception_that_is_still_in_the_policy_stops_collect_and_publish(self):
        self.all_packages()
        problem = ["zlog is under GPL-3.0-or-later and still has an exception in scripts/third_party/policy.json: remove it"]
        with mock.patch.object(release_checks, "exception_problems", return_value=problem):
            with self.assertRaisesRegex(release_flow.Refused, "still has an exception"):
                self.quiet(self.collect)
            found = release_flow.publish_problems(self.options("publish"), [], probe_for(), lambda _address: None, developer_id_tool)
        self.assertIn(problem[0], found)


class ExceptionProblemTests(unittest.TestCase):
    def test_the_problem_names_each_exception_of_a_policy(self):
        import third_party_licenses as licenses

        policy = licenses.Policy(frozenset(), (), {}, {("zlog", "GPL-3.0-or-later"): "why", ("abc", "AGPL-3.0-only"): "why"})
        lines = release_checks.exception_problems(policy)
        self.assertEqual(len(lines), 2)
        self.assertIn("abc is under AGPL-3.0-only", lines[0])
        self.assertEqual(release_checks.exception_problems(licenses.Policy(frozenset(), (), {}, {})), [])

    def test_an_exception_the_owner_accepted_passes_a_release_and_the_others_do_not(self):
        import third_party_licenses as licenses

        exceptions = {("kit", "LicenseRef-Terms"): "why", ("other", "LicenseRef-Other"): "why"}
        policy = licenses.Policy(frozenset(), (), {}, exceptions, {}, {("kit", "LicenseRef-Terms"): "owner, 2026-11-08"})
        lines = release_checks.exception_problems(policy)
        self.assertEqual(len(lines), 1)
        self.assertIn("other is under LicenseRef-Other", lines[0])

    @staticmethod
    def load(entry):
        import json
        import tempfile
        from pathlib import Path

        import third_party_licenses as licenses

        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "policy.json"
            path.write_text(json.dumps({"allowed": [], "prefer": [], "clarify": {}, "exceptions": [entry]}))
            return licenses.load_policy(path)

    def test_an_acceptance_names_who_from_the_list_and_a_real_date(self):
        import third_party_licenses as licenses

        base = {"package": "kit", "license": "LicenseRef-Terms", "reason": "why"}
        good = self.load({**base, "accepted": {"by": "owner", "date": "2026-11-08"}})
        self.assertEqual(good.accepted, {("kit", "LicenseRef-Terms"): "owner, 2026-11-08"})
        self.assertEqual(licenses.ACCEPTERS, frozenset({"owner"}))
        refused = (
            {"by": "", "date": "2026-11-08"},
            {"by": "somebody", "date": "2026-11-08"},
            {"by": "Owner", "date": "2026-11-08"},
            {"by": "owner", "date": "yesterday"},
            {"by": "owner", "date": "2026-02-30"},
            {"by": "owner", "date": "2026-13-01"},
            {"by": "owner", "date": "2026-1-8"},
            {"by": "owner"},
            "owner",
        )
        for bad in refused:
            with self.subTest(bad=bad), self.assertRaises(licenses.LicenseError):
                self.load({**base, "accepted": bad})
        # An exception with no acceptance is not accepted.
        self.assertEqual(self.load(base).accepted, {})

    def test_a_copyleft_exception_is_never_accepted(self):
        import third_party_licenses as licenses

        accepted = {"by": "owner", "date": "2026-11-08"}
        copyleft = (
            "GPL-3.0-or-later", "AGPL-3.0-only", "LGPL-2.1-only", "MPL-2.0", "EPL-2.0", "CDDL-1.0", "EUPL-1.2",
            "SSPL-1.0", "CC-BY-SA-4.0", "Apache-2.0 AND LGPL-2.1-or-later", "LicenseRef-GPL-note",
        )
        for license in copyleft:
            with self.subTest(license=license), self.assertRaisesRegex(licenses.LicenseError, "copyleft"):
                self.load({"package": "kit", "license": license, "reason": "why", "accepted": accepted})
        for license in ("LicenseRef-ML-Kit-Terms", "LicenseRef-Android-SDK-License", "Apache-2.0", "MIT", "BSD-3-Clause"):
            with self.subTest(license=license):
                self.load({"package": "kit", "license": license, "reason": "why", "accepted": accepted})


class PublishTests(FlowCase):
    def ready(self):
        self.all_packages()
        self.quiet(self.collect)

    def publish(self, *argv, probe=None, fetch=lambda _address: None):
        recorder = Recorder()
        status, out = self.quiet(
            release_flow.publish, self.options("publish", *argv), recorder, probe or probe_for(), fetch, developer_id_tool
        )
        return status, recorder, out

    def test_the_release_is_a_draft_of_the_public_repository_with_the_manifest_last(self):
        self.ready()
        status, recorder, out = self.publish()
        self.assertEqual(status, 0)
        (command,) = recorder.commands
        self.assertEqual(command[:4], ["gh", "release", "create", f"v{VERSION}"])
        self.assertIn("--draft", command)
        self.assertNotIn("--prerelease", command)
        self.assertEqual(command[command.index("--repo") + 1], "soyeht/soyeht")
        self.assertEqual(command[command.index("--target") + 1], SHA)
        self.assertEqual(command[command.index("--title") + 1], f"Soyeht {VERSION}")
        self.assertEqual(Path(command[command.index("--notes-file") + 1]).name, release_checks.NOTES)
        assets = [Path(part).name for part in command if str(self.dist) in part and not part.endswith(".md")]
        self.assertEqual(assets[-2:], [release_checks.CHECKSUMS, "update-manifest.json"])
        self.assertEqual(len(assets), 11)  # nine packages, the checksums and the manifest
        self.assertEqual(sum("-linux-aarch64." in name for name in assets), 3)
        self.assertIn("--draft=false", out)

    def test_a_pre_release_is_marked_and_going_live_is_explicit(self):
        self.ready()
        _, recorder, _ = self.publish("--allow-unsigned")
        self.assertIn("--prerelease", recorder.commands[0])
        _, recorder, out = self.publish("--no-draft")
        self.assertNotIn("--draft", recorder.commands[0])
        self.assertIn("is public", out)

    def test_nothing_goes_out_when_a_part_is_wrong_and_every_reason_is_listed(self):
        self.ready()
        (self.dist / release_checks.package_name(VERSION, "windows", "x86_64", "exe")).write_bytes(pe(False))
        self.write_changelog(DRAFT)
        with self.assertRaises(release_flow.Refused) as caught:
            self.publish(probe=probe_for(release_exists=True, dirty=True, on_main=False))
        text = str(caught.exception)
        for part in ("working tree has changes", "not on origin/main", "does not match SHA256SUMS", "still a draft", "(a draft counts)"):
            self.assertIn(part, text)

    def test_a_manifest_that_lists_other_bytes_than_the_files_is_refused(self):
        self.ready()
        other = self.dist / release_checks.package_name(VERSION, "macos", "aarch64", "dmg")
        other.write_bytes(b"swapped")
        release_checks.write_checksums(self.dist, [*release_flow.package_names(self.dist, VERSION), "update-manifest.json"])
        with self.assertRaises(release_flow.Refused) as caught:
            self.publish()
        self.assertIn("hash or size that is not the file's", str(caught.exception))

    def test_a_manifest_below_the_last_published_is_refused(self):
        self.ready()
        text = (self.dist / "update-manifest.json").read_text()
        sequence = release_manifest.previous_sequence(text, KEYS)
        with self.assertRaises(release_flow.Refused) as caught:
            self.publish("--last-sequence", str(sequence))
        self.assertIn("not above", str(caught.exception))

    def test_the_packages_must_come_from_the_commit_that_is_tagged(self):
        self.ready()
        (self.dist / release_checks.BUILD_SHA).write_text("d" * 40 + "\n")
        with self.assertRaisesRegex(release_flow.Refused, "built from ddddddddd, not from aaaaaaaaa"):
            self.publish()
        (self.dist / release_checks.BUILD_SHA).unlink()
        with self.assertRaisesRegex(release_flow.Refused, "BUILD_SHA is missing"):
            self.publish()

    def test_a_package_of_another_version_added_after_collect_stops_the_publication(self):
        self.ready()
        (self.dist / "soyeht-0.0.9-macos-aarch64.dmg").write_bytes(b"old")
        with self.assertRaisesRegex(release_flow.Refused, "another version than"):
            self.publish()

    def test_a_leftover_draft_is_found_and_so_is_a_gh_that_cannot_list(self):
        self.ready()
        with self.assertRaisesRegex(release_flow.Refused, "a draft counts"):
            self.publish(probe=probe_for(release_exists=True))
        with self.assertRaisesRegex(release_flow.Refused, "cannot list the releases of soyeht/soyeht"):
            self.publish(probe=probe_for(gh_fails=True))
        asked = []
        release_flow.existing_release_problems(f"v{VERSION}", lambda command: asked.append(command) or (0, "[]"))
        self.assertEqual(asked[0][:3], ["gh", "release", "list"])
        self.assertIn("tagName,isDraft", asked[0])

    def test_a_missing_release_folder_is_a_list_of_reasons_not_a_crash(self):
        found = release_flow.publish_problems(
            self.options("publish", "--dist", str(self.root / "nowhere")), [], probe_for(), lambda _a: None, developer_id_tool
        )
        self.assertTrue(any("is missing: run collect" in line for line in found))

    def test_a_dry_run_prints_the_command_and_the_reasons_and_changes_nothing(self):
        self.ready()
        (self.dist / release_checks.NOTES).unlink()
        with mock.patch("subprocess.run", side_effect=AssertionError("a dry run ran a command")):
            status, out = self.quiet(release_flow.publish, self.options("publish", "--dry-run"), None, probe_for(), lambda _a: None, developer_id_tool)
        self.assertEqual(status, 1)
        self.assertIn("would refuse", out)
        self.assertIn("+ gh release create", out)
        self.assertIn(f"--title 'Soyeht {VERSION}'", out, "what is printed can be pasted into a shell")
        self.assertIn("(dry run: not run)", out)

    def test_no_command_the_flow_prints_holds_the_secret_or_creates_a_tag(self):
        self.ready()
        _, recorder, out = self.publish()
        build_recorder = Recorder()
        self.quiet(release_flow.build, self.options("build", "--dry-run"), build_recorder, probe_for(), {**ENVIRONMENT, **HOSTS})
        for command in [*recorder.commands, *build_recorder.commands]:
            self.assertNotEqual(command[:2], ["git", "tag"])
        # What a run sends to a host on its input is as visible as a command line: the recorder keeps both.
        for seen in [*recorder.commands, *recorder.inputs, *build_recorder.commands, *build_recorder.inputs]:
            self.assertNotIn(SECRET, " ".join(seen) if isinstance(seen, list) else str(seen))
        self.assertNotIn("--tag", " ".join(recorder.commands[0]))
        # The real runner prints each command and its input, in a dry run, to the terminal and the log.
        printed = self.quiet(release_flow.build, self.options("build", "--dry-run"), None, probe_for(), {**ENVIRONMENT, **HOSTS})[1]
        printed += self.quiet(release_flow.publish, self.options("publish", "--dry-run"), None, probe_for(), lambda _a: None, developer_id_tool)[1]
        self.assertIn("with this script on its input", printed)
        self.assertNotIn(SECRET, printed)
        self.assertNotIn(SECRET, out)


class BuildTests(FlowCase):
    def build(self, *argv, probe=None, environment=None):
        recorder = Recorder()
        status, out = self.quiet(release_flow.build, self.options("build", *argv), recorder, probe or probe_for(), environment or {})
        return status, recorder, out

    def test_the_mac_package_needs_the_release_flag_unless_it_is_a_pre_release(self):
        _, recorder, _ = self.build("--mac")
        self.assertEqual(recorder.commands[0][:6], ["nice", "-n", "15", "uv", "run", "python"])
        self.assertIn("--release", recorder.commands[0])
        _, recorder, _ = self.build("--mac", "--allow-unsigned")
        self.assertNotIn("--release", recorder.commands[0])

    def test_each_linux_host_gets_the_commit_and_builds_only_inside_soyeht_ci(self):
        status, recorder, _ = self.build("--linux", environment={
            **HOSTS, release_flow.RECEIVE_PACK_VARIABLE: "/nix/git-receive-pack"})
        self.assertEqual(status, 0)
        self.assertEqual(len(recorder.commands), 6)
        for index, (architecture, host) in enumerate((("x86_64", "ci-host"), ("aarch64", "ci-arm"))):
            push, ssh, scp = recorder.commands[3 * index : 3 * index + 3]
            receive_pack = ["--receive-pack=/nix/git-receive-pack"] if architecture == "x86_64" else []
            self.assertEqual(push, ["git", "push", *receive_pack, "--no-verify", f"{host}:soyeht-ci/mirror.git", f"{SHA}:refs/heads/release-{VERSION}-{SHA[:12]}"])
            self.assertEqual(ssh[:4], ["ssh", "-o", "BatchMode=yes", host])
            script = recorder.inputs[3 * index + 1]
            self.assertIn(f'"$HOME/soyeht-ci/release/{SHA}"', script)
            self.assertIn("package_linux_rootless.sh --format all", script)
            self.assertIn(f'git fetch "$HOME/soyeht-ci/mirror.git" {SHA}', script)
            self.assertIn('export PATH="$HOME/soyeht-ci/git/bin:$PATH"', script)
            self.assertIn('export SOYEHT_PACKAGE_BASE="$HOME/soyeht-ci/package-base"', script)
            for line in script.splitlines():
                for place in ("cd ", "worktree add"):
                    if place in line:
                        self.assertTrue("$HOME/soyeht-ci" in line or '"$tree"' in line, line)
            self.assertEqual(scp[3], f"{host}:soyeht-ci/release/{SHA}/dist/soyeht-{VERSION}-linux-{architecture}.*")

    def test_a_linux_host_of_another_architecture_stops_before_it_builds(self):
        for architecture in ("x86_64", "aarch64"):
            script = release_flow.linux_script(VERSION, SHA, architecture)
            check, build = (script.index(text) for text in (f'test "$(uname -m)" = "{architecture}"', "nix-shell"))
            self.assertLess(check, build)
            self.assertIn(f"dist/soyeht-{VERSION}-linux-{architecture}.*", script)

    def test_the_aarch64_packages_are_built_on_their_own_host_and_never_on_the_x86_64_one(self):
        with self.assertRaisesRegex(release_flow.Refused, "no Linux aarch64 build host: pass --linux-aarch64-host or set SOYEHT_RELEASE_LINUX_AARCH64_HOST"):
            self.build("--linux", environment={release_flow.LINUX_HOST_VARIABLE: "ci-host"})
        _, recorder, _ = self.build("--linux", "--linux-aarch64-host", "arm-box", environment={release_flow.LINUX_HOST_VARIABLE: "ci-host"})
        self.assertEqual([c[-2].split(":")[0] for c in recorder.commands if c[0] == "git"], ["ci-host", "arm-box"])
        with self.assertRaises(release_flow.Refused):
            self.build("--linux", "--linux-aarch64-host=-oProxyCommand=x", environment=HOSTS)

    def test_the_first_linux_build_has_a_folder_to_copy_into(self):
        self.dist.rmdir()
        recorder = Recorder()
        copied_into = []
        keep = recorder.must
        recorder.must = lambda command, **options: (
            copied_into.append(self.dist.is_dir()) if command[0] == "scp" else None, keep(command, **options))
        arguments = (probe_for(), {**ENVIRONMENT, **HOSTS})
        self.quiet(release_flow.build, self.options("build", "--linux", "--dry-run"), recorder, *arguments)
        self.assertFalse(self.dist.exists())
        self.quiet(release_flow.build, self.options("build", "--linux"), recorder, *arguments)
        self.assertEqual(copied_into, [False, False, True, True])

    def test_one_architecture_can_be_built_alone(self):
        _, recorder, _ = self.build("--linux", "--linux-arch", "aarch64", environment={AARCH64_HOST_VARIABLE: "ci-arm"})
        self.assertEqual(len(recorder.commands), 3)
        self.assertIn("linux-aarch64.*", recorder.commands[2][3])
        _, recorder, _ = self.build("--linux", "--linux-arch", "x86_64", environment={release_flow.LINUX_HOST_VARIABLE: "ci-host"})
        self.assertIn("linux-x86_64.*", recorder.commands[2][3])

    def test_two_commits_of_one_version_push_to_two_release_branches(self):
        refs = []
        for sha in (SHA, "b" * 40):
            _, recorder, _ = self.build(
                "--linux-arch", "x86_64", probe=probe_for(sha=sha), environment={release_flow.LINUX_HOST_VARIABLE: "ci-host"}
            )
            refs.append(next(command[-1] for command in recorder.commands if command[0] == "git"))
        self.assertEqual(refs, [
            f"{SHA}:refs/heads/release-{VERSION}-{SHA[:12]}",
            f"{'b' * 40}:refs/heads/release-{VERSION}-{'b' * 12}",
        ])
        self.assertNotEqual(refs[0], refs[1])

    def test_there_is_no_built_in_build_host(self):
        with self.assertRaisesRegex(release_flow.Refused, "no Linux build host"):
            self.build("--linux")
        self.build("--mac")  # a build that does not use the host does not ask for one

    def test_the_host_comes_from_the_option_or_the_environment_and_must_be_a_name(self):
        _, recorder, _ = self.build("--linux", environment={**HOSTS, release_flow.LINUX_HOST_VARIABLE: "ci-box"})
        self.assertTrue(recorder.commands[0][-2].startswith("ci-box:"))
        _, recorder, _ = self.build("--linux", "--linux-host", "other", environment=HOSTS)
        self.assertTrue(recorder.commands[0][-2].startswith("other:"))
        with self.assertRaises(release_flow.Refused):
            self.build("--linux", "--linux-host", "x; rm -rf ~", environment=HOSTS)
        for name in ("-oProxyCommand=x", "--upload-pack=x", "-"):
            with self.assertRaises(release_flow.Refused):
                self.build("--linux", f"--linux-host={name}", environment=HOSTS)
        with self.assertRaises(release_flow.Refused):
            release_flow.linux_script(VERSION, "../../etc", "x86_64")
        with self.assertRaises(release_flow.Refused):
            release_flow.linux_script(VERSION, SHA, "riscv64")

    def test_build_records_its_commit_and_a_dry_run_creates_nothing(self):
        fresh = self.root / "fresh"
        options = release_flow.parser().parse_args(["build", "--mac", "--dist", str(fresh)])
        self.quiet(release_flow.build, options, Recorder(), probe_for(), {})
        self.assertEqual((fresh / release_checks.BUILD_SHA).read_text().strip(), SHA)
        dry = self.root / "dry"
        options = release_flow.parser().parse_args(["build", "--mac", "--dry-run", "--dist", str(dry)])
        _, out = self.quiet(release_flow.build, options, Recorder(), probe_for(), {})
        self.assertFalse(dry.exists())
        self.assertIn("would write", out)

    def test_the_commit_is_recorded_after_the_packages_are_built_not_before(self):
        seen = []

        class Watching(Recorder):
            def must(inner, command, **options):
                seen.append((command[0], (self.dist / release_checks.BUILD_SHA).exists()))
                super().must(command, **options)

        self.quiet(release_flow.build, self.options("build", "--mac", "--linux"), Watching(), probe_for(), HOSTS)
        self.assertEqual(seen[0], ("nice", False), "nothing is recorded before the first package is built")
        self.assertTrue(all(recorded for _, recorded in seen[1:]), "it is recorded as soon as one step has built")
        self.assertTrue((self.dist / release_checks.BUILD_SHA).is_file())

    def test_a_host_that_fails_can_be_run_again_alone_after_the_other_one_copied_its_packages(self):
        class Failing(Recorder):
            def must(inner, command, **options):
                super().must(command, **options)
                if command[0] == "scp" and "linux-x86_64" in command[3]:
                    self.package("linux", "x86_64", "deb")  # what the copy brought
                if command[0] == "ssh" and command[3] == "ci-arm":
                    raise release_flow.Refused("ssh failed with status 255")

        with self.assertRaises(release_flow.Refused):
            self.quiet(release_flow.build, self.options("build", "--linux"), Failing(), probe_for(), HOSTS)
        self.assertEqual((self.dist / release_checks.BUILD_SHA).read_text().strip(), SHA)
        status, recorder, _ = self.build("--linux-arch", "aarch64", environment=HOSTS)
        self.assertEqual(status, 0)
        self.assertEqual([c[0] for c in recorder.commands], ["git", "ssh", "scp"])

    def test_one_architecture_implies_linux_and_never_builds_the_mac_package_alone(self):
        _, recorder, _ = self.build("--linux-arch", "aarch64", environment=HOSTS)
        self.assertNotIn("nice", [c[0] for c in recorder.commands])
        _, recorder, _ = self.build("--mac", "--linux-arch", "x86_64", environment=HOSTS)
        self.assertEqual([c[0] for c in recorder.commands], ["nice", "git", "ssh", "scp"])

    def test_a_missing_or_malformed_linux_host_stops_the_build_before_the_mac_package(self):
        for environment, reason in (({}, "no Linux build host"), ({release_flow.LINUX_HOST_VARIABLE: "-oProxyCommand=x"}, "is not a host name")):
            with self.subTest(environment=environment):
                recorder = Recorder()
                with self.assertRaisesRegex(release_flow.Refused, reason):
                    self.quiet(release_flow.build, self.options("build", "--mac", "--linux"), recorder, probe_for(), environment)
                self.assertEqual(recorder.commands, [])

    def test_a_build_also_marks_an_ad_hoc_folder_and_refuses_one_of_another_commit(self):
        adhoc = self.dist / "ad-hoc"
        adhoc.mkdir()
        (adhoc / release_checks.package_name(VERSION, "macos", "aarch64", "dmg")).write_bytes(b"old")
        with self.assertRaisesRegex(release_flow.Refused, "ad-hoc holds packages with no BUILD_SHA"):
            self.build("--linux", environment=HOSTS)
        (adhoc / release_checks.BUILD_SHA).write_text(SHA + "\n")
        self.build("--linux", environment=HOSTS)
        self.assertEqual((adhoc / release_checks.BUILD_SHA).read_text().strip(), SHA)

    def test_packages_left_by_a_build_of_another_commit_stop_a_new_build(self):
        self.all_packages()
        (self.dist / release_checks.BUILD_SHA).write_text("e" * 40 + "\n")
        with self.assertRaisesRegex(release_flow.Refused, "built from another commit"):
            self.build("--mac")
        (self.dist / release_checks.BUILD_SHA).write_text(SHA + "\n")
        self.build("--mac")

    def test_the_windows_command_is_printed_not_run(self):
        _, recorder, out = self.build("--windows")
        self.assertEqual(recorder.commands, [])
        self.assertIn("package_windows.py --require-signature", out)
        self.assertIn("| Out-File -Encoding ascii dist\\BUILD_SHA", out)
        self.assertIn(f"git checkout {SHA}", out)

    def test_a_release_checkout_is_required_and_a_dry_run_only_reports_it(self):
        with self.assertRaises(release_flow.Refused):
            self.build("--mac", probe=probe_for(dirty=True))
        status, recorder, out = self.build("--mac", "--dry-run", probe=probe_for(dirty=True))
        self.assertEqual(status, 1)
        self.assertIn("would refuse", out)
        self.assertEqual(len(recorder.commands), 1)


class SmallPartTests(FlowCase):
    def test_an_authenticode_signature_is_the_certificate_table_of_the_header(self):
        path = self.root / "a.exe"
        path.write_bytes(pe(True))
        self.assertTrue(release_checks.pe_is_signed(path))
        path.write_bytes(pe(False))
        self.assertFalse(release_checks.pe_is_signed(path))
        path.write_bytes(b"not a program")
        self.assertFalse(release_checks.pe_is_signed(path))

    def test_the_mac_image_cannot_be_checked_off_the_mac(self):
        self.all_packages()
        found = release_checks.mac_problems(self.dist, release_flow.package_names(self.dist, VERSION), system="linux")
        self.assertEqual(len(found), 1)
        self.assertIn("collect on the Mac", found[0])

    def test_a_damaged_copy_is_found_by_the_checksum_a_packager_wrote(self):
        name = self.package("macos", "aarch64", "dmg", b"image")
        (self.dist / (name + ".sha256")).write_text(f"{release_checks.sha256_of(self.dist / name)}  {name}\n")
        self.assertEqual(release_checks.sidecar_problems(self.dist), [])
        (self.dist / name).write_bytes(b"damaged")
        self.assertEqual(len(release_checks.sidecar_problems(self.dist)), 1)

    def test_the_repository_is_one_name_in_the_contract_the_homepage_and_the_release_address(self):
        self.assertEqual(release_flow.REPOSITORY, "soyeht/soyeht")
        self.assertEqual(package_common.HOMEPAGE, "https://github.com/" + release_flow.REPOSITORY)
        for address in (release_manifest.POLICY["manifest"]["url"], release_manifest.POLICY["release"]["packageUrl"],
                        release_manifest.POLICY["release"]["notesUrl"], *release_manifest.POLICY["urlPrefixes"]):
            self.assertTrue(address.startswith(package_common.HOMEPAGE + "/"), address)

    def test_a_release_needs_the_wire_contract_it_ships_recorded(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            schema = release.protocol_schema()
            (root / "contracts").mkdir()
            (root / "contracts/protocol.json").write_text(json.dumps(schema))
            self.assertIn("release.py snapshot", "\n".join(SNAPSHOT_PROBLEMS(root)))
            compat.write_snapshot(root, schema, "0.1.0")
            self.assertEqual(SNAPSHOT_PROBLEMS(root), [])
        # The check is part of what a release checkout must pass, for a build as for a publication.
        line = "contracts/released/protocol-v1.json is missing: run `uv run python scripts/release.py snapshot`"
        with mock.patch.object(release, "snapshot_problems", return_value=[line]):
            self.assertIn(line, release_flow.source_problems(probe_for()))


if __name__ == "__main__":
    unittest.main()
