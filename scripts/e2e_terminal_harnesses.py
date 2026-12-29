"""The real harness programs an acceptance runs in terminal panes: which release, where it comes
from, and the scratch home that lets it start with no login against a stand-in model server.

`install` is the only thing here that uses the network. It fetches a pinned release from where its
maker publishes it, checks the digest pinned below, and keeps the program in the user's cache, so
a run finds it there. A new release is a new version and new digests here, never "the latest".
"""

import base64
import hashlib
import http.client
import io
import json
import os
import platform
import signal
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from e2e_platform import executable, process_exists, require, user_cache_directory
from e2e_real_acp import HARNESSES as ADAPTERS
from e2e_real_acp import NATIVE_HARNESSES

MODEL = "stand-in"
# A key no provider knows: the stand-in server reads none, and a harness wants one to be there.
NO_KEY = "stand-in-key"
DOWNLOAD_SECONDS = 600
RETRY_SECONDS = 5
STOP_SECONDS = 60
END_SECONDS = 5
# What a process of a pane inherits from the supervisor (`inherited` in
# `engine/soyeht-ptyd/src/process.rs`), and so all a harness ever needs of this process's own.
PANE_VARIABLES = (
    "HOME", "USER", "LOGNAME", "PATH", "LANG", "LC_ALL", "TMPDIR", "SHELL", "ZDOTDIR")
# How the engine learns which conversation a pane of the harness shows (contract 28, section 3):
# Soyeht gives the session its id at the launch, or the harness's hook says it at the first prompt
# and the engine forgets it when it restarts.
CHOSEN, TOLD = "chosen", "told"


@dataclass(frozen=True)
class Build:
    """The archive of one system: what its maker calls it, and its digest as npm writes one."""

    name: str
    digest: str
    # The folder of the program in the archive, where the archive has one per target.
    target: str = ""


@dataclass(frozen=True)
class Release:
    """A pinned release: `url` and `member` hold `{version}`, `{name}` and `{target}`. `member` is
    the program, without the ending Windows gives it."""

    version: str
    url: str
    member: str
    # By `this_system()`; a system that is not here has no run of this harness.
    builds: dict


@dataclass(frozen=True)
class Harness:
    key: str
    registry_id: str
    # The command the engine finds on the PATH and starts.
    command: str
    # What it needs that this machine must be given by a person; empty when it needs no login.
    login: str = ""
    release: Release | None = None
    # Writes the scratch home: (home, workspaces, the model server's address).
    configure: Callable | None = None
    # `CHOSEN` or `TOLD`; empty for one that does not run here.
    bound: str = ""
    # Whether its launch has the hooks that tell its turns, so that a message for it waits and is not
    # held for the person (contract 29, `tells_turns` of `terminal_harness/launch.rs`).
    tells_turns: bool = False
    # What a person types in a `TOLD` harness to start another session.
    new_session: str = ""
    # What its first screens ask before it takes a prompt, and the keys that answer: (shown, keys).
    opening: tuple = ()
    # What its screen shows once it takes a prompt.
    ready: str = ""
    # What a person's own start of it needs here: the pinned archive holds the bare program.
    by_hand: tuple = ()
    # The arguments that end what it leaves running when its pane's process is gone.
    leaves: tuple = ()


def this_system():
    machine = platform.machine().lower()
    return f"{sys.platform}-{ {'amd64': 'x86_64', 'aarch64': 'arm64'}.get(machine, machine)}"


def program(harness):
    """Where the installed program of `harness` is, or would be."""
    folder = f"{harness.key}-{harness.release.version}"
    return user_cache_directory() / "soyeht-e2e/harnesses" / folder / "bin" / executable(harness.command)


def why_not(harness, system=None):
    """Why `harness` cannot run here with a stand-in model, or `None` when it can."""
    if harness.login:
        return f"it needs {harness.login}, which this run never uses"
    if (system or this_system()) not in harness.release.builds:
        return f"no release is pinned for {system or this_system()}"
    if not intact(harness):
        return f"release {harness.release.version} is not installed (run with --install)"
    return None


def recorded(harness):
    """The file that holds the digest of the program `install` put in place."""
    return program(harness).with_suffix(".sha256")


def intact(harness):
    """Whether the program is there and is still the one `install` took from the pinned archive."""
    path, record = program(harness), recorded(harness)
    if not path.is_file() or not record.is_file():
        return False
    with path.open("rb") as contents:
        return hashlib.file_digest(contents, "sha256").hexdigest() == record.read_text()


def digest(data, algorithm):
    return f"{algorithm}-{base64.b64encode(hashlib.new(algorithm, data).digest()).decode()}"


def unpack(name, data, member):
    """The bytes of `member` of the archive `data`, a zip or a gzipped tar by its `name`."""
    if name.endswith(".zip"):
        return zipfile.ZipFile(io.BytesIO(data)).read(member)
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        return archive.extractfile(member).read()


def fetch(url):
    """The bytes at `url`; one failure is tried again, a second is said to be the network's."""
    # One of the makers refuses a client that does not name itself.
    request = urllib.request.Request(url, headers={"User-Agent": "harness-install/1"})
    for last in (False, True):
        try:
            with urllib.request.urlopen(request, timeout=DOWNLOAD_SECONDS) as response:
                return response.read()
        except (OSError, http.client.HTTPException) as error:
            if last:
                raise RuntimeError(f"install failed: network ({url}: {error})") from error
            time.sleep(RETRY_SECONDS)


def install(harness):
    """Fetches the pinned release of this system, checks it, and puts its program in place."""
    release, target = harness.release, program(harness)
    build = release.builds.get(this_system())
    if build is None or intact(harness):
        return
    names = {"version": release.version, "name": build.name, "target": build.target}
    url = release.url.format(**names)
    data = fetch(url)
    require(digest(data, build.digest.split("-")[0]) == build.digest,
            f"{url} is not the pinned release")
    contents = unpack(url, data, executable(release.member.format(**names)))
    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target.parent) as folder:
        staged = Path(folder) / target.name
        staged.write_bytes(contents)
        staged.chmod(0o700)
        staged.replace(target)
    recorded(harness).write_text(hashlib.sha256(contents).hexdigest())


def pane_environment(home):
    """The environment a pane of a run with this scratch home gives a harness."""
    kept = {name: os.environ[name] for name in PANE_VARIABLES if name in os.environ}
    return {**kept, "HOME": str(home)}


def stop(harness, home):
    """Asks `harness` to end what it started outside its pane, in the scratch home it was started
    with. A failure is only said: it must not hide why the run failed (`end_leftovers` follows)."""
    if not harness.leaves:
        return
    try:
        ended = subprocess.run([program(harness), *harness.leaves], capture_output=True,
                               timeout=STOP_SECONDS, cwd=home, env=pane_environment(home))
        problem = f"exit {ended.returncode}" if ended.returncode else None
    except (OSError, subprocess.TimeoutExpired) as error:
        problem = type(error).__name__
    if problem:
        print(f"{harness.key} did not stop its background service: {problem}", flush=True)


def network(pid):
    """Which network a process is in (Linux), or `None`: it ended, or it is not ours to ask."""
    try:
        return os.readlink(f"/proc/{pid}/ns/net")
    except OSError:
        return None


# The network this process was started in, which it shares with whatever else the person runs. It is
# read here because it cannot be asked for later: from inside a network of its own a process may not
# look at its parent's.
SHARED_NETWORK = network("self")


def leftovers():
    """The other processes of this process's network. After `leave_network` that is the run's own
    network, so once the services are gone they are what a harness left behind."""
    own = network("self")
    return [pid for pid in map(int, filter(str.isdigit, os.listdir("/proc")))
            if pid != os.getpid() and network(pid) == own]


def end_leftovers():
    """Ends by its id each process a harness left in the run's own network, and says which. In the
    network this process was started in that would be every process of the account: it refuses."""
    own = network("self")
    require(own not in (None, SHARED_NETWORK), "this process has no network of its own")
    for number in (signal.SIGTERM, signal.SIGKILL):
        left = leftovers()
        for pid in left:
            if network(pid) != own:
                continue  # it ended, and its id may be another process's by now
            print(f"ending process {pid}, which a harness left running", flush=True)
            try:
                os.kill(pid, number)
            except ProcessLookupError:
                pass  # it ended on its own
            except PermissionError:
                print(f"process {pid} is not ours to end", flush=True)
        deadline = time.monotonic() + END_SECONDS
        while any(map(process_exists, left)) and time.monotonic() < deadline:
            time.sleep(0.05)


def write_json(path, value):
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2) + "\n")


def configure_claude(home, workspaces, url):
    trusted = {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True}
    write_json(home / ".claude.json", {
        "hasCompletedOnboarding": True, "theme": "dark",
        "projects": {str(folder): trusted for folder in workspaces}})
    # A pane's process starts with a cleared environment, so the harness reads these from its file.
    # The person of this run lets it use Soyeht's tools without a question each time, and wants to
    # be asked before a command.
    allowed = {"allow": ["mcp__soyeht-workspace"], "ask": ["Bash"]}
    write_json(home / ".claude/settings.json", {"permissions": allowed, "env": {
        "ANTHROPIC_BASE_URL": url, "ANTHROPIC_AUTH_TOKEN": NO_KEY, "DISABLE_AUTOUPDATER": "1",
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}})


def configure_codex(home, workspaces, url):
    trusted = "".join(f'\n[projects.{json.dumps(str(folder))}]\ntrust_level = "trusted"\n'
                      for folder in workspaces)
    path = home / ".codex/config.toml"
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    path.write_text(f'''model = "{MODEL}"
model_provider = "{MODEL}"
cli_auth_credentials_store = "file"
check_for_update_on_startup = false

[analytics]
enabled = false

[model_providers.{MODEL}]
name = "{MODEL}"
base_url = "{url}/v1"
wire_api = "responses"
{trusted}''')


def free_port():
    with socket.create_server(("127.0.0.1", 0)) as probe:
        return probe.getsockname()[1]


def configure_opencode(home, _workspaces, url):
    # Its panes share a background service on one port, which may be the person's own.
    write_json(home / ".config/opencode/service.json", {"port": free_port()})
    write_json(home / ".config/opencode/opencode.json", {
        "autoupdate": False, "share": "disabled", "model": f"{MODEL}/{MODEL}",
        "provider": {MODEL: {
            "npm": "@ai-sdk/openai-compatible", "name": MODEL,
            "options": {"baseURL": f"{url}/v1", "apiKey": NO_KEY},
            "models": {MODEL: {"name": MODEL}}}}})


CLAUDE = Harness(
    "claude", ADAPTERS["claude"], "claude", configure=configure_claude,
    bound=CHOSEN, tells_turns=True, ready="(shift+tab to cycle)", release=Release(
        "2.1.354",
        "https://registry.npmjs.org/@anthropic-ai/claude-code-{name}/-/claude-code-{name}-{version}.tgz",
        "package/claude", {
            "linux-x86_64": Build("linux-x64", "sha512-+e00FMo3DM/JLED7xUdhsT7DGKgzGuCuFQ4TsRxb0OqI2YJU"
                                  "Kj2t6T4xUln5WAm3LEb9EMXOGCgA2hiUfhMDzQ=="),
            "linux-arm64": Build("linux-arm64", "sha512-7NuhmtpsLy/A4SAg7MU1StPMSjnu20Ax1tB3Y22a1rinZR9b"
                                 "h2xl58eqotU8hltbcrQfrhvHkeUa0tfPl0TL4A=="),
            "darwin-arm64": Build("darwin-arm64", "sha512-ssJKq5FuFMEhszkBsV61YFcT0slAqs6cpok9pzAVDIyW4V"
                                  "1lEFy+nnPfIxhXETD2DwMPHw7SexmAIRKNro++yQ=="),
            "win32-x86_64": Build("win32-x64", "sha512-X+y1l/wcy1xKjwT8hQmXp2zsD4BbX2wOSrJkopQ8Iodc"
                                  "7mvrf+RNM7Iqhtw5qT8PjMfYfnnmjtfTgyoP35owbw=="),
            "win32-arm64": Build("win32-arm64", "sha512-ekn2Ni4huU8nalrAu5Zsap6mnvs3G6SQ7CgF69vPWco"
                                 "uCbkp7vaZvWWIOw07Ik2Qkq6sa6UqPNOSe8pltR026Q=="),
        }))
CODEX = Harness(
    "codex", ADAPTERS["codex"], "codex", configure=configure_codex, bound=TOLD, tells_turns=True,
    new_session="/new",
    # It runs no hook of the launch before the person trusts it, once for a home.
    opening=(("hooks are new or changed", "2"), ("› 2. Trust all and continue", "\r")),
    # Its background server runs only from a complete installation.
    by_hand=("--no-daemon",),
    ready=f"{MODEL} default ·", release=Release(
        "0.179.0", "https://registry.npmjs.org/@openai/codex/-/codex-{version}-{name}.tgz",
        "package/vendor/{target}/bin/codex", {
            "linux-x86_64": Build("linux-x64", "sha512-4+3scHuHLyLkwveuIEifTvBeNJq+P66Y1S/e/b6DhJ07egob"
                                  "s0yjfLqDt4eLgrKHqGjjZOZGPC7D6ExlGWBMqA==", "x86_64-unknown-linux-musl"),
            "linux-arm64": Build("linux-arm64", "sha512-lC8ru79BqsM45MgS5GD7oRYKucRp7KrKrSPkk9WMecOZPJ2M"
                                 "9HQc/RAHn7kujvevS5UDQG1d+eBAExAvL9jTzg==", "aarch64-unknown-linux-musl"),
            "darwin-arm64": Build("darwin-arm64", "sha512-JOzMa/uSwC1HH4qnyNtWF9Mr5cwjF1ZEyC+JlahIja13aB"
                                  "w8K1rEKdSJhYSUddG2aprUwlaIPHAtjs8QSQjnMg==", "aarch64-apple-darwin"),
            "win32-x86_64": Build("win32-x64", "sha512-+5PWoSzczP4pq5IiBTSSyQme0kbpYBRYqKbpZ8lxkH3I"
                                  "nEa93WlHhYEAJ/yWem1zE2/YboHeF4hgoSC8Aj+mdg==", "x86_64-pc-windows-msvc"),
            "win32-arm64": Build("win32-arm64", "sha512-qD1noukqopmXQG7PXztLkEGFQGVZGck+AsR5wOgyzHL"
                                 "3nmSHzTkD58IEh1eFwHCOuj4fYcTdLDno6lqc1d51hQ==", "aarch64-pc-windows-msvc"),
        }))
OPENCODE = Harness(
    "opencode", NATIVE_HARNESSES["opencode"], "opencode", configure=configure_opencode,
    # What is new in its release, over the prompt at its second start in a home.
    opening=(("scroll ↑/↓", "\r"),),
    bound=CHOSEN, ready=f"Build · {MODEL}", leaves=("service", "stop"), release=Release(
        "2.2.5", "https://opencode.ai/files/bin/{version}/opencode-{name}", "opencode", {
            "linux-x86_64": Build("linux-x64-baseline.tar.gz",
                                  "sha256-CfRDAsEP0DaRL1nIH9Gu9d9F3Qb2SRl/nfybvip5YU4="),
            "linux-arm64": Build("linux-arm64.tar.gz",
                                 "sha256-WlKPQsr1dsbN7OahkesnPT21Tv+lUY4EAmhNj4AmrrY="),
            "darwin-arm64": Build("darwin-arm64.zip",
                                  "sha256-JbqZCJefp9dkeSyCWJtLV2irFREVTgMX2YqnfSFs52c="),
            "win32-x86_64": Build("windows-x64-baseline.zip",
                                  "sha256-OsyiCK15rdWa7RPQe34I3fJOCtu7f0SpExQI17PKZ80="),
            "win32-arm64": Build("windows-arm64.zip",
                                  "sha256-TkJqOdaFFrA2zSi1dMXOXztQhGq0YFIfg/JFj+fyQtg="),
        }))
CURSOR = Harness(
    "cursor", NATIVE_HARNESSES["cursor"], "cursor-agent", login="a Cursor account")
ANTIGRAVITY = Harness(
    "antigravity", NATIVE_HARNESSES["antigravity"], "agy", login="a Google account")
# The launch harnesses, in the order of the engine's own table (`terminal_foreground/harnesses.rs`).
HARNESSES = (CLAUDE, CODEX, CURSOR, OPENCODE, ANTIGRAVITY)
