import contextlib
import io
import json
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import package_common
import package_mac
from package_common import PackagingError
from generated_profile import PROFILES
from test_packaging_fixtures import FULL, MACHO, fake_app, result, verify_recorded

ROOT = Path(__file__).resolve().parents[1]


class SizeCeilingTests(unittest.TestCase):
    CEILINGS = {"macos-aarch64.dmg": 1000, "linux-x86_64.deb": None}

    def check(self, name, size):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / name
            path.write_bytes(b"x" * size)
            return package_common.size_problem(path, self.CEILINGS)

    def test_a_package_near_its_ceiling_passes(self):
        self.assertEqual(self.check("soyeht-0.1.0-macos-aarch64.dmg", 1000), (None, None))
        self.assertEqual(self.check("soyeht-1.20.3-macos-aarch64.dmg", 950), (None, None))

    def test_a_version_with_hyphens_still_finds_its_kind(self):
        self.assertEqual(self.check("soyeht-0.2.0-rc.1-macos-aarch64.dmg", 1000), (None, None))
        problem, _ = self.check("soyeht-0.2.0-rc.1-macos-aarch64.dmg", 1001)
        self.assertIn("over its ceiling", problem)

    def test_a_package_over_its_ceiling_is_a_problem(self):
        problem, warning = self.check("soyeht-0.1.0-macos-aarch64.dmg", 1001)
        self.assertIn("over its ceiling", problem)
        self.assertIsNone(warning)

    def test_a_package_far_under_its_ceiling_is_only_a_warning(self):
        problem, warning = self.check("soyeht-0.1.0-macos-aarch64.dmg", 899)
        self.assertIsNone(problem)
        self.assertIn("lower it in scripts/package_sizes.json", warning)

    def test_a_package_with_a_null_ceiling_is_not_checked(self):
        self.assertEqual(self.check("soyeht-0.1.0-linux-x86_64.deb", 10**6), (None, None))

    def test_a_name_that_is_no_kind_of_the_file_is_an_error_not_a_skip(self):
        for name in ("soyeht-0.1.0-macos-arm64.dmg", "soyeht-0.1.0-windows-x86_64.exe", "other-0.1.0-macos-aarch64.dmg"):
            with self.assertRaisesRegex(PackagingError, "not a package kind"):
                self.check(name, 10)

    def test_every_package_the_scripts_make_has_a_line_in_the_file(self):
        recorded = json.loads(package_common.SIZE_CEILINGS.read_text())["ceilings"]
        for kind in ("macos-aarch64.dmg", "linux-x86_64.deb", "linux-aarch64.AppImage", "windows-aarch64.exe"):
            self.assertIn(kind, recorded)


class SizeBeforeSigningTests(unittest.TestCase):
    """The image is measured before it is signed and notarized (the slow and paid part), and the
    finished image once more."""

    def run_package(self, size, ad_hoc, ceiling=1000, problems=(), sign_error=None):
        steps = []
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            sizes = folder / "sizes.json"
            sizes.write_text(json.dumps({"ceilings": {"macos-aarch64.dmg": ceiling}}))

            def make_image(app, destination, scratch):
                destination.parent.mkdir(parents=True, exist_ok=True)
                destination.write_bytes(b"x" * size)
                steps.append("make_image")

            def step(name, result=None):
                return patch.object(package_mac, name, side_effect=lambda *a, **k: steps.append(name) or result)

            def sign_image(*a, **k):
                steps.append("sign_file")
                if sign_error is not None:
                    raise sign_error

            signing = package_mac.Signing() if ad_hoc else package_mac.Signing("Developer ID Application: Example (ABCDE12345)", "ABCDE12345", ("--keychain-profile", "p"))
            options = package_mac.parser().parse_args(["--dist", str(folder / "dist")] + (["--ad-hoc"] if ad_hoc else []))
            with patch.object(package_common, "SIZE_CEILINGS", sizes), \
                    patch.object(package_mac, "resolve_signing", return_value=signing), \
                    patch.object(package_mac, "build_engine", return_value={}), \
                    patch.object(package_mac, "build_app", return_value=folder / "built.app"), \
                    patch.object(package_mac, "assemble", return_value=folder / "Soyeht Next.app"), \
                    patch.object(package_mac, "make_image", side_effect=make_image), \
                    patch.object(package_mac, "write_checksum", return_value="sum") as write, \
                    patch.object(package_mac, "report"), \
                    patch.object(package_mac, "verify_bundle", return_value=[]), \
                    patch.object(package_mac, "verify_image", return_value=list(problems)), \
                    step("thin_libraries"), step("save_symbols"), step("strip_app"), step("sign_bundle"), \
                    step("notarize_and_staple_app"), patch.object(package_mac, "sign_file", side_effect=sign_image), \
                    step("notarize_and_staple_image"):
                self.stderr = io.StringIO()
                try:
                    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(self.stderr):
                        self.status = package_mac.package(options, {})
                except PackagingError as failure:
                    self.checksum_written = write.called
                    self.left = sorted((folder / "dist").rglob("*.dmg*"))
                    return steps, str(failure)
                self.checksum_written = write.called
                self.left = sorted((folder / "dist").rglob("*.dmg*"))
        return steps, None

    def test_an_image_over_its_ceiling_stops_before_it_is_signed_or_notarized(self):
        steps, failure = self.run_package(1001, ad_hoc=False)
        self.assertIn("over its ceiling", failure)
        self.assertEqual(steps[-1], "make_image")
        self.assertNotIn("sign_file", steps)
        self.assertNotIn("notarize_and_staple_image", steps)
        self.assertEqual(self.left, [])  # no unsigned image is left where a release is collected from

    def test_the_signature_and_the_ticket_are_counted_before_they_are_added(self):
        ceiling = package_mac.SIGNATURE_RESERVE + 1000
        steps, failure = self.run_package(1001, ad_hoc=False, ceiling=ceiling)
        self.assertIn("reserved", failure)
        self.assertNotIn("sign_file", steps)
        steps, failure = self.run_package(1001, ad_hoc=True, ceiling=ceiling)  # an ad-hoc image gains nothing
        self.assertIsNone(failure)
        self.assertEqual(steps[-2:], ["make_image", "sign_file"])

    def test_an_image_within_its_ceiling_goes_on_and_is_measured_again_at_the_end(self):
        ceiling = package_mac.SIGNATURE_RESERVE + 1000
        steps, failure = self.run_package(1000, ad_hoc=False, ceiling=ceiling)
        self.assertIsNone(failure)
        self.assertEqual(steps[-3:], ["make_image", "sign_file", "notarize_and_staple_image"])
        self.assertEqual(len(self.left), 1)
        # The finished image is the one that is published: it is checked once more, with no reserve.
        self.assertEqual(self.checks(1000, ceiling), 2)

    def test_an_image_far_under_its_ceiling_is_a_warning_only_when_it_is_signed(self):
        for ad_hoc in (False, True):
            steps, failure = self.run_package(100, ad_hoc=ad_hoc, ceiling=1_000_000)
            self.assertIsNone(failure)
            self.assertEqual("lower it in scripts/package_sizes.json" in self.stderr.getvalue(), not ad_hoc)

    def test_the_run_saves_the_symbols_before_it_strips_and_signs_before_it_notarizes(self):
        steps, failure = self.run_package(100, ad_hoc=False, ceiling=1_000_000)
        self.assertIsNone(failure)
        self.assertEqual(steps, [
            "thin_libraries", "save_symbols", "strip_app", "sign_bundle", "notarize_and_staple_app",
            "make_image", "sign_file", "notarize_and_staple_image",
        ])

    def test_an_ad_hoc_image_over_its_ceiling_still_fails(self):
        _, failure = self.run_package(1001, ad_hoc=True)
        self.assertIn("over its ceiling", failure)

    def test_a_failed_check_or_signing_step_leaves_no_image_or_checksum(self):
        _, failure = self.run_package(100, ad_hoc=True, problems=["bad signature"])
        self.assertIsNone(failure)
        self.assertEqual(self.status, 1)
        self.assertEqual(self.left, [])
        self.assertFalse(self.checksum_written)
        _, failure = self.run_package(100, ad_hoc=False, ceiling=1_000_000, sign_error=PackagingError("sign failed"))
        self.assertIn("sign failed", failure)
        self.assertEqual(self.left, [])
        self.assertFalse(self.checksum_written)

    def checks(self, size, ceiling):
        with patch.object(package_mac, "check_sizes", wraps=package_mac.check_sizes) as counted:
            self.run_package(size, ad_hoc=False, ceiling=ceiling)
        return counted.call_count


class ImageTests(unittest.TestCase):
    def test_the_image_is_lzma_on_an_hfs_plus_volume_with_the_app_and_a_link(self):
        with tempfile.TemporaryDirectory() as temporary:
            scratch = Path(temporary) / "scratch"
            app = Path(temporary) / "Soyeht Next.app"
            app.mkdir()
            calls = []
            with patch.object(package_mac, "run", side_effect=lambda command, **_: calls.append(command)):
                package_mac.make_image(app, Path(temporary) / "out" / "image.dmg", scratch)
            create = next(call for call in calls if call[0] == "hdiutil")
            self.assertEqual(create[create.index("-fs") + 1], "HFS+")
            self.assertEqual(create[create.index("-format") + 1], "ULMO")
            self.assertEqual((scratch / "image" / "Applications").readlink(), Path("/Applications"))


class SigningChoiceTests(unittest.TestCase):
    def test_the_environment_alone_makes_a_developer_id_signing(self):
        signing = package_mac.resolve_signing(FULL)
        self.assertFalse(signing.ad_hoc)
        self.assertTrue(signing.notarizes)
        self.assertEqual(signing.team, "ABCDE12345")

    def test_no_identity_means_an_ad_hoc_build_that_says_so_loudly(self):
        for environment in ({}, {package_mac.TEAM_VARIABLE: "ABCDE12345"}):
            signing = package_mac.resolve_signing(environment)
            self.assertTrue(signing.ad_hoc)
            self.assertFalse(signing.notarizes)
            text = "\n".join(package_mac.banner(signing))
            self.assertIn("AD-HOC", text)
            self.assertIn("NOTARIZATION IS SKIPPED", text)

    def test_ad_hoc_ignores_the_environment_and_release_refuses_to_fall_back(self):
        self.assertTrue(package_mac.resolve_signing(FULL, ad_hoc=True).ad_hoc)
        with self.assertRaisesRegex(PackagingError, "needs .*SOYEHT_MAC_SIGNING_IDENTITY"):
            package_mac.resolve_signing({}, strict=True)
        with self.assertRaisesRegex(PackagingError, "contradict"):
            package_mac.resolve_signing(FULL, ad_hoc=True, strict=True)

    def test_a_release_names_every_missing_variable_and_never_a_value(self):
        environment = {key: value for key, value in FULL.items() if key != package_mac.NOTARY_VARIABLE}
        with self.assertRaises(PackagingError) as caught:
            package_mac.resolve_signing(environment, strict=True)
        message = str(caught.exception)
        self.assertIn(package_mac.NOTARY_VARIABLE, message)
        for variable in (package_mac.IDENTITY_VARIABLE, package_mac.TEAM_VARIABLE):
            self.assertNotIn(environment[variable], message)
        with self.assertRaises(PackagingError) as caught:
            package_mac.resolve_signing({package_mac.IDENTITY_VARIABLE: FULL[package_mac.IDENTITY_VARIABLE]}, strict=True)
        self.assertIn(package_mac.TEAM_VARIABLE, str(caught.exception))
        self.assertIn(package_mac.NOTARY_VARIABLE, str(caught.exception))
        self.assertNotIn(FULL[package_mac.IDENTITY_VARIABLE], str(caught.exception))

    def test_an_identity_needs_its_team_and_must_be_a_developer_id(self):
        identity = {package_mac.IDENTITY_VARIABLE: FULL[package_mac.IDENTITY_VARIABLE]}
        with self.assertRaisesRegex(PackagingError, "TEAM"):
            package_mac.resolve_signing(identity)
        with self.assertRaisesRegex(PackagingError, "ten-character"):
            package_mac.resolve_signing({**FULL, package_mac.TEAM_VARIABLE: "short"})
        with self.assertRaisesRegex(PackagingError, "Developer ID Application"):
            package_mac.resolve_signing(
                {**FULL, package_mac.IDENTITY_VARIABLE: "Apple Development: Example (ABCDE12345)"}
            )
        hashed = {**FULL, package_mac.IDENTITY_VARIABLE: "A" * 40}
        self.assertEqual(package_mac.resolve_signing(hashed).identity, "A" * 40)

    def test_a_signed_build_without_a_notary_profile_warns_that_it_is_not_notarized(self):
        environment = {key: value for key, value in FULL.items() if key != package_mac.NOTARY_VARIABLE}
        text = "\n".join(package_mac.banner(package_mac.resolve_signing(environment)))
        self.assertIn("NOT NOTARIZED", text)


class NotaryCredentialTests(unittest.TestCase):
    def api_key(self, **changes):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        key = Path(folder.name) / "AuthKey_EXAMPLE.p8"
        key.write_text("not a real key")
        key.chmod(0o600)
        environment = {key_name: value for key_name, value in FULL.items() if key_name != package_mac.NOTARY_VARIABLE}
        environment.update({
            package_common.NOTARY_KEY_FILE_VARIABLE: str(key),
            package_common.NOTARY_KEY_ID_VARIABLE: "EXAMPLEKEY1",
            package_common.NOTARY_ISSUER_VARIABLE: "00000000-0000-0000-0000-000000000000",
        })
        environment.update(changes)
        return environment

    def test_an_api_key_from_the_environment_notarizes_without_a_keychain_profile(self):
        environment = self.api_key()
        signing = package_mac.resolve_signing(environment, strict=True)
        self.assertTrue(signing.notarizes)
        self.assertEqual(
            signing.notary,
            ("--key", environment[package_common.NOTARY_KEY_FILE_VARIABLE], "--key-id", "EXAMPLEKEY1",
             "--issuer", "00000000-0000-0000-0000-000000000000"),
        )

    def test_the_profile_wins_when_both_are_set(self):
        signing = package_mac.resolve_signing({**self.api_key(), package_mac.NOTARY_VARIABLE: "example-profile"})
        self.assertEqual(signing.notary, ("--keychain-profile", "example-profile"))

    def test_a_half_set_api_key_names_what_is_missing(self):
        environment = self.api_key()
        del environment[package_common.NOTARY_ISSUER_VARIABLE]
        with self.assertRaisesRegex(PackagingError, package_common.NOTARY_ISSUER_VARIABLE):
            package_mac.resolve_signing(environment)
        with self.assertRaisesRegex(PackagingError, "does not name a file"):
            package_mac.resolve_signing(self.api_key(**{package_common.NOTARY_KEY_FILE_VARIABLE: "/nonexistent/key.p8"}))

    def test_a_notary_key_that_other_users_can_read_is_refused(self):
        environment = self.api_key()
        key = Path(environment[package_common.NOTARY_KEY_FILE_VARIABLE])
        key.chmod(0o640)
        with self.assertRaisesRegex(PackagingError, "chmod 600"):
            package_mac.resolve_signing(environment)
        key.chmod(0o600)
        self.assertTrue(package_mac.resolve_signing(environment).notarizes)

    def test_a_release_without_any_notary_credential_is_refused(self):
        environment = {key: value for key, value in FULL.items() if key != package_mac.NOTARY_VARIABLE}
        with self.assertRaisesRegex(PackagingError, package_common.NOTARY_KEY_FILE_VARIABLE):
            package_mac.resolve_signing(environment, strict=True)

    def test_notarytool_gets_the_credentials_of_the_signing_and_none_is_printed(self):
        signing = package_mac.resolve_signing(self.api_key())
        calls = []

        def fake_run(command, **_):
            calls.append(command)
            return result('{"status": "Accepted", "id": "x"}')

        with patch.object(package_common.subprocess, "run", fake_run), contextlib.redirect_stdout(io.StringIO()) as printed:
            package_mac.notarize(Path("a.dmg"), signing)
        self.assertEqual(calls[0][:3], ["xcrun", "notarytool", "submit"])
        self.assertEqual(calls[0][calls[0].index("--key") + 1], signing.notary[1])
        self.assertEqual(calls[0][calls[0].index("--key-id") + 1], "EXAMPLEKEY1")
        self.assertNotIn("--keychain-profile", calls[0])
        line = printed.getvalue()
        self.assertTrue(line.startswith("+ xcrun notarytool submit a.dmg"), line)
        for secret in signing.secrets:
            self.assertNotIn(secret, line)
        self.assertIn(package_common.REDACTED, line)


class NamesAndOutputTests(unittest.TestCase):
    def test_an_ad_hoc_build_can_never_land_beside_the_release(self):
        dist = Path("dist")
        self.assertEqual(package_mac.output_directory(package_mac.Signing(), dist), dist / "ad-hoc")
        self.assertEqual(package_mac.output_directory(package_mac.resolve_signing(FULL), dist), dist)

    def test_the_app_is_built_with_the_production_identity_and_the_contracts_version(self):
        made = package_mac.release.current()
        settings = package_mac.xcode_settings(made)
        self.assertEqual(settings["SOYEHT_APP_BUNDLE_ID"], PROFILES["prod"]["appIds"]["macos"])
        self.assertEqual(settings["MARKETING_VERSION"], str(made.version))
        self.assertEqual(settings["CURRENT_PROJECT_VERSION"], str(made.build_number()))
        self.assertEqual(settings["SOYEHT_PRODUCT_NAME"], package_mac.PRODUCT_NAME)
        self.assertNotIn("PRODUCT_NAME", settings, "a global product name renames every package target")
        self.assertEqual(settings["ARCHS"], "arm64")
        self.assertEqual(settings["CODE_SIGNING_ALLOWED"], "NO", "the script signs, not Xcode")


class SigningCallTests(unittest.TestCase):
    def test_every_call_asks_for_the_hardened_runtime(self):
        for signing in (package_mac.Signing(), package_mac.resolve_signing(FULL)):
            command = package_mac.codesign_command(Path("x"), signing)
            self.assertEqual(command[command.index("--options") + 1], "runtime")

    def test_a_developer_id_call_has_a_secure_timestamp_and_an_ad_hoc_call_none(self):
        signed = package_mac.codesign_command(Path("x"), package_mac.resolve_signing(FULL))
        self.assertIn("--timestamp", signed)
        self.assertEqual(signed[signed.index("--sign") + 1], FULL[package_mac.IDENTITY_VARIABLE])
        adhoc = package_mac.codesign_command(Path("x"), package_mac.Signing())
        self.assertIn("--timestamp=none", adhoc)
        self.assertEqual(adhoc[adhoc.index("--sign") + 1], "-")

    def test_nested_code_is_found_deepest_first_without_the_main_executable_or_links(self):
        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            found = package_mac.nested_code(app)
            names = [path.name for path in found]
            self.assertNotIn("Soyeht Next", names)
            self.assertNotIn("link", names)
            self.assertNotIn("default.metallib", names)
            self.assertLess(names.index("Inner"), names.index("Inner.framework"))
            self.assertEqual(
                set(names), {"Inner", "Inner.framework", "soyeht", "soyeht-avatar-build", "soyeht-engine", "soyeht-mcp", "soyeht-powerd", "soyeht-ptyd"}
            )

    def test_a_universal_library_is_thinned_to_arm64_and_one_without_it_stops_the_run(self):
        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            calls = []

            def answer(command, **_):
                calls.append([str(part) for part in command])
                archs = "x86_64 arm64 arm64e" if Path(command[-1]).name == "Inner" else "arm64"
                return result(archs)

            def thin(command, **_):
                if "-thin" in command:
                    Path(command[-1]).write_bytes(MACHO)
                return answer(command)

            with patch.object(package_mac, "run", side_effect=thin):
                package_mac.thin_libraries(app)
            thinned = [call for call in calls if "-thin" in call]
            self.assertEqual(len(thinned), 1)
            self.assertTrue(thinned[0][-3].endswith("Inner"))
            self.assertFalse((app / "Contents/Frameworks/Inner.framework/Versions/A/Inner.thin").exists())
            only_intel = result("x86_64")
            with patch.object(package_mac, "run", return_value=only_intel):
                with self.assertRaisesRegex(PackagingError, "no arm64 slice"):
                    package_mac.thin_libraries(app)

    def test_the_symbols_are_zipped_from_the_app_executable_and_only_it_is_stripped(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = fake_app(root)
            calls = []
            with patch.object(package_mac, "run", side_effect=lambda command, **_: calls.append([str(c) for c in command])):
                package_mac.save_symbols(app, root / "dist/symbols/soyeht-0.1.0-macos-aarch64.dSYM.zip")
                package_mac.strip_app(app)
        self.assertEqual(calls[0][:2], ["dsymutil", str(app / "Contents/MacOS/Soyeht Next")])
        self.assertEqual(calls[1][:3], ["ditto", "-c", "-k"])
        self.assertEqual(calls[1][-1], str(root / "dist/symbols/soyeht-0.1.0-macos-aarch64.dSYM.zip"))
        self.assertEqual(calls[2], ["strip", "-u", "-r", str(app / "Contents/MacOS/Soyeht Next")])
        self.assertEqual(len(calls), 3, "the Rust programs are stripped by their profile, not here")

    def test_the_programs_are_signed_under_their_identifiers_then_the_bundle_with_its_entitlements(self):
        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            calls = []
            masks = []
            signing = package_mac.resolve_signing(FULL)
            with patch.object(package_mac, "run", side_effect=lambda command, **keywords: calls.append(command) or masks.append(keywords.get("mask"))):
                package_mac.sign_bundle(app, signing)
        self.assertEqual(masks, [signing.secrets] * len(calls), "the certificate's name is never printed")
        signed = [Path(command[-1]) for command in calls]
        self.assertEqual(signed[-1], app, "the bundle is signed last")
        identifier = {Path(c[-1]).name: c[c.index("--identifier") + 1] for c in calls if "--identifier" in c}
        self.assertEqual(identifier["soyeht-engine"], "com.soyeht.next.engine")
        self.assertEqual(identifier["soyeht-ptyd"], "com.soyeht.next.ptyd")
        self.assertEqual(identifier["soyeht"], "com.soyeht.next.cli")
        self.assertEqual(identifier["soyeht-mcp"], "com.soyeht.next.mcp")
        self.assertNotIn("--deep", [part for command in calls for part in command])
        entitled = [Path(c[-1]).name for c in calls if "--entitlements" in c]
        self.assertEqual(
            entitled, ["soyeht-avatar-build", "Soyeht Next.app"],
            "the program that loads the ONNX Runtime and the app carry entitlements, no other",
        )
        library_program = next(c for c in calls if Path(c[-1]).name == "soyeht-avatar-build")
        self.assertEqual(
            Path(library_program[library_program.index("--entitlements") + 1]), package_mac.LIBRARY_PROGRAM_ENTITLEMENTS_FILE
        )
        self.assertEqual(identifier["soyeht-avatar-build"], "com.soyeht.next.avatar-build")

    def test_the_license_documents_are_in_the_resources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = fake_app(root)
            programs = {name: root / name for name in ("soyeht-engine",)}
            programs["soyeht-engine"].write_bytes(MACHO)
            with patch.object(package_mac, "run", side_effect=lambda command, **_: shutil.copytree(command[1], command[2])):
                staged = package_mac.assemble(app, programs, root / "out/Soyeht Next.app")
            for name in package_common.LICENSE_DOCUMENTS:
                self.assertEqual((staged / "Contents/Resources" / name).read_bytes(), (package_common.ROOT / name).read_bytes())
            self.assertIn(b"Rust crates", (staged / "Contents/Resources/THIRD-PARTY-NOTICES.txt").read_bytes())

    def test_a_program_that_is_missing_stops_the_assembly(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            app = fake_app(root)
            with patch.object(package_mac, "run"):
                with self.assertRaisesRegex(PackagingError, "build the engine first"):
                    package_mac.assemble(app, {"soyeht-engine": root / "absent"}, root / "out/Soyeht Next.app")


class CheckTests(unittest.TestCase):
    DETAILS = (
        "Executable=/x\nIdentifier=com.soyeht.next.engine\nFormat=Mach-O thin (arm64)\n"
        "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=2+0 location=embedded\n"
        "TeamIdentifier=ABCDE12345\n"
    )

    def test_a_signature_is_checked_for_identifier_team_and_runtime(self):
        self.assertEqual(
            package_mac.check_signature(self.DETAILS, identifier="com.soyeht.next.engine", team="ABCDE12345"), []
        )
        wrong = package_mac.check_signature(self.DETAILS, identifier="other", team="ZZZZZ99999")
        self.assertEqual(len(wrong), 2)
        plain = self.DETAILS.replace("0x10000(runtime)", "0x0(none)")
        self.assertEqual(package_mac.check_signature(plain), ["hardened runtime is off"])

    def test_an_ad_hoc_signature_has_no_team_to_check(self):
        details = self.DETAILS.replace("0x10000(runtime)", "0x10002(adhoc,runtime)").replace(
            "ABCDE12345", "not set"
        )
        self.assertEqual(package_mac.check_signature(details, identifier="com.soyeht.next.engine"), [])

    def test_an_answer_with_no_signature_line_never_passes_the_runtime_check(self):
        for details in ("", "code object is not signed at all\n"):
            self.assertEqual(package_mac.check_signature(details), ["no signature was found"])
        self.assertEqual(package_mac.check_signature("", runtime=False), [])

    def test_every_item_inside_the_bundle_is_checked_for_runtime_and_team(self):
        signed = self.DETAILS.replace("com.soyeht.next.engine", "x")
        unsigned = signed.replace("0x10000(runtime)", "0x0(none)")

        def details(path):
            return unsigned if Path(path).name == "Inner" else signed

        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            problems = verify_recorded(app, package_mac.resolve_signing(FULL), details)
        text = "\n".join(problems)
        self.assertIn("Inner: hardened runtime is off", text)
        self.assertIn("Frameworks/Inner.framework", text.replace("Contents/", ""), "a bundle is checked too")
        self.assertIn("soyeht-engine: identifier is not com.soyeht.next.engine", text)

    def test_the_power_helper_plist_must_name_the_profile_and_the_program_in_the_bundle(self):
        from test_packaging_fixtures import write_daemon_plist

        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            self.assertEqual(package_mac.daemon_plist_problems(app), [])
            plist = next((app / package_mac.DAEMONS_FOLDER).glob("*.plist"))
            changed = plistlib.loads(plist.read_bytes())
            changed["ProgramArguments"][-1] = "example.engine"
            plist.write_bytes(plistlib.dumps(changed))
            self.assertEqual(len(package_mac.daemon_plist_problems(app)), 1)
            write_daemon_plist(app)
            (app / "Contents/MacOS/soyeht-powerd").unlink()
            self.assertEqual(len(package_mac.daemon_plist_problems(app)), 1)
            (app / package_mac.DAEMONS_FOLDER / "extra.plist").write_bytes(b"")
            self.assertEqual(len(package_mac.daemon_plist_problems(app)), 1, "one plist, and the profile's")

    def test_the_project_script_writes_the_plist_the_check_accepts(self):
        label = package_mac.PROFILE["powerdLabel"]
        self.assertEqual(label, f"{package_mac.PROFILE['launchdPrefix']}.powerd")
        self.assertEqual(package_mac.xcode_settings(package_mac.release.current())["SOYEHT_POWERD_LABEL"], label)
        script = package_mac.ROOT / "apps/mac/powerd-plist.sh"
        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            for old in (app / package_mac.DAEMONS_FOLDER).iterdir():
                old.unlink()
            environment = {
                **os.environ,
                "SOYEHT_POWERD_LABEL": label,
                "PRODUCT_BUNDLE_IDENTIFIER": package_mac.APP_ID,
                "TARGET_BUILD_DIR": str(app.parent),
                "CONTENTS_FOLDER_PATH": f"{app.name}/Contents",
            }
            subprocess.run(["/bin/sh", script], check=True, env=environment)
            self.assertEqual(package_mac.daemon_plist_problems(app), [])

    def test_the_bundle_info_must_match_the_contract_and_the_production_identity(self):
        made = package_mac.release.current()
        with tempfile.TemporaryDirectory() as temporary:
            app = Path(temporary) / "A.app"
            (app / "Contents").mkdir(parents=True)
            good = {
                "CFBundleIdentifier": package_mac.APP_ID,
                "CFBundleShortVersionString": str(made.version),
                "CFBundleVersion": str(made.build_number()),
            }
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps(good))
            self.assertEqual(package_mac.check_info(app, made), [])
            bad = {**good, "CFBundleIdentifier": "com.soyeht.next.dev.mac", "CFBundleVersion": "1"}
            (app / "Contents/Info.plist").write_bytes(plistlib.dumps(bad))
            self.assertEqual(len(package_mac.check_info(app, made)), 2)

    def test_a_notary_verdict_that_is_not_json_is_an_empty_answer(self):
        self.assertEqual(package_mac.parse_verdict("not json"), {})
        self.assertEqual(package_mac.parse_verdict("[1]"), {})
        self.assertEqual(package_mac.parse_verdict(json.dumps({"status": "Accepted"})), {"status": "Accepted"})

    def test_a_rejected_notarization_stops_the_run_and_prints_the_log(self):
        signing = package_mac.resolve_signing(FULL)
        answers = [
            result(json.dumps({"id": "abc", "status": "Invalid"})),
            result("the log"),
        ]
        with patch.object(package_mac, "run", side_effect=answers) as run:
            with self.assertRaisesRegex(PackagingError, "was not accepted: Invalid"):
                package_mac.notarize(Path("a.zip"), signing)
        self.assertIn("abc", run.call_args_list[1].args[0])


class SharedHelperTests(unittest.TestCase):
    def test_the_checksum_file_reads_back_with_shasum(self):
        with tempfile.TemporaryDirectory() as temporary:
            image = Path(temporary) / "a.dmg"
            image.write_bytes(b"abc")
            checksum = package_common.write_checksum(image)
            self.assertEqual(checksum.name, "a.dmg.sha256")
            self.assertEqual(
                checksum.read_text(),
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  a.dmg\n",
            )

    def test_remove_outputs_deletes_the_package_and_its_checksum(self):
        with tempfile.TemporaryDirectory() as temporary:
            image = Path(temporary) / "a.dmg"
            image.write_bytes(b"abc")
            checksum = package_common.write_checksum(image)
            package_common.remove_outputs([image])
            self.assertFalse(image.exists())
            self.assertFalse(checksum.exists())
            package_common.remove_outputs([image])  # already gone

    def test_a_failed_command_names_itself_and_what_it_said(self):
        with self.assertRaisesRegex(PackagingError, "status 3"):
            package_common.run([sys.executable, "-c", "import sys; sys.exit(3)"])


class EntitlementTests(unittest.TestCase):
    def assert_exactly_the_entitlements_the_adr_justifies(self, file, expected):
        entitlements = plistlib.loads(file.read_bytes())
        self.assertEqual(set(entitlements), expected)
        self.assertTrue(all(value is True for value in entitlements.values()))
        adr = (ROOT / "docs/adr/0120-mac-release-packaging-and-the-bundled-services.md").read_text()
        for name in entitlements:
            self.assertIn(name, adr)

    def test_the_app_asks_for_exactly_the_entitlements_the_adr_justifies(self):
        self.assert_exactly_the_entitlements_the_adr_justifies(package_mac.ENTITLEMENTS, package_mac.EXPECTED_APP_ENTITLEMENTS)

    def test_the_program_that_loads_the_onnx_runtime_has_the_one_entitlement_the_adr_justifies(self):
        self.assert_exactly_the_entitlements_the_adr_justifies(
            package_mac.LIBRARY_PROGRAM_ENTITLEMENTS_FILE, package_mac.EXPECTED_LIBRARY_PROGRAM_ENTITLEMENTS
        )

    def test_a_bundle_is_checked_for_exactly_that_entitlement_on_exactly_that_program(self):
        with tempfile.TemporaryDirectory() as temporary:
            app = fake_app(Path(temporary))
            signing = package_mac.Signing()
            wanted = package_mac.EXPECTED_LIBRARY_PROGRAM_ENTITLEMENTS

            def found(path):
                return wanted if Path(path).name == "soyeht-avatar-build" else set()

            def problems(entitled):
                with patch.object(package_mac, "run"), patch.object(package_mac, "entitlements_of", side_effect=entitled), \
                        patch.object(package_mac, "signature_details", return_value=""), patch.object(package_mac, "check_signature", return_value=[]), \
                        patch.object(package_mac, "check_info", return_value=[]), patch.object(package_mac, "check_architecture", return_value=[]):
                    return [p for p in package_mac.verify_bundle(app, signing, None) if "entitlements" in p and "app entitlements" not in p]

            def app_or_found(path):
                return package_mac.EXPECTED_APP_ENTITLEMENTS if Path(path) == app else found(path)

            self.assertEqual(problems(app_or_found), [])
            # The program lacks it, or another program has it.
            self.assertTrue(problems(lambda p: package_mac.EXPECTED_APP_ENTITLEMENTS if Path(p) == app else set()))
            self.assertTrue(problems(lambda p: app_or_found(p) | ({"x"} if Path(p).name == "soyeht" else set())))

    def test_the_dev_and_the_production_app_share_one_entitlements_file(self):
        project = (ROOT / "apps/mac/SoyehtMac.xcodeproj/project.pbxproj").read_text()
        self.assertEqual(project.count('"CODE_SIGN_ENTITLEMENTS" = "Soyeht.entitlements";'), 2)
        self.assertEqual(package_mac.ENTITLEMENTS, ROOT / "apps/mac/Soyeht.entitlements")
        dev = PROFILES["dev"]["displayNames"]["macApp"]
        self.assertEqual(project.count(f'"SOYEHT_PRODUCT_NAME" = "{dev}";'), 2)

    def test_the_microphone_text_the_entitlement_serves_is_in_the_app(self):
        info = plistlib.loads((ROOT / "apps/mac/Resources/Info.plist").read_bytes())
        self.assertIn("NSMicrophoneUsageDescription", info)


if __name__ == "__main__":
    unittest.main()
