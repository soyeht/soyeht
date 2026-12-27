"""The server archive for a machine with no screen, the installer inside it and the uninstaller the
installer keeps (contract 22). `test_package_linux.py` imports these cases and runs them."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import package_linux as package
from test_packaging_fixtures import fake_programs, make_plan, read_tar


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
            self.assertTrue(all(n.startswith(top) for n in names), sorted(names))
            self.assertEqual(names[f"{top}/install.sh"].mode, 0o755)
            self.assertEqual(names[f"{top}/programs/uninstall.sh"].mode, 0o755)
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

    program = '#!/bin/sh\necho "$0 $*" >> "$RECORD"\n[ "$3" != uninstall ] || echo \'{"dataDeleted": false}\'\n'

    def setUp(self):
        self.folder = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder)
        self.unpacked = self.folder / "soyeht-server"
        (self.unpacked / "programs").mkdir(parents=True)
        shutil.copy(package.SERVER_INSTALLER, self.unpacked / "install.sh")
        shutil.copy(package.SERVER_UNINSTALLER, self.unpacked / "programs" / "uninstall.sh")
        for name in package.SERVER_PROGRAMS:
            self.stub(name, self.program)
        self.home = self.folder / "home"
        self.home.mkdir()
        self.record = self.folder / "record"
        # The tools the installer calls, and no `loginctl`: a test never changes the lingering of the
        # account that runs it.
        self.tools = self.folder / "tools"
        self.tools.mkdir()
        for tool in ("sh", "cp", "chmod", "mv", "ln", "mkdir", "basename", "dirname", "id", "uname", "grep", "rm", "rmdir", "sed", "readlink"):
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
        self.assertEqual(
            sorted(p.name for p in programs.iterdir() if p.name.startswith(".")), [".made-bin", ".made-lib", ".made-prefix"]
        )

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
        (self.tools / "id").write_text("#!/bin/sh\necho 0\n")
        (self.tools / "id").chmod(0o755)
        self.assertIn("not as root", self.install().stderr)
        self.assertEqual(self.recorded(), [])

    def test_a_stale_new_link_is_replaced_and_a_folder_where_the_link_goes_is_not_filled(self):
        bin_folder = self.home / ".local/bin"
        bin_folder.mkdir(parents=True)
        (bin_folder / ".soyeht.new").symlink_to(self.folder)  # what an install killed half way leaves
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertEqual(os.readlink(bin_folder / "soyeht"), "../lib/soyeht-next/soyeht")
        self.assertEqual([p.name for p in bin_folder.iterdir()], ["soyeht"])
        (bin_folder / "soyeht").unlink()
        (bin_folder / "soyeht").mkdir()
        self.assertIn("is a folder", self.install("--no-service").stderr)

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

    def uninstall(self, *arguments):
        environment = {"HOME": str(self.home), "RECORD": str(self.record), "PATH": str(self.tools)}
        script = self.home / ".local/lib/soyeht-next/uninstall.sh"
        return subprocess.run(["sh", str(script), *arguments], capture_output=True, text=True, env=environment)

    def test_uninstall_removes_the_services_the_programs_and_the_link_and_keeps_the_data(self):
        self.assertEqual(self.install("--no-service").returncode, 0)
        data = self.home / ".local/share/soyeht-next"
        data.mkdir(parents=True)
        result = self.uninstall()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.recorded()[-1].split(" ", 1)[1], "--profile prod uninstall")
        self.assertFalse((self.home / ".local/lib/soyeht-next").exists())
        self.assertFalse(os.path.lexists(self.home / ".local/bin/soyeht"))
        self.assertTrue(data.is_dir())
        self.assertIn("data was kept", result.stdout)

    def test_uninstall_takes_away_the_folders_the_install_made_and_only_those(self):
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertEqual(self.install("--no-service").returncode, 0)  # an upgrade forgets nothing
        self.assertEqual(self.uninstall().returncode, 0)
        self.assertFalse((self.home / ".local").exists())
        # A folder that was there stays, empty or not, and so does a made one that holds something.
        (self.home / ".local/bin").mkdir(parents=True)
        self.assertEqual(self.install("--no-service").returncode, 0)
        (self.home / ".local/lib/other").write_text("x")
        self.assertEqual(self.uninstall().returncode, 0)
        self.assertTrue((self.home / ".local/bin").is_dir())
        self.assertTrue((self.home / ".local/lib/other").is_file())

    def test_a_cdpath_in_the_environment_does_not_reach_the_scripts(self):
        environment = {"HOME": str(self.home), "RECORD": str(self.record), "PATH": str(self.tools), "CDPATH": "."}
        installed = subprocess.run(
            ["sh", "soyeht-server/install.sh", "--no-service"], cwd=self.folder, capture_output=True, text=True, env=environment
        )
        self.assertEqual(installed.returncode, 0, installed.stderr)
        removed = subprocess.run(
            ["sh", "lib/soyeht-next/uninstall.sh"], cwd=self.home / ".local", capture_output=True, text=True, env=environment
        )
        self.assertEqual(removed.returncode, 0, removed.stderr)
        self.assertFalse((self.home / ".local/lib").exists())

    def test_uninstall_passes_the_data_flags_to_soyeht_and_a_refusal_removes_nothing(self):
        self.stub("soyeht", self.program + '[ "$3" = uninstall ] && echo \'{"error": "refused"}\' && exit 2\nexit 0\n')
        self.assertEqual(self.install("--no-service").returncode, 0)
        result = self.uninstall("--delete-data", "--delete-projects", "--yes")
        self.assertEqual(result.returncode, 1)
        self.assertIn("left in place", result.stderr)
        self.assertEqual(self.recorded()[-1].split(" ", 1)[1], "--profile prod uninstall --delete-data --delete-projects --yes")
        self.assertIn("refused", result.stdout)
        self.assertTrue((self.home / ".local/lib/soyeht-next/soyeht-engine").is_file())
        self.assertTrue((self.home / ".local/bin/soyeht").is_symlink())

    def test_uninstall_handed_over_keeps_the_programs_and_says_how_to_remove_them(self):
        self.stub("soyeht", '#!/bin/sh\necho \'{"handedOver": true, "log": "/tmp/x.log"}\'\n')
        self.assertEqual(self.install("--no-service").returncode, 0)
        result = self.uninstall()
        self.assertEqual(result.returncode, 0)
        self.assertIn("outside Soyeht", result.stderr)
        self.assertTrue((self.home / ".local/lib/soyeht-next/soyeht-engine").is_file())
        self.assertTrue((self.home / ".local/bin/soyeht").is_symlink())

    def test_uninstall_leaves_a_link_that_is_not_its_own_and_runs_only_from_an_installed_folder(self):
        self.assertEqual(self.install("--no-service").returncode, 0)
        link = self.home / ".local/bin/soyeht"
        link.unlink()
        link.symlink_to(self.folder)
        self.assertEqual(self.uninstall().returncode, 0)
        self.assertTrue(link.is_symlink())
        unpacked = self.unpacked / "programs" / "uninstall.sh"
        environment = {"HOME": str(self.home), "PATH": str(self.tools)}
        result = subprocess.run(["sh", str(unpacked)], capture_output=True, text=True, env=environment)
        self.assertIn("nothing was changed", result.stderr)
        self.assertTrue(unpacked.is_file())
        link.unlink()
        self.assertEqual(self.install("--no-service").returncode, 0)
        self.assertIn("unknown option", self.uninstall("--purge").stderr)

    def loginctl(self, linger):
        """A stand-in for `loginctl` of an account whose lingering is `linger`."""
        tool = self.tools / "loginctl"
        tool.write_text(
            '#!/bin/sh\necho "$@" >> "$(dirname "$0")/calls"\n'
            f'[ "$1" = show-user ] && echo Linger={linger}\nexit 0\n'
        )
        tool.chmod(0o755)
        return self.tools / "calls"

    @unittest.skipUnless(sys.platform.startswith("linux"), "the lingering of an account is a systemd rule")
    def test_uninstall_turns_off_only_the_lingering_the_install_turned_on(self):
        for linger, flags, turned_off in (("no", (), True), ("no", ("--keep-linger",), False), ("yes", (), False)):
            calls = self.loginctl(linger)
            self.assertEqual(self.install().returncode, 0)
            self.assertEqual(self.uninstall(*flags).returncode, 0)
            self.assertEqual("disable-linger" in calls.read_text(), turned_off, (linger, flags))
            calls.unlink()

    @unittest.skipUnless(sys.platform.startswith("linux"), "the lingering of an account is a systemd rule")
    def test_an_upgrade_keeps_the_note_that_the_install_turned_lingering_on(self):
        calls = self.loginctl("no")
        self.assertEqual(self.install().returncode, 0)
        self.loginctl("yes")  # what the upgrade finds
        self.assertEqual(self.install().returncode, 0)
        self.assertTrue((self.home / ".local/lib/soyeht-next/.linger-turned-on").is_file())
        self.assertEqual(self.uninstall().returncode, 0)
        self.assertIn("disable-linger", calls.read_text())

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
