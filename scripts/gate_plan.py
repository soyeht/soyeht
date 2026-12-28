#!/usr/bin/env python3
"""Map the paths a change touches to the gate areas the fast tier runs (ADR 0089).

`scripts/check_all.sh` is the only list of gate steps and tags each with an area. This
script decides which areas a change needs, which engine crates `cargo test` covers, and
whether the change needs a reviewer. The fast tier is cheap on purpose: format, lint, a build
and the unit tests (`--lib --bins`) of the selected engine, Swift and TypeScript areas, the whole
`cargo test` of the desktop (its `tests/` directories are scripted-engine tests of a few
seconds), the end-to-end suites when the change reaches the engine's programs, and the Swift
tests that read a shared vector file (`swift_vectors`). The other Swift tests, the engine
integration tests, the Mac, iOS and Android app builds, the editor measurement and the timing
tests run only in the full tier, after the merge (`FULL_ONLY_AREAS`). The hosted check reads the same
areas and runs, before the merge, the `full` steps of the Apple ones on its Macs (`hosted_gate.py`).
Rules, first match wins:

- a change to the contracts, `engine/soyeht-protocol`, the gate tooling (`scripts/`,
  `.github/`, `.githooks/`), the lockfiles or the workspace manifests selects every
  code area, and so does a cargo workspace that cannot be read;
- a file that another directory reads (`CROSS_READS`) also selects the readers;
- a file of `contracts/vectors/` selects only the readers that `gate_vectors.readers` finds for it
  by scanning the sources (a vector with no reader found, or a reader in no known group, selects
  every code area, as the rule above says);
- a path under one engine crate selects `engine` and that crate plus its reverse
  dependencies in the engine workspace (`cargo metadata`); a crate that the desktop
  workspace depends on also selects `desktop`;
- the Android core is also selected by a change to the desktop client or to an engine crate the
  desktop workspace depends on, which it reuses (ADR 0134);
- a path of the Swift code selects what is built from it (`APPLE_AREAS`): the shared package and its
  tests (`swift`), the client's integration test (`swift_client`), the tests which read a vector file and the
  `protocol-vectors` program (`swift_vectors`), the format check (`swift_format`), the watch build
  (`watch_app`), the dictation tests and the two apps;
- the other code directories select their own area;
- documentation selects only `always`;
- an unknown path selects every code area.

Two areas are derived, not mapped from a path:

- `e2e` is selected when the engine selection is the whole workspace, or its reverse closure
  contains an engine program that the suites start (`E2E_PROGRAMS`). A change to a library
  crate that none of those programs depends on does not select it. It also selects `swift_client`:
  the Swift client's integration test starts the same programs (`swift:test-shared-fast`).
- `gate_scripts` (the unit tests of the gate scripts themselves) is selected when a path under
  `scripts/`, `contracts/*.py` or `.githooks/` changes, and by the full tier. Other changes
  cannot break those tests, so the fast tier does not pay for them.

A change to the scripts that run the gate (`gate_runner`) upgrades the run to the full
tier: a mistake there is not covered by a partial run. A change to the unit tests of those
scripts alone (`scripts/test_*.py`) does not: it selects `always` and `gate_scripts`, whose steps run
those tests.

The culprit search of a red main asks the same rules the opposite question (`can_break`, ADR 0092): a
commit that cannot select the area of the failing step is not its culprit.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import posixpath
import re
import shlex
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path, PurePosixPath

import gate_vectors
from gate_base import BaseError, main_health_dir, resolve_base
from post_merge_lengths import list_lines

ROOT = Path(__file__).resolve().parents[1]
CODE_AREAS = ("engine", "desktop", "android_core", "swift", "swift_client", "swift_vectors", "swift_format",
              "watch_app", "protocol_vectors", "typescript")
# Areas that only the full tier (the run after the merge) covers: the dictation tests, the
# Mac, iOS and Android app builds, the editor measurement and the timing tests. The Swift packages and
# the engine workspace also have steps that are full-only.
FULL_ONLY_AREAS = ("dictation", "mac_app", "ios_app", "android_app", "editor_perf", "timing")
# Selected from the engine selection (see `make_plan`) and not from a path.
E2E_AREA = "e2e"
# The engine programs that the end-to-end suites start: a change that reaches one of them
# (it is in the reverse closure of the selection) runs the suites.
E2E_PROGRAMS = ("soyeht-engine", "soyeht-cli", "soyeht-ptyd", "soyeht-mcp")
# Selected by a path under the gate scripts, and by the full tier.
GATE_SCRIPTS_AREA = "gate_scripts"
ALL_AREAS = ("always", GATE_SCRIPTS_AREA, *CODE_AREAS, E2E_AREA, *FULL_ONLY_AREAS)

# Data files of the ratchets: the always-on checks read them, no code depends on them.
GATE_DATA_PATTERNS = ("scripts/*baseline*.json", "scripts/*allowlist*.json")
# Ratchet data that records a reason or an exception, so a change to it needs a reviewer.
RATCHET_EXCEPTIONS = (
    "scripts/quality_baseline_justifications.json",
    "scripts/dead_pub_allowlist.json",
    "scripts/dead_public_swift_allowlist.json",
    "scripts/mac_path_fields_allowlist.json",
)
CONTRACT_SOURCES = {"contracts/protocol.json", "contracts/profiles.json", "contracts/design-tokens.json"}
WORKSPACE_FILES = {
    "engine/Cargo.toml", "engine/Cargo.lock", "apps/desktop/Cargo.toml",
    "apps/desktop/Cargo.lock", "rust-toolchain.toml",
}
DOC_ROOT_FILES = {"AGENTS.md", "CLAUDE.md", "README.md", "LICENSE"}
# Markdown that the engine compiles in (`include_str!`), so it is code.
ENGINE_PROMPTS = "docs/contracts/prompts/"

# What is built from each directory of Swift code: (path prefix, areas). Both the local gate and the hosted
# check select by it; an area with only `full` steps (the dictation tests, the apps) adds none to the fast
# tier. The watch links four small targets of the shared package and what they depend on, never the client:
# test_gate_plan_apple reads Package.swift and the Xcode project and fails on an input that is not here.
APPLE_AREAS = (
    ("apps/shared/", ("swift", "swift_client", "swift_vectors", "swift_format", "dictation", "mac_app", "ios_app")),
    ("contracts/swift/", ("swift", "swift_client", "swift_vectors", "watch_app", "dictation", "mac_app", "ios_app")),
    ("apps/dictation/", ("swift_format", "dictation", "mac_app", "ios_app")),
    ("apps/mac/", ("swift_format", "mac_app")),
    ("apps/ios/", ("swift_format", "ios_app")),
    *((path, ("watch_app",)) for path in (
        "apps/shared/Package.swift", "apps/shared/Package.resolved", "apps/shared/Sources/SoyehtAvatar/",
        "apps/shared/Sources/SoyehtAvatarRaster/", "apps/shared/Sources/SoyehtVoice/",
        "apps/shared/Sources/SoyehtWatchRelay/", "apps/shared/Sources/SoyehtTheme/", "apps/ios/Sources/Watch/",
        "apps/ios/Resources/", "apps/ios/WatchInfo.plist", "apps/ios/SoyehtPhone.xcodeproj/",
    )),
)

# Files that another directory reads at build or test time, which neither the directory
# layout nor Cargo shows: (path prefix, areas it also selects, engine crates it also tests).
# test_gate_plan scans the engine and desktop sources, test_gate_plan_apple the Swift tests, and each fails
# on a read that is not here.
CROSS_READS = (
    # The AppImage launcher, which a test of `soyeht uninstall` reads for the folder it copies the
    # programs into: `include_str!` in `soyeht-cli`.
    ("apps/desktop/packaging/linux/AppRun", ("engine",), ("soyeht-cli",)),
    ("apps/mac/SoyehtMac.xcodeproj/", ("engine",), ("soyeht-engine",)),
    ("apps/mac/Resources/Fonts/", ("swift", "desktop", "ios_app"), ()),
    # A test of the shared package reads the sources of the iPhone app (`NoProgramStartTests`).
    ("apps/ios/Sources/", ("swift",), ()),
    # The iPhone app and its watch app carry them, and the project of both resolves the dictation package.
    ("LICENSE", ("ios_app",), ()),
    ("NOTICE", ("ios_app", "watch_app"), ()),
    ("THIRD-PARTY-NOTICES.txt", ("ios_app", "watch_app"), ()),
    ("apps/dictation/Package.swift", ("watch_app",), ()),
    ("apps/shared/Sources/SoyehtClient/Resources/", ("swift", "desktop"), ()),
    # The entitlements the Mac package signs with, which `test_package_mac.py` reads and checks
    # against ADR 0120.
    ("apps/mac/Soyeht.entitlements", ("gate_scripts",), ()),
    ("apps/mac/SoyehtAvatarBuild.entitlements", ("gate_scripts",), ()),
    # The pinned ONNX Runtime of every system, which the avatar build and the voice models of the
    # desktop install and load through `soyeht-onnx-runtime`: `include_str!` in that crate.
    (
        "scripts/third_party/onnxruntime.json",
        ("engine", "desktop"),
        ("soyeht-onnx-runtime", "soyeht-avatar-build"),
    ),
    # The privacy policy, which a test of the Voice panel reads to tie the hosts it names to the hosts
    # the models are fetched from: `include_str!` in `voice_models.rs`.
    ("PRIVACY.md", ("desktop",), ()),
    # The screens captured from the real harnesses, which the engine's tests of a held question draw
    # in a pane: `include_str!` in `rendered_view/tests/prompt.rs`.
    ("engine/soyeht-transcript/tests/fixtures/", ("engine",), ("soyeht-engine",)),
)

# Engine code that differs on macOS, so that Linux alone cannot vouch for a change of it: the hosted check
# lints and tests the engine on its Mac too then (`hosted_gate.py`). The crates of the operating-system
# seams, what every crate is built with, and each place that names a system or processor in a `cfg`, asks
# for it at run time (`env::consts`) or uses `libc`, whose types differ. test_gate_plan_macos scans the engine
# (`macos_places`) and fails on a place that is not here.
MACOS_ENGINE = (
    "engine/soyeht-platform/",
    "engine/soyeht-powerd/",
    "engine/soyeht-process/",
    "engine/soyeht-ptyd/",
    "engine/soyeht-service/",
    "engine/soyeht-ink/",
    "engine/Cargo.toml",
    "engine/Cargo.lock",
    "rust-toolchain.toml",
    "engine/soyeht-protocol/src/profile.rs",
    "engine/soyeht-cli/src/crash_commands/metrickit.rs",
    "engine/soyeht-image/tests/adapters.rs",
    "engine/soyeht-onnx-runtime/src/pins.rs",
    "engine/soyeht-engine/Cargo.toml",
    "engine/soyeht-engine/src/accept_loop.rs",
    "engine/soyeht-engine/src/agents/filesystem/unix.rs",
    "engine/soyeht-engine/src/editor/trash.rs",
    "engine/soyeht-engine/src/folder_list/tests.rs",
    "engine/soyeht-engine/src/keep_awake/",
    "engine/soyeht-engine/src/machine.rs",
    "engine/soyeht-engine/src/network/unix.rs",
    "engine/soyeht-engine/src/pairing",
    "engine/soyeht-engine/src/readiness.rs",
    "engine/soyeht-engine/src/terminal_foreground/harnesses.rs",
    "engine/soyeht-engine/src/terminal_harness/launch.rs",
    "engine/soyeht-engine/src/ui_attestation.rs",
    "engine/soyeht-engine/src/usage/",
    "engine/soyeht-engine/src/web/project_page/serve.rs",
    "engine/soyeht-engine/src/web/project_page/tests.rs",
    "engine/soyeht-engine/tests/agent_login.rs",
    "engine/soyeht-engine/tests/idle_wakeups.rs",
    "engine/soyeht-engine/tests/many_panes.rs",
    "engine/soyeht-engine/tests/typing_cost.rs",
    "engine/soyeht-engine/tests/runtime/attack_pairing_code.rs",
    "engine/soyeht-engine/tests/runtime/attack_pairing_peers.rs",
    "engine/soyeht-engine/tests/runtime/disk_work_off_the_lock.rs",
    "engine/soyeht-engine/tests/runtime/ink_recognition.rs",
    "engine/soyeht-engine/tests/runtime/rendered_view_served.rs",
    "engine/soyeht-engine/tests/runtime/terminal_launch.rs",
)

# What decides which library a program loads, and what a program may do once it has: a change here
# needs a reviewer (ADR 0166 section 8, ADR 0120). The two entitlement files are what the Mac package
# signs with.
LIBRARY_LOADING = (
    "engine/soyeht-onnx-runtime/",
    "engine/soyeht-avatar-build/src/models.rs",
    "engine/soyeht-avatar-build/src/runtime.rs",
    "engine/soyeht-cli/src/avatar_program.rs",
    "engine/soyeht-cli/src/avatar_build/",
    "apps/mac/Soyeht.entitlements",
    "apps/mac/SoyehtAvatarBuild.entitlements",
)

# Where a provider's API key is kept, read and sent, on every client, and the cases both clients pass: a
# change here needs a reviewer (ADR 0166 section 5, ADR 0175). The key store, the cloud adapters, the
# bounded `curl` runner that carries the key without putting it on a command line, the window's forms and
# its secret field, and the Apple clients' store, transport, configuration and vault.
SECRET_KEEPING = (
    "apps/desktop/crates/soyeht-voice-providers/src/vault.rs",
    "apps/desktop/crates/soyeht-voice-providers/src/cloud/",
    "apps/desktop/crates/soyeht-desktop/src/voice_models.rs",
    "apps/desktop/crates/soyeht-desktop/src/cloud_providers.rs",
    "apps/desktop/crates/soyeht-desktop/src/cloud_form.rs",
    "apps/desktop/crates/soyeht-desktop/src/composer_field.rs",
    "engine/soyeht-process/src/curl.rs",
    "apps/shared/Sources/SoyehtClient/CloudSpeech.swift",
    "apps/shared/Sources/SoyehtClient/CloudSpeechStore.swift",
    "apps/shared/Sources/SoyehtClient/CloudSpeechTransport.swift",
    "apps/shared/Sources/SoyehtClient/CloudSpeechConfiguration.swift",
    "apps/shared/Sources/SoyehtClient/ProviderKeyVault.swift",
    "contracts/vectors/voice-providers.json",
)

# The areas whose steps are built from the engine workspace alone: the `timing` steps are tests of the
# engine crate, in an area of their own because they need a quiet host. `can_break` rules a commit out
# only for these: `test_gate_plan` holds the reads that leave the engine (a literal that climbs with
# `../`, or one that names a path from the root) to `CROSS_READS` and `READ_BY_ENGINE_TESTS`, which it
# does not do for the Swift packages, the app builds or the suites.
ENGINE_STEP_AREAS = ("engine", "timing")
# What a test of the engine workspace reads and the fast tier does not select the engine for:
# `soyeht-platform/tests/tcp_listeners.rs` walks these sources. A change here can break the `engine`
# steps after the merge. It cannot break a `timing` step, which runs one test of `soyeht-engine`.
READ_BY_ENGINE_TESTS = ("apps/desktop/crates/",)
# What the plan selects every code area for out of caution, and no engine step reads (`test_gate_plan`
# scans for it). Only `can_break` leaves them out: the fast tier stays as wide as it is.
NOT_READ_BY_THE_ENGINE = ("apps/desktop/Cargo.toml", "apps/desktop/Cargo.lock", "THIRD-PARTY-NOTICES.txt")

# Git on a repository that another machine chose, and the tests that prove what it refuses to run or write.
CARRY = (
    "engine/soyeht-vcs/src/carry/",
    "engine/soyeht-vcs/tests/carry_hooks.rs",
    "engine/soyeht-vcs/tests/carry_refusals.rs",
    "engine/soyeht-vcs/tests/hostile_repository.rs",
)
ENGINE_CORE = ("core", "dispatch", "server", "agents")
# `moves` decides who may make this machine clone and check out a repository.
SECURITY_ENGINE = ("auth", "moves", "pairing", "push", "network", "ui_attestation")


@dataclass(frozen=True)
class Package:
    name: str
    directory: str  # relative to the repository root, POSIX
    dependencies: tuple[str, ...]


@dataclass(frozen=True)
class Plan:
    base: str | None
    files: tuple[str, ...]
    areas: tuple[str, ...]
    # None runs the whole engine workspace.
    engine_crates: tuple[str, ...] | None
    review: str
    review_reasons: tuple[str, ...]
    # Why the run must be the full tier; empty when the fast tier is enough.
    upgrade: tuple[str, ...] = ()
    # The shared vector files of the change, each with the readers that select its tests.
    vectors: tuple[str, ...] = ()


def differs_on_macos(path: str) -> bool:
    """A path of the engine whose lint and unit tests on Linux say nothing about macOS."""
    return path.startswith(MACOS_ENGINE) and not is_documentation(path)


def gate_data(path: str) -> bool:
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in GATE_DATA_PATTERNS)


def gate_test(path: str) -> bool:
    """A unit test of the gate scripts: the `always` and `gate_scripts` steps run it, and nothing else reads it."""
    return posixpath.dirname(path) == "scripts" and re.fullmatch(r"test_\w+\.py", posixpath.basename(path)) is not None


def gate_runner(path: str) -> bool:
    """The scripts that run or define the gate; a partial run cannot vouch for a change here."""
    name = posixpath.basename(path)
    return path.startswith(".github/") or (
        path.startswith("scripts/")
        and not gate_test(path)
        and (name == "check_all.sh"
             or name.startswith(("gate_", "post_merge", "main_watch", "remote_gate",
                                 "hosted_gate", "e2e", "tcc_guard", "require_one_rust_test"))
             or name in {"check_mac.sh", "check_ios.sh", "check_swift.sh", "check_watchos.sh",
                         "check_editor_performance.py"})
    )


def gate_script_source(path: str) -> bool:
    """A path whose change can break the unit tests of the gate scripts."""
    return path.startswith(("scripts/", ".githooks/")) or (
        posixpath.dirname(path) == "contracts" and path.endswith(".py")
    )


def gate_tooling(path: str) -> bool:
    if gate_data(path):
        return False
    return path.startswith(("scripts/", ".github/", ".githooks/"))


def forces_everything(path: str) -> bool:
    return (
        path in CONTRACT_SOURCES
        or path in WORKSPACE_FILES
        or path.startswith("engine/soyeht-protocol/")
        or (gate_tooling(path) and not gate_test(path))
        or (path.startswith("contracts/")
            and not path.startswith(("contracts/swift/", "contracts/typescript/"))
            and not path.endswith(".md"))
    )


def is_documentation(path: str) -> bool:
    if path.startswith(ENGINE_PROMPTS):
        return False
    if path in DOC_ROOT_FILES or gate_data(path) or path.startswith(("docs/", "design/")):
        return True
    # Markdown elsewhere may be compiled in or read by a test: only READMEs are documents.
    return path.endswith(".md") and posixpath.basename(path) == "README.md"


def package_of(path: str, packages: list[Package]) -> Package | None:
    best = None
    for package in packages:
        if path.startswith(package.directory + "/") and (
            best is None or len(package.directory) > len(best.directory)
        ):
            best = package
    return best


def reverse_closure(names: set[str], packages: list[Package]) -> set[str]:
    """`names` and the crates that depend on them."""
    closure = set(names)
    grew = True
    while grew:
        grew = False
        for package in packages:
            if package.name not in closure and closure.intersection(package.dependencies):
                closure.add(package.name)
                grew = True
    return closure


def desktop_editor(path: str) -> bool:
    if not path.startswith("apps/desktop/") or "/src/" not in path:
        return False
    return any(part.startswith("editor") for part in path.split("/src/", 1)[1].split("/"))


def review_reasons(path: str) -> list[str]:
    engine = "engine/soyeht-engine/src/"
    name = path[len(engine):].split("/")[0].split(".")[0] if path.startswith(engine) else ""
    manifest = posixpath.basename(path) in {"Cargo.toml", "Cargo.lock", "Package.swift", "Package.resolved"}
    checks = (
        ("engine core", name.startswith(ENGINE_CORE) or path.startswith("engine/soyeht-store/")),
        ("protocol", path.startswith("engine/soyeht-protocol/")
         or path in {"contracts/protocol.json", "contracts/profiles.json"}),
        ("editor", path.startswith(("apps/mac/Sources/Editor", "engine/soyeht-editor/", engine + "editor/"))
         or desktop_editor(path)),
        ("security", path.startswith(("engine/soyeht-platform/src/", "engine/soyeht-ptyd/", "engine/soyeht-powerd/",
                                      *CARRY))
         or name.startswith(SECURITY_ENGINE)
         or ("permissions" in path and "web" in path)),
        ("secret keeping", path.startswith(SECRET_KEEPING)),
        ("library loading", path.startswith(LIBRARY_LOADING)),
        ("dependencies", manifest),
        ("ratchet exception", path in RATCHET_EXCEPTIONS),
        ("gate scripts", gate_tooling(path)),
    )
    return [f"{label}: {path}" for label, hit in checks if hit]


def vector_reader_text(groups: tuple[str, ...]) -> list[str]:
    """The readers of a vector file, with the ones that only run after the merge marked."""
    return [
        f"{group} (after the merge)" if group.endswith("/tests") and group not in gate_vectors.READER_AREAS else group
        for group in groups if group != gate_vectors.GATE
    ]


def make_plan(
    files: list[str],
    engine_packages: list[Package] | None,
    desktop_engine_deps: set[str],
    base: str | None = None,
    vector_readers: dict[str, tuple[str, ...]] | None = None,
) -> Plan:
    """`engine_packages` is None when a cargo workspace cannot be read: fail closed.

    `vector_readers` is `gate_vectors.readers()`, which is scanned only when the change holds a vector file.
    """
    areas = {"always"}
    crates: set[str] = set()
    # Engine crates that read a vector file: tested alone, with no reverse dependencies.
    readers: set[str] = set()
    vectors: list[str] = []
    everything = engine_packages is None
    if vector_readers is None and any(gate_vectors.vector_name(path) for path in files):
        try:
            vector_readers = gate_vectors.readers()
        except (subprocess.CalledProcessError, OSError):
            vector_readers = {}
    for path in files:
        if gate_script_source(path):
            areas.add(GATE_SCRIPTS_AREA)
        groups = (vector_readers or {}).get(gate_vectors.vector_name(path) or "", ())
        if groups and gate_vectors.UNCLASSIFIED not in groups:
            vectors.append(f"{PurePosixPath(path).name}: {', '.join(vector_reader_text(groups))}")
            for group in groups:
                crate = next((p for p in engine_packages or [] if p.directory == group), None)
                if group in gate_vectors.READER_AREAS:
                    areas.add(gate_vectors.READER_AREAS[group])
                elif crate is not None:
                    areas.add("engine")
                    readers.add(crate.name)
                elif group != gate_vectors.GATE and not group.endswith("/tests"):
                    everything = True  # a reader that is no crate of the workspace: widen
            continue
        for prefix, extra_areas, extra_crates in CROSS_READS:
            if path.startswith(prefix):
                areas.update(extra_areas)
                crates.update(extra_crates)
        if forces_everything(path):
            everything = True
        elif is_documentation(path) or gate_test(path):
            continue
        elif path.startswith("engine/") or path.startswith(ENGINE_PROMPTS):
            areas.add("engine")
            package = package_of(path, engine_packages or [])
            if package is None:
                everything = True
            else:
                crates.add(package.name)
                if package.name in desktop_engine_deps:
                    # The Android core reuses the desktop client, so what the client builds on is
                    # what the core builds on (ADR 0134).
                    areas.update(("desktop", "android_core"))
        elif path.startswith("apps/desktop/"):
            areas.add("desktop")
            if path.startswith("apps/desktop/crates/soyeht-client/"):
                areas.add("android_core")
        elif path.startswith("apps/android/"):
            # The core is built and tested on the host in the fast tier; the Gradle build, the NDK
            # builds and the emulator are too much for it (ADR 0134): only the full tier builds the app.
            areas.update(("android_core", "android_app"))
        elif built := {area for prefix, names in APPLE_AREAS if path.startswith(prefix) for area in names}:
            areas.update(built)
        elif path.startswith("contracts/typescript/"):
            areas.add("typescript")
        else:
            everything = True
    if everything:
        areas.update(CODE_AREAS)
    selection = None
    closure = reverse_closure(crates, engine_packages or [])
    if "engine" in areas and not everything:
        selection = tuple(sorted(closure | readers))
    if "engine" in areas and (selection is None or closure & set(E2E_PROGRAMS)):
        # The suites and the Swift client's integration test start those programs.
        areas.update((E2E_AREA, "swift_client"))
    reasons = sorted({reason for path in files for reason in review_reasons(path)})
    upgrade = tuple(sorted(path for path in files if gate_runner(path)))
    return Plan(
        base,
        tuple(files),
        tuple(area for area in ALL_AREAS if area in areas),
        selection,
        "required" if reasons else "optional",
        tuple(reasons),
        upgrade,
        tuple(vectors),
    )


def can_break(area: str | None, files: list[str], root: Path) -> bool:
    """Whether a change to `files` can break a step of `area`; `root` is a checkout of the change.

    The answer is no only when the plan of the change does not select the engine and no engine source,
    the `tests/` directories included, reads a vector file of it or, for the `engine` area, another file
    of it (`READ_BY_ENGINE_TESTS`). An area this cannot judge, a path the
    plan does not know and a workspace it cannot read are all a yes."""
    if area not in ENGINE_STEP_AREAS:
        return True
    judged = [path for path in files if path not in NOT_READ_BY_THE_ENGINE]
    if area == "engine" and any(path.startswith(READ_BY_ENGINE_TESTS) for path in judged):
        return True
    try:
        readers = gate_vectors.readers(root)
    except (subprocess.CalledProcessError, OSError):
        return True
    if any(group.startswith("engine/") for path in judged
           for group in readers.get(gate_vectors.vector_name(path) or "", ())):
        return True
    packages, desktop = read_workspaces(root)
    return "engine" in make_plan(judged, packages, desktop, vector_readers=readers).areas


def full_plan() -> Plan:
    return Plan(None, (), ALL_AREAS, None, "required", ("full tier",))


def metadata(manifest: Path) -> list[dict]:
    result = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked",
         "--manifest-path", str(manifest)],
        capture_output=True, text=True, cwd=ROOT,
    )
    if result.returncode:
        raise RuntimeError(result.stderr.strip() or "cargo metadata failed")
    return json.loads(result.stdout)["packages"]


def to_packages(raw: list[dict], root: Path = ROOT) -> list[Package]:
    members = {package["name"] for package in raw}
    packages = []
    for package in raw:
        directory = PurePosixPath(Path(package["manifest_path"]).parent.relative_to(root).as_posix())
        dependencies = tuple(d["name"] for d in package["dependencies"] if d["name"] in members)
        packages.append(Package(package["name"], str(directory), dependencies))
    return packages


def desktop_engine_dependencies(raw: list[dict], root: Path = ROOT) -> set[str]:
    """Engine crates that the desktop workspace depends on by path."""
    engine = (root / "engine").resolve()
    return {
        dependency["name"]
        for package in raw
        for dependency in package["dependencies"]
        if dependency.get("path") and Path(dependency["path"]).resolve().is_relative_to(engine)
    }


def changed_files(base: str) -> list[str]:
    """Files differing from `base` in the commits and the working tree, plus new ones."""
    def git(*arguments: str) -> list[str]:
        output = subprocess.check_output(["git", *arguments], cwd=ROOT, text=True)
        return [line for line in output.splitlines() if line]

    tracked = git("diff", "--name-only", "--no-renames", base)
    untracked = git("ls-files", "--others", "--exclude-standard")
    return sorted(set(tracked) | set(untracked))


def render_text(plan: Plan, tier: str) -> str:
    lines = [f"gate plan (tier {tier})"]
    if plan.base:
        lines.append(f"  base:    {plan.base}")
        lines.append(f"  changed: {len(plan.files)} files")
    lines.append(f"  areas:   {' '.join(plan.areas)}")
    lines.extend(f"  vector:  {reader}" for reader in plan.vectors)
    if tier == "fast":
        tests = "whole workspace" if plan.engine_crates is None else " ".join(plan.engine_crates)
        if "engine" in plan.areas:
            lines.append(f"  engine tests: {tests}")
        lines.append(f"  after the merge only: {' '.join(FULL_ONLY_AREAS)}, engine integration tests and the other Swift tests")
    if plan.upgrade:
        lines.append(f"  full tier required: {', '.join(plan.upgrade)}")
    lines.append(f"  review:  {plan.review}")
    lines.extend(f"    {reason}" for reason in plan.review_reasons)
    return "\n".join(lines)


def render_shell(plan: Plan) -> str:
    tests = "--workspace" if plan.engine_crates is None else " ".join(f"-p {c}" for c in plan.engine_crates)
    values = {
        "GATE_AREAS": " ".join(plan.areas),
        "GATE_ENGINE_TEST_ARGS": tests,
        "GATE_REVIEW": plan.review,
        "GATE_UPGRADE": ", ".join(plan.upgrade),
    }
    return "\n".join(f"{key}={shlex.quote(value)}" for key, value in values.items())


def main_health_warning(health: Path) -> str | None:
    """A warning when the post-merge run says main is red, a note when its head is flaky, and a note for
    every function of main over the length limit."""
    try:
        latest = json.loads((health / "latest.json").read_text())
    except (OSError, ValueError):
        return None  # no post-merge run has been recorded here
    return "\n".join(filter(None, [main_result_warning(latest), *list_lines(health)])) or None


def main_result_warning(latest: dict) -> str | None:
    head = str(latest.get("sha"))[:12]
    if latest.get("result") == "flaky":
        return (
            f"NOTE: main is FLAKY at {head} (step {latest.get('failed_step')}): the step failed "
            "but is not proven a regression, so the commit is not proven green; take care in its area"
        )
    if latest.get("result") == "host":
        return (
            f"NOTE: the post-merge gate failed at {head} (step {latest.get('failed_step')}) and the "
            "culprit search says it is the host, its environment or a flaky step, not a commit; "
            "main is not proven green"
        )
    if latest.get("result") != "fail":
        return None
    culprit = (latest.get("culprit") or {}).get("sha", "unknown")
    return (
        f"WARNING: main is RED at {head} (step {latest.get('failed_step')}, "
        f"culprit {culprit[:12]}); fix or revert it first and merge nothing into the affected area"
    )


def read_workspaces(root: Path) -> tuple[list[Package] | None, set[str]]:
    """The engine's packages and those the desktop builds on; no packages when they cannot be read."""
    try:
        packages = to_packages(metadata(root / "engine/Cargo.toml"), root)
        return packages, desktop_engine_dependencies(metadata(root / "apps/desktop/Cargo.toml"), root)
    except (RuntimeError, OSError, KeyError, ValueError) as error:
        print(f"gate_plan: cannot read the cargo workspaces ({error}); selecting every code area",
              file=sys.stderr)
        return None, set()


def build_plan(base_argument: str | None, files_from: str | None) -> Plan:
    base = resolve_base(ROOT, base_argument) if files_from is None else base_argument
    files = (
        changed_files(base) if files_from is None
        else [line.strip() for line in Path(files_from).read_text().splitlines() if line.strip()]
    )
    packages, desktop = read_workspaces(ROOT)
    return make_plan(files, packages, desktop, base)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tier", choices=("fast", "full"), default="fast")
    parser.add_argument("--base", help="full commit OID (default: merge-base of origin/main and HEAD)")
    parser.add_argument("--format", choices=("text", "shell", "json"), default="text")
    parser.add_argument("--files-from", help="read the changed paths from this file instead of git")
    arguments = parser.parse_args(argv)
    try:
        plan = full_plan() if arguments.tier == "full" else build_plan(arguments.base, arguments.files_from)
    except BaseError as error:
        print(f"gate_plan: {error}", file=sys.stderr)
        return 2
    if arguments.tier == "fast":
        try:
            warning = main_health_warning(main_health_dir(ROOT))
        except (subprocess.CalledProcessError, OSError):
            warning = None
        if warning:
            print(warning, file=sys.stderr)
    if arguments.format == "shell":
        # The human-readable plan goes to the gate log; stdout is for `eval`.
        print(render_text(plan, arguments.tier), file=sys.stderr)
        print(render_shell(plan))
    elif arguments.format == "json":
        print(json.dumps(plan.__dict__, indent=2))
    else:
        print(render_text(plan, arguments.tier))
    return 0


if __name__ == "__main__":
    sys.exit(main())
