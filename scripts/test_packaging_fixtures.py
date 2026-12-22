"""Stand-ins the packaging tests share, in a test module with no case of its own: the result of a
command, a built Mac bundle, and the bundle check with `codesign` replaced by recorded answers
(`test_package_mac.py`, `test_package_ios.py`, `test_release_identity.py`), and the Linux programs
and plan that `test_package_linux.py` and its server cases build packages from."""

import io
import lzma
import plistlib
import tarfile
from pathlib import Path
from unittest.mock import patch

import package_linux
import package_mac


def result(stdout="", stderr="", returncode=0):
    """What `package_common.run` returns for a command."""
    return type("Result", (), {"stdout": stdout, "stderr": stderr, "returncode": returncode})()


FULL = {
    package_mac.IDENTITY_VARIABLE: "Developer ID Application: Example (ABCDE12345)",
    package_mac.TEAM_VARIABLE: "ABCDE12345",
    package_mac.NOTARY_VARIABLE: "example-profile",
}
MACHO = b"\xcf\xfa\xed\xfe" + b"\0" * 28


def write_daemon_plist(app):
    """The launchd plist `apps/mac/powerd-plist.sh` writes, as the profile says it should be."""
    label = package_mac.PROFILE["powerdLabel"]
    folder = app / package_mac.DAEMONS_FOLDER
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.iterdir():
        old.unlink()
    (folder / f"{label}.plist").write_bytes(
        plistlib.dumps(
            {
                "Label": label,
                "BundleProgram": "Contents/MacOS/soyeht-powerd",
                "ProgramArguments": [
                    "soyeht-powerd", "--label", label,
                    "--engine-identifier", package_mac.PROFILE["launchdLabels"]["engine"],
                ],
                "AssociatedBundleIdentifiers": [package_mac.APP_ID],
            }
        )
    )


def fake_app(root):
    """A bundle with the shape of the built app: one main executable, six programs, the
    launchd plist of the power helper, one framework with its own program, a resource that is not
    code and a link."""
    app = root / "Soyeht Next.app"
    macos = app / "Contents/MacOS"
    macos.mkdir(parents=True)
    (app / "Contents/Info.plist").write_bytes(
        plistlib.dumps({"CFBundleExecutable": "Soyeht Next", "CFBundleIdentifier": package_mac.APP_ID})
    )
    for name in ("Soyeht Next", "soyeht-engine", "soyeht-ptyd", "soyeht", "soyeht-mcp", "soyeht-avatar-build", "soyeht-powerd"):
        (macos / name).write_bytes(MACHO)
    write_daemon_plist(app)
    framework = app / "Contents/Frameworks/Inner.framework/Versions/A"
    framework.mkdir(parents=True)
    (framework / "Inner").write_bytes(MACHO)
    (app / "Contents/Resources").mkdir()
    (app / "Contents/Resources/default.metallib").write_bytes(b"MTLB")
    (app / "Contents/Resources/link").symlink_to(macos / "soyeht")
    return app


def verify_recorded(app, signing, details, requirement=lambda path: ""):
    """`verify_bundle` with `codesign` replaced by recorded answers: `details(path)` for `-dvv` and
    `requirement(path)` for `-d -r-`; every other command answers "arm64"."""
    answer = result("arm64")
    with (
        patch.object(package_mac, "run", return_value=answer),
        patch.object(package_mac, "check_info", return_value=[]),
        patch.object(package_mac, "signature_details", side_effect=details),
        patch.object(package_mac, "requirement_text", side_effect=requirement),
        patch.object(
            package_mac, "entitlements_of",
            side_effect=lambda path: package_mac.EXPECTED_APP_ENTITLEMENTS if Path(path) == app else set(),
        ),
    ):
        return package_mac.verify_bundle(app, signing, package_mac.release.current())


def fake_programs(directory, content=b"program"):
    """One file per shipped program, standing in for the release build."""
    programs = {}
    for name in package_linux.ENGINE_PROGRAMS + package_linux.DESKTOP_PROGRAMS:
        path = directory / name
        path.write_bytes(content + name.encode())
        programs[name] = path
    return programs


def make_plan(programs, arch="x86_64", revision=0):
    return package_linux.Plan("0.1.0", revision, arch, 1_700_000_000, programs)


def read_tar(data):
    return tarfile.open(fileobj=io.BytesIO(lzma.decompress(data)))
