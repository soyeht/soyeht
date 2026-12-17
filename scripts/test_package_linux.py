import hashlib
import io
import json
import lzma
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import xml.etree.ElementTree as ElementTree
from pathlib import Path
from unittest.mock import patch

import package_linux as package
from generated_profile import PROFILES

APP_RUN = package.PACKAGING / "AppRun"


def fake_programs(directory, content=b"program"):
    """One file per shipped program, standing in for the release build."""
    programs = {}
    for name in package.ENGINE_PROGRAMS + package.DESKTOP_PROGRAMS:
        path = directory / name
        path.write_bytes(content + name.encode())
        programs[name] = path
    return programs


def make_plan(programs, arch="x86_64", revision=0):
    return package.Plan("0.1.0", revision, arch, 1_700_000_000, programs)


def read_ar(data):
    """The members of an `ar` archive as {name: bytes}, checking the header of each."""
    assert data.startswith(b"!<arch>\n")
    members, position = {}, 8
    while position < len(data):
        header = data[position : position + 60]
        assert header[58:60] == b"`\n"
        size = int(header[48:58])
        members[header[:16].decode().strip()] = data[position + 60 : position + 60 + size]
        position += 60 + size + size % 2
    return members


def read_tar(data):
    return tarfile.open(fileobj=io.BytesIO(lzma.decompress(data)))


class InspectionTests(unittest.TestCase):
    def test_the_newest_glibc_symbol_version_is_the_floor(self):
        data = b"\0GLIBC_2.17\0GLIBC_2.34\0GLIBC_2.5\0GLIBC_PRIVATE\0GLIBCXX_3.4.30\0"
        self.assertEqual(package.glibc_floor(data), (2, 34))
        self.assertEqual(package.glibc_floor(b"static"), ())

    def test_the_linked_libraries_are_read_from_readelf(self):
        text = (
            " 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]\n"
            " 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]\n"
            " 0x000000000000000e (SONAME)             Library soname: [x.so]\n"
        )
        self.assertEqual(package.linked_libraries(text), ["libgcc_s.so.1", "libc.so.6"])

    def test_a_build_above_the_limit_is_refused_unless_any_is_allowed(self):
        package.check_glibc((2, 35), "2.35")
        package.check_glibc((2, 43), "any")
        with self.assertRaisesRegex(package.PackagingError, "glibc 2.43, above 2.35"):
            package.check_glibc((2, 43), "2.35")

    def test_a_library_nobody_declared_stops_the_build(self):
        with tempfile.TemporaryDirectory() as folder:
            programs = fake_programs(Path(folder))
            shown = subprocess.CompletedProcess([], 0, "(NEEDED) Shared library: [libsurprise.so.9]\n")
            with patch.object(package.subprocess, "run", return_value=shown):
                with self.assertRaisesRegex(package.PackagingError, "libsurprise.so.9"):
                    package.inspect_programs(programs)

    def test_dependencies_name_the_floor_and_what_the_window_loads(self):
        depends, recommends = package.dependencies((2, 35), {"libc.so.6", "libgcc_s.so.1"})
        self.assertTrue(depends.startswith("libc6 (>= 2.35), libgcc-s1, "))
        for needed in package.LOADED_REQUIRED:
            self.assertIn(needed, depends)
        self.assertIn("libwebkit2gtk-4.1-0", recommends)
        self.assertNotIn("libwebkit2gtk-4.1-0", depends)

    def test_the_sound_library_of_the_voice_is_a_dependency_under_both_of_its_package_names(self):
        depends, _ = package.dependencies((2, 35), {"libc.so.6", "libasound.so.2"})
        names = [name.strip() for name in depends.split(", ")]
        self.assertIn("libasound2t64 | libasound2", names)


class NamesTests(unittest.TestCase):
    def test_artifacts_are_named_after_the_version_and_the_architecture(self):
        plan = make_plan({}, arch="aarch64")
        out = Path("dist")
        self.assertEqual(plan.artifact(out, "deb").name, "soyeht-0.1.0-linux-aarch64.deb")
        self.assertEqual(plan.artifact(out, "AppImage").name, "soyeht-0.1.0-linux-aarch64.AppImage")
        self.assertEqual(plan.deb_arch, "arm64")
        self.assertEqual(make_plan({}).deb_arch, "amd64")

    def test_a_second_upload_of_a_version_sorts_after_the_first(self):
        self.assertEqual(make_plan({}).deb_version, "0.1.0")
        self.assertEqual(make_plan({}, revision=2).deb_version, "0.1.0-2")


class RootlessBuildTests(unittest.TestCase):
    """The job count of scripts/package_linux_rootless.sh, sourced so the build does not run."""

    script = Path(__file__).resolve().parent / "package_linux_rootless.sh"

    def default_jobs(self, cpus, memory_kb):
        program = f'source "{self.script}"; default_jobs {cpus} {memory_kb}'
        result = subprocess.run(["bash", "-c", program], capture_output=True, text=True, check=True)
        return int(result.stdout)

    def test_the_cpu_count_bounds_the_jobs(self):
        self.assertEqual(self.default_jobs(2, 64 * 1024 * 1024), 2)

    def test_half_the_memory_in_gb_bounds_the_jobs(self):
        self.assertEqual(self.default_jobs(8, 8 * 1024 * 1024), 4)
        self.assertEqual(self.default_jobs(16, 8 * 1024 * 1024), 4)

    def test_a_small_host_still_builds_with_one_job(self):
        self.assertEqual(self.default_jobs(4, 1024 * 1024), 1)
        self.assertEqual(self.default_jobs(1, 0), 1)


class ShippedFilesTests(unittest.TestCase):
    def test_the_launcher_entry_starts_a_program_on_the_path_and_names_the_window(self):
        text = (package.PACKAGING / f"{package.APPLICATION_ID}.desktop").read_text()
        fields = dict(line.split("=", 1) for line in text.splitlines() if "=" in line and line[0] != "#")
        self.assertIn(fields["Exec"], package.ON_PATH)
        self.assertEqual(fields["StartupWMClass"], package.APPLICATION_ID)
        self.assertEqual(fields["Icon"], "soyeht")

    def test_the_metainfo_matches_the_application_id_and_gets_the_release_line(self):
        template = (package.PACKAGING / f"{package.APPLICATION_ID}.metainfo.xml").read_text()
        text = package.metainfo_text(template, make_plan({}))
        root = ElementTree.fromstring(text)
        self.assertEqual(root.findtext("id"), package.APPLICATION_ID)
        self.assertEqual(root.find("launchable").text, f"{package.APPLICATION_ID}.desktop")
        release = root.find("releases/release")
        self.assertEqual(release.attrib, {"version": "0.1.0", "date": "2023-11-14"})
        self.assertNotIn("0.1.0", template, "the version comes from contracts/release.json only")

    def test_a_template_without_the_marker_is_refused(self):
        with self.assertRaises(package.PackagingError):
            package.metainfo_text("<component/>", make_plan({}))

    def test_the_maintainer_scripts_are_valid_shell(self):
        scripts = [APP_RUN, package.PACKAGING / "deb/prerm", package.PACKAGING / "deb/refresh-caches"]
        for script in scripts:
            subprocess.run(["sh", "-n", str(script)], check=True)

    def test_the_folder_the_launcher_writes_is_named_after_the_production_data_directory(self):
        folder = PROFILES[package.PROFILE_NAME]["dataDirectory"]["linux"] + "-appimage"
        self.assertIn(f"/{folder}\n", APP_RUN.read_text())


class DebTests(unittest.TestCase):
    def build(self, directory, content=b"program", revision=0):
        programs = fake_programs(directory, content)
        plan = make_plan(programs, revision=revision)
        out = directory / "out"
        out.mkdir(exist_ok=True)
        path = package.build_deb(plan, (2, 35), {"libc.so.6", "libgcc_s.so.1"}, out)
        return path, out

    def test_the_archive_has_the_three_members_dpkg_reads(self):
        with tempfile.TemporaryDirectory() as folder:
            path, _ = self.build(Path(folder))
            self.assertEqual(path.name, "soyeht-0.1.0-linux-x86_64.deb")
            members = read_ar(path.read_bytes())
            self.assertEqual(list(members), ["debian-binary", "control.tar.xz", "data.tar.xz"])
            self.assertEqual(members["debian-binary"], b"2.0\n")

    def test_the_programs_sit_in_one_folder_and_two_of_them_are_on_the_path(self):
        with tempfile.TemporaryDirectory() as folder:
            path, _ = self.build(Path(folder))
            data = read_tar(read_ar(path.read_bytes())["data.tar.xz"])
            names = {member.name: member for member in data.getmembers()}
            for program in package.ENGINE_PROGRAMS + package.DESKTOP_PROGRAMS:
                member = names[f"./usr/lib/soyeht/{program}"]
                self.assertEqual(member.mode, 0o755)
            for program in package.ON_PATH:
                link = names[f"./usr/bin/{program}"]
                self.assertTrue(link.issym())
                self.assertEqual(link.linkname, f"../lib/soyeht/{program}")
            self.assertNotIn("./usr/bin/soyeht-engine", names)
            for needed in (
                "./usr/share/applications/com.soyeht.next.desktop",
                "./usr/share/metainfo/com.soyeht.next.metainfo.xml",
                "./usr/share/icons/hicolor/256x256/apps/soyeht.png",
                "./usr/share/doc/soyeht/copyright",
            ):
                self.assertIn(needed, names)
            self.assertTrue(all(m.uid == 0 and m.gid == 0 and m.uname == "root" for m in names.values()))
            self.assertTrue(all(m.mtime == 1_700_000_000 for m in names.values()))

    def test_the_control_file_declares_the_package_honestly(self):
        with tempfile.TemporaryDirectory() as folder:
            path, _ = self.build(Path(folder), revision=1)
            control = read_tar(read_ar(path.read_bytes())["control.tar.xz"])
            fields = dict(
                line.split(": ", 1)
                for line in control.extractfile("./control").read().decode().splitlines()
                if re.match(r"[A-Z][A-Za-z-]*: ", line)
            )
            self.assertEqual(fields["Package"], "soyeht")
            self.assertEqual(fields["Version"], "0.1.0-1")
            self.assertEqual(fields["Architecture"], "amd64")
            self.assertIn("libc6 (>= 2.35)", fields["Depends"])
            self.assertIn("libvulkan1", fields["Depends"])
            self.assertIn("curl", [name.strip() for name in fields["Depends"].split(",")])
            self.assertIn("libgtk-3-0t64 | libgtk-3-0", fields["Recommends"])
            recommended = [name.strip() for name in fields["Recommends"].split(",")]
            for tool in ("git", "nodejs", "npm"):
                self.assertIn(tool, recommended)
                self.assertNotIn(tool, fields["Depends"])
            self.assertGreater(int(fields["Installed-Size"]), 0)
            for script in ("postinst", "postrm", "prerm"):
                self.assertEqual(control.getmember(f"./{script}").mode, 0o755)

    def test_the_checksums_match_the_installed_files(self):
        with tempfile.TemporaryDirectory() as folder:
            path, _ = self.build(Path(folder))
            members = read_ar(path.read_bytes())
            data, control = read_tar(members["data.tar.xz"]), read_tar(members["control.tar.xz"])
            listed = dict(
                reversed(line.split("  ", 1)) for line in control.extractfile("./md5sums").read().decode().splitlines()
            )
            for name, digest in listed.items():
                content = data.extractfile("./" + name).read()
                self.assertEqual(hashlib.md5(content).hexdigest(), digest)
            self.assertIn("usr/lib/soyeht/soyeht-engine", listed)
            self.assertNotIn("usr/bin/soyeht", listed)

    def test_one_commit_builds_the_same_bytes_twice(self):
        with tempfile.TemporaryDirectory() as folder:
            first, _ = self.build(Path(folder))
            data = first.read_bytes()
            second, _ = self.build(Path(folder))
            self.assertEqual(data, second.read_bytes())

    def test_staging_leaves_nothing_behind(self):
        with tempfile.TemporaryDirectory() as folder:
            _, out = self.build(Path(folder))
            self.assertEqual([p.name for p in out.iterdir()], ["soyeht-0.1.0-linux-x86_64.deb"])


class StagingTests(unittest.TestCase):
    def test_modes_do_not_depend_on_the_builders_umask(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            plan = make_plan(fake_programs(directory))
            previous = os.umask(0o077)
            self.addCleanup(os.umask, previous)
            for stage, name in ((package.stage_deb, "deb"), (package.stage_appimage, "image")):
                root = directory / name
                stage(root, plan)
                folders = [root, *(p for p in root.rglob("*") if p.is_dir() and not p.is_symlink())]
                self.assertTrue(all(p.stat().st_mode & 0o777 == 0o755 for p in folders), name)
                files = [p for p in root.rglob("*") if p.is_file() and not p.is_symlink()]
                self.assertTrue(all(p.stat().st_mode & 0o044 == 0o044 for p in files), name)

    def test_both_formats_carry_the_license_documents_and_the_privacy_texts(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            plan = make_plan(fake_programs(directory))
            for stage, name in ((package.stage_deb, "deb"), (package.stage_appimage, "image")):
                root = directory / name
                stage(root, plan)
                shipped = root / "usr/share/doc/soyeht"
                for document in (*package.LICENSE_DOCUMENTS, "PRIVACY.md"):
                    self.assertEqual((shipped / document).read_bytes(), (package.ROOT / document).read_bytes(), (name, document))
                # What the voice does with the microphone, with the models on the device and with a
                # cloud provider, in the words the installers show.
                voice = (shipped / "PRIVACY-VOICE.txt").read_text()
                for said in ("What the microphone is for", "On-device models send nothing", "What a cloud provider receives"):
                    self.assertIn(said, voice, name)

    def test_the_debian_copyright_file_points_at_the_third_party_notices(self):
        text = package.copyright_text()
        self.assertIn("/usr/share/doc/soyeht/THIRD-PARTY-NOTICES.txt", text)
        self.assertIn("Apache-2.0", text)
        paragraphs = text.strip().split("\n\n")
        self.assertTrue(any(p.startswith("License: see-notices\n ") for p in paragraphs), "a standalone License paragraph")

    def test_relative_targets_become_absolute(self):
        self.assertTrue(Path(package.absolute("target")).is_absolute())
        self.assertIsNone(package.absolute(None))


class AppImageTests(unittest.TestCase):
    def test_the_staged_image_has_the_entry_point_the_icon_and_a_build_id(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            plan = make_plan(fake_programs(directory))
            root = directory / "AppDir"
            package.stage_appimage(root, plan)
            self.assertTrue(os.access(root / "AppRun", os.X_OK))
            self.assertTrue((root / "com.soyeht.next.desktop").is_file())
            self.assertEqual(os.readlink(root / ".DirIcon"), "soyeht.png")
            self.assertTrue((root / "usr/lib/soyeht/soyeht-desktop").is_file())
            self.assertEqual((root / "usr/lib/soyeht/BUILD_ID").read_text(), package.build_id(plan))

    def test_the_build_id_changes_with_the_programs_and_nothing_else(self):
        with tempfile.TemporaryDirectory() as folder:
            directory = Path(folder)
            plan = make_plan(fake_programs(directory))
            first = package.build_id(plan)
            self.assertEqual(first, package.build_id(plan))
            plan = make_plan(fake_programs(directory, b"another build"))
            self.assertNotEqual(first, package.build_id(plan))
            self.assertTrue(first.startswith("0.1.0+"))

    def test_the_runtime_is_checked_against_its_pinned_hash(self):
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder) / "runtime"
            runtime.write_bytes(b"not the runtime")
            with self.assertRaisesRegex(package.PackagingError, "not the pinned runtime"):
                package.runtime_file("x86_64", str(runtime), Path(folder))

    def test_a_download_is_checked_before_it_is_kept(self):
        class Response(io.BytesIO):
            def __enter__(self):
                return self

            def __exit__(self, *arguments):
                return False

        with tempfile.TemporaryDirectory() as folder:
            cache = Path(folder) / "cache"
            with patch.object(package.urllib.request, "urlopen", return_value=Response(b"tampered")):
                with self.assertRaisesRegex(package.PackagingError, "not the pinned one"):
                    package.runtime_file("x86_64", None, cache)
            self.assertEqual(list(cache.iterdir()), [], "nothing unverified stays in the cache")
            body = b"the runtime"
            with patch.dict(package.ARCHITECTURES, {"x86_64": ("amd64", hashlib.sha256(body).hexdigest())}):
                with patch.object(package.urllib.request, "urlopen", return_value=Response(body)):
                    kept = package.runtime_file("x86_64", None, cache)
            self.assertEqual(kept, cache / "runtime-x86_64")
            self.assertEqual(kept.read_bytes(), body)
            self.assertEqual([p.name for p in cache.iterdir()], ["runtime-x86_64"])


class LauncherTests(unittest.TestCase):
    """AppRun, run for real against a stand-in image whose programs print how they were started."""

    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.appdir = self.root / "mount"
        self.image("one")

    def image(self, build, soyeht_status=0):
        folder = self.appdir / "usr/lib/soyeht"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "BUILD_ID").write_text(build + "\n")
        for name in ("soyeht-desktop", "soyeht-engine"):
            program = folder / name
            program.write_text(f'#!/bin/sh\necho "{name} $0 $*"\n')
            program.chmod(0o755)
        command = folder / "soyeht"
        command.write_text(f'#!/bin/sh\necho "soyeht $0 $*"\nexit {soyeht_status}\n')
        command.chmod(0o755)

    def run_launcher(self, *arguments, path=None, os_release=None, display=None):
        environment = {
            "PATH": path or os.environ["PATH"],
            "HOME": str(self.home),
            "APPDIR": str(self.appdir),
            "XDG_DATA_HOME": str(self.home / "data"),
        }
        if display:
            environment["DISPLAY"] = display
        launcher = APP_RUN
        if os_release:
            # The launcher reads one file to know the distribution, and nothing in it can be pointed
            # elsewhere: a test runs a copy of it that reads the file the test wrote.
            text = APP_RUN.read_text()
            self.assertIn("os_release=/etc/os-release\n", text)
            launcher = self.root / "AppRun-for-test"
            launcher.write_text(text.replace("os_release=/etc/os-release\n", f"os_release={os_release}\n"))
        return subprocess.run(
            ["sh", str(launcher), *arguments], env=environment, capture_output=True, text=True
        )

    @property
    def programs(self):
        return self.home / "data/soyeht-next-appimage/programs"

    def test_the_window_runs_from_a_folder_that_never_moves(self):
        result = self.run_launcher()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), f"soyeht-desktop {self.programs}/soyeht-desktop")
        self.assertNotIn(str(self.appdir), result.stdout)

    def test_the_command_line_runs_from_the_same_folder_with_its_arguments(self):
        result = self.run_launcher("soyeht", "service", "status")
        self.assertEqual(result.stdout.strip(), f"soyeht {self.programs}/soyeht service status")

    def test_a_second_run_of_the_same_build_copies_nothing(self):
        self.run_launcher()
        marker = self.programs / "soyeht-engine"
        before = marker.stat().st_ino
        self.run_launcher()
        self.assertEqual(marker.stat().st_ino, before)

    def test_a_new_build_replaces_the_copy_and_leaves_no_leftovers(self):
        self.run_launcher()
        self.image("two")
        (self.appdir / "usr/lib/soyeht/soyeht-engine").write_text('#!/bin/sh\necho "engine two"\n')
        self.run_launcher()
        self.assertEqual((self.programs / "BUILD_ID").read_text(), "two\n")
        self.assertIn("engine two", (self.programs / "soyeht-engine").read_text())
        leftovers = [p.name for p in self.programs.parent.iterdir() if p.name != "programs"]
        self.assertNotIn("programs.old", " ".join(leftovers))
        self.assertFalse([name for name in leftovers if name.startswith("programs.")])
        self.assertFalse(list(self.programs.glob("programs*")), "no folder nested by a swap")

    @unittest.skipUnless(shutil.which("flock"), "the launcher cleans leftovers only under flock")
    def test_leftovers_of_a_launch_that_was_killed_are_removed(self):
        self.run_launcher()
        self.image("two")
        (self.programs.parent / "programs.new.99").mkdir()
        (self.programs.parent / "programs.old.99").mkdir()
        self.run_launcher()
        self.assertEqual(sorted(p.name for p in self.programs.parent.iterdir() if p.name != ".lock"), ["programs"])

    def test_uninstall_removes_the_copied_programs_only_when_it_succeeded(self):
        self.run_launcher()
        result = self.run_launcher("soyeht", "uninstall")
        self.assertEqual(result.returncode, 0)
        self.assertFalse(self.programs.parent.exists())
        self.image("one", soyeht_status=3)
        result = self.run_launcher("soyeht", "uninstall", "--delete-data")
        self.assertEqual(result.returncode, 3)
        self.assertTrue(self.programs.exists())

    def without_the_sound_library(self, release_text=None):
        """A `ldd` that reports the window's sound library as missing, ahead of the real one."""
        tools = self.root / "tools"
        tools.mkdir(exist_ok=True)
        ldd = tools / "ldd"
        ldd.write_text(f"#!/bin/sh\necho \"$LC_ALL\" > '{self.root}/ldd-language'\necho '\tlibasound.so.2 => not found'\n")
        ldd.chmod(0o755)
        for dialog in ("zenity", "kdialog", "notify-send"):
            tool = tools / dialog
            tool.write_text(f"#!/bin/sh\nprintf '%s\\n' \"$*\" > '{self.root}/{dialog}-said'\n")
            tool.chmod(0o755)
        release = None
        if release_text is not None:
            release = self.root / "os-release"
            release.write_text(release_text)
        return {"path": f"{tools}:{os.environ['PATH']}", "os_release": release}

    def test_a_missing_sound_library_is_said_with_the_package_before_the_window_is_started(self):
        result = self.run_launcher(**self.without_the_sound_library('ID=ubuntu\nID_LIKE=debian\n'))
        self.assertEqual(result.returncode, 1)
        self.assertNotIn("soyeht-desktop", result.stdout, "the window was not started")
        self.assertIn("sound library", result.stderr)
        self.assertIn("sudo apt install libasound2t64", result.stderr)

    def test_the_package_to_install_follows_the_distribution(self):
        for release, command in (
            ("ID=fedora\n", "sudo dnf install alsa-lib"),
            ('ID=endeavouros\nID_LIKE="arch"\n', "sudo pacman -S alsa-lib"),
            ('ID=pop\nID_LIKE="ubuntu debian"\n', "sudo apt install libasound2t64"),
            ("ID=somethingelse\n", "libasound.so.2) with your package manager"),
        ):
            result = self.run_launcher(**self.without_the_sound_library(release))
            self.assertIn(command, result.stderr, release)

    def test_openSUSE_and_a_missing_os_release_get_their_own_hint(self):
        for release, command in (
            ('ID="opensuse-tumbleweed"\nID_LIKE="suse opensuse"\n', "sudo zypper install libasound2"),
            ('ID=opensuse-leap\nID_LIKE="suse opensuse"\n', "sudo zypper install libasound2"),
        ):
            result = self.run_launcher(**self.without_the_sound_library(release))
            self.assertIn(command, result.stderr, release)
        missing = self.without_the_sound_library()
        missing["os_release"] = self.root / "no-such-file"
        result = self.run_launcher(**missing)
        self.assertEqual(result.returncode, 1)
        self.assertIn("libasound.so.2) with your package manager", result.stderr)

    def test_the_library_is_looked_for_in_the_c_locale_and_the_message_does_not_depend_on_it(self):
        self.run_launcher(**self.without_the_sound_library('ID=fedora\n'))
        self.assertEqual((self.root / "ldd-language").read_text().strip(), "C")

    def test_a_session_with_a_screen_gets_a_dialog_and_one_without_gets_only_the_terminal(self):
        screen = self.run_launcher(display=":0", **self.without_the_sound_library('ID=fedora\n'))
        said = (self.root / "zenity-said").read_text()
        self.assertIn("--error", said)
        self.assertIn("sudo dnf install alsa-lib", said)
        self.assertEqual(screen.returncode, 1)
        for dialog in ("zenity", "kdialog", "notify-send"):
            (self.root / f"{dialog}-said").unlink(missing_ok=True)
        self.run_launcher(**self.without_the_sound_library('ID=fedora\n'))
        for dialog in ("zenity", "kdialog", "notify-send"):
            self.assertFalse((self.root / f"{dialog}-said").exists(), dialog)

    def test_the_command_line_does_not_ask_for_the_sound_library(self):
        result = self.run_launcher("soyeht", "service", "status", **self.without_the_sound_library())
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_window_whose_libraries_are_all_there_starts(self):
        result = self.run_launcher()
        self.assertEqual(result.returncode, 0)
        self.assertIn("soyeht-desktop", result.stdout)

    def test_the_folder_is_the_persons_alone(self):
        self.run_launcher()
        self.assertEqual(self.programs.parent.stat().st_mode & 0o777, 0o700)


def engine_programs():
    """The programs the engine crates build for a person (the binaries of `engine/*/Cargo.toml`
    that are not test helpers): a crate's own name when it has a `src/main.rs`, each `[[bin]]`
    whose source is not under `tests/`, and the files of `src/bin`."""
    import tomllib

    import package_common

    found = set()
    for manifest in sorted((package_common.ROOT / "engine").glob("*/Cargo.toml")):
        crate = manifest.parent
        declared = tomllib.loads(manifest.read_text(encoding="utf-8"))
        bins = declared.get("bin", [])
        if (crate / "src/main.rs").exists() and not any(b["path"] == "src/main.rs" for b in bins):
            found.add(declared["package"]["name"])
        found.update(b["name"] for b in bins if not b["path"].startswith("tests/"))
        found.update(path.stem for path in (crate / "src/bin").glob("*.rs"))
    return found


class EveryProgramTheEngineBuildsShipsTests(unittest.TestCase):
    """A program the engine or the command line starts beside itself (`soyeht-avatar-build`, ADR 0166)
    must be in every package, or the feature answers `build_program_missing` on that system. The
    lists the packagers hold are typed by hand, so this reads the manifests."""

    # The Windows service host runs the engine and the supervisor for the login tasks (ADR 0114);
    # launchd and systemd do that on the other systems.
    WINDOWS_ONLY = {"soyeht-service-host"}

    def test_the_manifests_name_the_programs_this_test_expects(self):
        self.assertEqual(
            engine_programs(),
            {"soyeht", "soyeht-engine", "soyeht-ptyd", "soyeht-mcp", "soyeht-avatar-build"} | self.WINDOWS_ONLY,
        )

    def test_the_linux_packages_ship_each_of_them(self):
        self.assertEqual(set(package.ENGINE_PROGRAMS), engine_programs() - self.WINDOWS_ONLY)

    def test_the_windows_installer_ships_each_of_them(self):
        import package_windows

        self.assertEqual(set(package_windows.ENGINE_PROGRAMS), engine_programs())

    def test_the_mac_bundle_ships_each_of_them(self):
        import package_mac

        self.assertEqual({name for name, _ in package_mac.PROGRAMS}, engine_programs() - self.WINDOWS_ONLY)


class ResearchToolsDoNotShipTests(unittest.TestCase):
    """The screen recorder (docs/research/terminal-screen-recorder.md) is an example of
    soyeht-client, which `cargo build` never builds, and no packager names it."""

    def test_no_packager_lists_it_or_asks_cargo_for_examples(self):
        import package_common
        import package_mac
        import package_windows

        listed = {
            *package.ENGINE_PROGRAMS,
            *package.DESKTOP_PROGRAMS,
            *package_windows.ENGINE_PROGRAMS,
            *package_windows.DESKTOP_PROGRAMS,
            *package_common.ENGINE_PACKAGES,
            *(name for name, _ in package_mac.PROGRAMS),
        }
        self.assertNotIn("screen_recorder", listed)
        for source in ("package_common.py", "package_mac.py", "package_linux.py",
                       "package_windows.py", "release_flow.py"):
            text = (package_common.ROOT / "scripts" / source).read_text(encoding="utf-8")
            for forbidden in ("--example", "--all-targets", "screen_recorder"):
                self.assertNotIn(forbidden, text, f"{source} mentions {forbidden}")


if __name__ == "__main__":
    unittest.main()


class ServerArchiveTests(unittest.TestCase):
    """The archive for a machine with no screen, and the installer inside it (contract 22)."""

    installer = package.SERVER_INSTALLER

    def build(self, directory, content=b"program"):
        programs = fake_programs(directory, content)
        out = directory / "out"
        out.mkdir(exist_ok=True)
        return package.build_server(make_plan(programs), out)

    def test_the_archive_is_named_like_a_package_and_unpacks_into_one_folder(self):
        with tempfile.TemporaryDirectory() as folder:
            path = self.build(Path(folder))
            self.assertEqual(path.name, "soyeht-0.1.0-linux-x86_64.server.tar.xz")
            names = {m.name: m for m in read_tar(path.read_bytes()).getmembers()}
            top = "./soyeht-server-0.1.0-linux-x86_64"
            # No "." member: unpacked in a person's home, it would set that folder's mode and time.
            self.assertNotIn(".", names)
            self.assertNotIn("./", names)
            self.assertTrue(all(n.startswith(top) for n in names), sorted(names))
            self.assertEqual(names[f"{top}/install.sh"].mode, 0o755)
            for program in package.SERVER_PROGRAMS:
                self.assertEqual(names[f"{top}/programs/{program}"].mode, 0o755)
            for document in package.LICENSE_DOCUMENTS:
                self.assertIn(f"{top}/{document}", names)
            self.assertTrue(all(m.uid == 0 and m.uname == "root" and m.mtime == 1_700_000_000 for m in names.values()))

    def test_the_window_and_the_avatar_build_stay_out_and_the_archive_is_reproducible(self):
        with tempfile.TemporaryDirectory() as folder:
            path = self.build(Path(folder))
            first = path.read_bytes()
            listed = " ".join(m.name for m in read_tar(first).getmembers())
            for left_out in ("soyeht-desktop", "soyeht-avatar-build", ".desktop", "icons"):
                self.assertNotIn(left_out, listed)
            self.assertEqual(self.build(Path(folder)).read_bytes(), first)
            self.assertEqual([p.name for p in (Path(folder) / "out").iterdir()], [path.name])

    def test_a_server_build_needs_only_the_engines_programs(self):
        with tempfile.TemporaryDirectory() as folder:
            for name in package.SERVER_PROGRAMS:
                (Path(folder) / "release").mkdir(exist_ok=True)
                (Path(folder) / "release" / name).write_bytes(b"x")
            found = package.built_programs(folder, None, server_only=True)
            self.assertEqual(sorted(found), sorted(package.SERVER_PROGRAMS))
            with self.assertRaisesRegex(package.PackagingError, "soyeht-avatar-build is missing"):
                package.built_programs(folder, folder)

    def test_the_server_archive_is_a_release_package_the_update_manifest_never_offers(self):
        import release_checks
        import release_manifest
        from package_common import size_ceiling

        for architecture in ("x86_64", "aarch64"):
            self.assertIn(("linux", architecture, package.SERVER_EXTENSION), release_checks.REQUIRED)
        with tempfile.TemporaryDirectory() as folder:
            name = f"soyeht-0.1.0-linux-x86_64.{package.SERVER_EXTENSION}"
            image = "soyeht-0.1.0-linux-x86_64.AppImage"
            for file in (name, image):
                (Path(folder) / file).write_bytes(b"archive")
            self.assertTrue(release_manifest.PACKAGE.fullmatch(name))
            offered = release_manifest.package_files(Path(folder), "0.1.0")
            self.assertEqual({key: path.name for key, path in offered.items()}, {("linux", "x86_64"): image})
            self.assertEqual(size_ceiling(name, {"linux-x86_64.deb": 3, "linux-x86_64.server.tar.xz": 5})[1], 5)

    def test_the_installer_is_valid_shell_and_names_the_contracts_linger_command(self):
        subprocess.run(["sh", "-n", str(self.installer)], check=True)
        policy = json.loads((package.ROOT / "contracts/protocol.json").read_text())
        command = policy["x-clientPolicy"]["texts"]["machineLingerCommand"]
        self.assertIn(command, self.installer.read_text())


class ServerInstallTests(unittest.TestCase):
    """`install.sh` run as a person would, with stand-in programs that record how they were called."""

    program = '#!/bin/sh\necho "$0 $*" >> "$RECORD"\n'

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.unpacked = self.folder / "soyeht-server"
        (self.unpacked / "programs").mkdir(parents=True)
        shutil.copy(package.SERVER_INSTALLER, self.unpacked / "install.sh")
        for name in package.SERVER_PROGRAMS:
            self.stub(name, self.program)
        self.home = self.folder / "home"
        self.home.mkdir()
        self.record = self.folder / "record"
        # The tools the installer calls, and no `loginctl`: a test never changes the lingering of the
        # account that runs it.
        self.tools = self.folder / "tools"
        self.tools.mkdir()
        for tool in ("sh", "cp", "chmod", "mv", "ln", "mkdir", "basename", "dirname", "id", "uname", "grep", "rm"):
            (self.tools / tool).symlink_to(shutil.which(tool))

    def stub(self, name, text):
        """A program of the archive, executable as the packager makes it."""
        path = self.unpacked / "programs" / name
        path.write_text(text)
        path.chmod(0o755)

    def install(self, *arguments, path=None):
        environment = {"HOME": str(self.home), "RECORD": str(self.record), "PATH": path or str(self.tools)}
        return subprocess.run(
            ["sh", str(self.unpacked / "install.sh"), *arguments], capture_output=True, text=True, env=environment
        )

    def recorded(self):
        return self.record.read_text().splitlines() if self.record.exists() else []

    def test_it_copies_the_programs_links_soyeht_and_registers_the_login_services(self):
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        programs = self.home / ".local/lib/soyeht-next"
        for name in package.SERVER_PROGRAMS:
            self.assertTrue(os.access(programs / name, os.X_OK))
        link = self.home / ".local/bin/soyeht"
        self.assertEqual(os.readlink(link), "../lib/soyeht-next/soyeht")
        self.assertEqual(
            [line.split(" ", 1)[1] for line in self.recorded()],
            ["version", "version", f"service install --programs {programs}"],
        )
        self.assertEqual([p.name for p in programs.iterdir() if p.name.startswith(".")], [])

    def test_no_service_registers_nothing_and_a_prefix_moves_everything(self):
        prefix = self.folder / "opt"
        self.assertEqual(self.install("--no-service", "--prefix", str(prefix)).returncode, 0)
        self.assertTrue((prefix / "lib/soyeht-next/soyeht-engine").is_file())
        self.assertEqual([line.split(" ", 1)[1] for line in self.recorded()], ["version", "version"])
        self.assertFalse((self.home / ".local").exists())

    def test_a_second_run_replaces_the_programs(self):
        self.install("--no-service")
        self.stub("soyeht-engine", self.program + "# new\n")
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertIn("# new", (self.home / ".local/lib/soyeht-next/soyeht-engine").read_text())

    def test_it_refuses_a_relative_prefix_an_unknown_option_and_a_bare_script(self):
        for arguments in (("--prefix", "here"), ("--prefix",), ("--root",)):
            self.assertEqual(self.install(*arguments).returncode, 1, arguments)
        shutil.rmtree(self.unpacked / "programs")
        self.assertIn("unpack the whole archive", self.install().stderr)
        self.assertEqual(self.recorded(), [])

    def test_it_refuses_to_run_as_root(self):
        (self.tools / "id").unlink()
        (self.tools / "id").write_text('#!/bin/sh\n[ "$1" = -u ] && echo 0 || echo root\n')
        (self.tools / "id").chmod(0o755)
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("not as root", result.stderr)
        self.assertEqual(self.recorded(), [])
        self.assertFalse((self.home / ".local").exists())

    def test_a_stale_new_link_is_replaced_and_a_folder_where_the_link_goes_is_not_filled(self):
        bin_folder = self.home / ".local/bin"
        bin_folder.mkdir(parents=True)
        # What an install killed half way leaves: a link to a folder under the name the next one uses.
        (bin_folder / ".soyeht.new").symlink_to(self.folder)
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertEqual(os.readlink(bin_folder / "soyeht"), "../lib/soyeht-next/soyeht")
        self.assertEqual(list(self.folder.glob("soyeht")), [])
        self.assertFalse(os.path.lexists(bin_folder / ".soyeht.new"))
        (bin_folder / "soyeht").unlink()
        (bin_folder / "soyeht").mkdir()
        result = self.install("--no-service")
        self.assertEqual(result.returncode, 1)
        self.assertIn("is a folder", result.stderr)
        self.assertEqual(list((bin_folder / "soyeht").iterdir()), [])

    def test_a_program_that_does_not_start_stops_the_install_before_it_registers_anything(self):
        self.stub("soyeht", "#!/bin/sh\nexit 127\n")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("do not run on this machine", result.stderr)
        self.assertEqual(self.recorded(), [])

    def test_a_second_run_that_cannot_start_leaves_the_first_install_whole(self):
        self.assertEqual(self.install().returncode, 0)
        programs = self.home / ".local/lib/soyeht-next"
        before = {path.name: path.read_text() for path in programs.iterdir()}
        link = self.home / ".local/bin/soyeht"
        for name in package.SERVER_PROGRAMS:
            self.stub(name, "#!/bin/sh\nexit 126\n")
        result = self.install()
        self.assertEqual(result.returncode, 1)
        self.assertIn("nothing was changed", result.stderr)
        self.assertEqual({path.name: path.read_text() for path in programs.iterdir()}, before)
        self.assertEqual(os.readlink(link), "../lib/soyeht-next/soyeht")
        self.assertTrue(os.access(link, os.X_OK))

    def test_an_upgrade_says_how_to_restart_the_services_and_a_first_install_does_not(self):
        self.assertNotIn("Upgrade", self.install().stdout)
        self.assertIn("service stop && soyeht service start", self.install().stdout)
        self.assertEqual([p.name for p in (self.home / ".local/bin").iterdir()], ["soyeht"])

    @unittest.skipUnless(sys.platform.startswith("linux"), "the lingering of an account is a systemd rule")
    def test_an_account_that_cannot_linger_is_told_the_command_and_the_install_goes_on(self):
        tools = self.tools
        (tools / "loginctl").write_text('#!/bin/sh\necho "$@" >> "$(dirname "$0")/calls"\n[ "$1" = show-user ] && echo Linger=no\n[ "$1" = enable-linger ] && exit 1\nexit 0\n')
        (tools / "loginctl").chmod(0o755)
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('sudo loginctl enable-linger "$USER"', result.stderr)
        self.assertIn("--no-ask-password", (tools / "calls").read_text())
        (tools / "calls").unlink()
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertFalse((tools / "calls").exists())  # nothing registered, so no lingering asked for
