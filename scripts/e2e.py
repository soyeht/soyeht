#!/usr/bin/env python3
"""Run the six slice-one acceptances with isolated services (launchd on macOS)."""
import argparse
import base64
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import tempfile
import time
import uuid
from pathlib import Path

from e2e_platform import (
    MACOS,
    WINDOWS,
    connect_endpoint,
    executable,
    make_launcher,
    read_exact,
    remove_directory,
    require,
    short_temp_root,
)
from generated_profile import ENGINE_LOG, ENGINE_SOCKET, PROFILES, PTYD_LOG, PTYD_SOCKET

LOG_FILES = {"engine": ENGINE_LOG, "ptyd": PTYD_LOG}
DEV_LAUNCHD_PREFIX = PROFILES["dev"]["launchdPrefix"]

ROOT = Path(__file__).resolve().parents[1]
PRODUCT_NAMES = ("soyeht", "soyeht-engine", "soyeht-mcp", "soyeht-ptyd")
PRODUCT_EXECUTABLES = tuple(executable(name) for name in PRODUCT_NAMES)
# The engine with the test hooks installed (ADR 0091); built with `--features test-hooks`.
TEST_ENGINE = "soyeht-engine-test"


def send(stream, value):
    body = json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode()
    require(len(body) <= 1048576, "test request exceeds JSON limit")
    stream.sendall(struct.pack(">BI", 1, len(body)) + body)


def receive(stream):
    kind, size = struct.unpack(">BI", read_exact(stream, 5))
    maximum = {1: 1048576, 2: 16 + 65536, 3: 16 + 262144}.get(kind)
    require(maximum is not None and size <= maximum, "invalid frame header")
    body = read_exact(stream, size)
    if kind == 1:
        return json.loads(body)
    require(kind == 2 and size >= 16, "unexpected binary frame")
    pane_ref, generation, offset = struct.unpack(">IIQ", body[:16])
    return {"binaryPaneRef": pane_ref, "generation": generation,
            "offset": offset, "bytes": body[16:]}


class Client:
    def __init__(self, data, name="acceptance", capabilities=None):
        self.stream = connect_endpoint(data / ENGINE_SOCKET)
        try:
            require(receive(self.stream).get("method") == "auth.challenge", "missing challenge")
            self.next = 0
            self.pending = []
            hello = {"client": name, "clientVersion": "1", "protocolVersion": 1}
            if capabilities is not None:
                hello["capabilities"] = capabilities
            self.welcome = self.call("hello", hello)
        except BaseException:
            self.stream.close()
            raise

    def close(self):
        self.stream.close()

    def call(self, method, params):
        self.next += 1
        send(self.stream, {"jsonrpc": "2.0", "id": self.next, "method": method, "params": params})
        while True:
            message = receive(self.stream)
            if message.get("id") == self.next:
                require("error" not in message, f"RPC failed: {method}")
                return message["result"]
            self.pending.append(message)

    def wait_event(self, method, matches=None, seconds=15, message=None):
        """Take the next message of `method` whose params satisfy `matches`, within `seconds`.

        Looks in `pending` first, then reads the stream. Every other message is skipped
        but stays in `pending`, in order, for the caller to inspect. A message of the
        expected method that `matches` refuses is skipped like any other. On a timeout
        the failure names the method and the methods skipped.
        """
        deadline = time.monotonic() + seconds
        examined = 0
        while True:
            for index in range(examined, len(self.pending)):
                event = self.pending[index]
                if event.get("method") == method and (
                        matches is None or matches(event.get("params", {}))):
                    del self.pending[index]
                    return event
            examined = len(self.pending)
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            previous = self.stream.gettimeout()
            self.stream.settimeout(remaining)
            try:
                self.pending.append(receive(self.stream))
            except socket.timeout:
                break
            finally:
                self.stream.settimeout(previous)
        skipped = ", ".join(sorted({m.get("method", "<binary frame>") for m in self.pending}))
        raise AssertionError(
            f"{message or 'expected event not received'}: waited {seconds}s for {method}; "
            f"skipped {len(self.pending)} message(s) ({skipped or 'none'})")

    def mutate(self, method, **params):
        params.setdefault("idempotencyKey", str(uuid.uuid4()))
        return self.call(method, params)

    def snapshot(self):
        self.pending.clear()
        result = self.call("state.snapshot", {})
        parts = [p["params"] for p in self.pending if p.get("method") == "state.snapshot_part"]
        require(len(parts) == result["parts"], "incomplete snapshot")
        sections = {}
        for index, part in enumerate(parts):
            require(part["snapshotId"] == result["snapshotId"] and part["index"] == index
                    and part["of"] == len(parts), "inconsistent snapshot parts")
            sections.setdefault(part["section"], []).extend(part["data"])
        return result, sections

    def pane(self, pane_id):
        return next((p for p in self.snapshot()[1]["panes"] if p["paneId"] == pane_id), None)

    def replay(self, pane_id, origin="tail", keep=4096):
        """The retained output of a terminal pane: the subscription, its last `keep` bytes, the gaps."""
        self.pending.clear()
        info = self.call("pane.stream.subscribe", {"paneId": pane_id, "from": origin})
        # Frames from an older mapping can precede the response to this request.
        messages = iter(self.pending)
        next_offset = None
        gaps = 0
        tail = bytearray()
        while True:
            message = next(messages, None)
            if message is None:
                message = receive(self.stream)
            if "bytes" in message:
                if message["binaryPaneRef"] != info["binaryPaneRef"]:
                    continue
                require(next_offset == message["offset"], "terminal output skipped or repeated bytes")
                require(message["generation"] == info["generation"], "terminal generation mismatch")
                next_offset += len(message["bytes"])
                tail.extend(message["bytes"])
                del tail[:-keep]
                continue
            params = message.get("params", {})
            if params.get("streamId") != info["streamId"]:
                continue
            if message.get("method") == "stream.replay_start":
                next_offset = int(params["fromOffset"])
                require(params["reset"] == (origin == "tail"), "wrong replay reset policy")
            elif message.get("method") == "stream.gap":
                require(next_offset == int(params["fromOffset"]), "gap starts at wrong offset")
                require(int(params["toOffset"]) > next_offset, "empty gap")
                next_offset = int(params["toOffset"])
                gaps += 1
            elif message.get("method") == "stream.replay_done":
                require(next_offset == int(params["nextOffset"]) == int(info["nextOffset"]),
                        "replay completion does not match its full interval")
                return info, bytes(tail), gaps


def programs_directory():
    """One executable directory per checkout, outside every privacy-protected folder.

    macOS privacy (TCC) records each executable path that asks for a protected
    resource. A fresh copy per run would add a new record every run, and a copy
    inside the checkout would itself sit in Documents when the checkout does.
    Runs stay isolated: each has its own data directory, sockets and launchd
    labels, and only these read-only executables are shared.
    """
    checkout = hashlib.sha256(str(ROOT).encode()).hexdigest()[:16]
    return Path.home() / "Library/Caches/soyeht-e2e" / checkout / "bin"


def stage_programs(binaries, names=PRODUCT_EXECUTABLES):
    directory = programs_directory()
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    for name in names:
        source, target = binaries / name, directory / name
        content = source.read_bytes()
        if target.is_file() and target.read_bytes() == content:
            continue
        # Replace by rename: a concurrent run keeps executing the old file.
        with tempfile.NamedTemporaryFile(dir=directory, prefix=f".{name}.", delete=False) as staged:
            staged.write(content)
        os.chmod(staged.name, 0o700)
        os.replace(staged.name, target)
    return directory


def empty_home_variables(home):
    """The variables that point a program at `home`, so it finds none of the person's files.

    Rust's `home_dir()` reads `USERPROFILE` on Windows, and the Cursor usage source reads
    `%APPDATA%`; the engine's own data directory (`%LOCALAPPDATA%`) is always given with
    `--data-dir`, so pointing both at the empty home changes nothing else. Elsewhere `HOME` is
    enough, unless the person's own environment sets an `XDG_*` directory (not isolated).
    """
    variables = {"HOME": str(home)}
    if WINDOWS:
        roaming, local = home / "AppData/Roaming", home / "AppData/Local"
        for directory in (roaming, local):
            directory.mkdir(mode=0o700, parents=True)
        variables.update(USERPROFILE=str(home), APPDATA=str(roaming), LOCALAPPDATA=str(local))
    return variables


class Services:
    def __init__(self, binaries, engine="soyeht-engine", home=None):
        """`home` is the services' home directory: by default an empty one of this run.

        The engine reads the subscription usage of the home's person as soon as it starts: their
        credential files, their keychain and, on macOS, their browsers' cookies. With the
        person's own home an acceptance would read their accounts, and macOS privacy would see
        the engine ask for other apps' data (`tcc_guard.py`). Only a run that drives the
        person's real harnesses passes `Path.home()`.
        """
        identity = str(uuid.uuid4())
        # Keep Unix socket paths below the macOS sockaddr_un limit.
        self.data = short_temp_root() / f"sn-e2e-{identity}"
        self.data.mkdir(mode=0o700)
        self.data = self.data.resolve()
        try:
            self.prepare(binaries, engine, home, identity)
        except BaseException:
            # Nothing has started, and the caller has no services to close.
            remove_directory(self.data)
            raise

    def prepare(self, binaries, engine, home, identity):
        """Fills the run's folder and defines the two services."""
        if home is None:
            home = self.data / "home"
            home.mkdir(mode=0o700)
            home_variables = empty_home_variables(home)
        else:
            home_variables = {"HOME": str(home), **({"USERPROFILE": str(home)} if WINDOWS else {})}
        self.home = home
        shell_config=self.data/"shell-config"
        shell_config.mkdir(mode=0o700)
        (shell_config/".zshrc").write_text("PROMPT='E2E_READY> '\nRPROMPT=''\nHISTFILE=''\nSAVEHIST=0\n")
        # Per-run fakes and PATH entries; the product executables live in
        # `self.programs`, which is stable for this checkout.
        self.binaries=self.data / "bin"
        self.binaries.mkdir(mode=0o700)
        # Only macOS privacy (TCC) needs a stable copy; elsewhere the build's own are used.
        staged = (*PRODUCT_EXECUTABLES, executable(engine))
        self.programs = stage_programs(binaries, staged) if MACOS else binaries
        self.ptyd_version = int(subprocess.check_output(
            [str(self.programs / executable("soyeht-ptyd")), "--protocol-version"], text=True))
        self.launcher = make_launcher(
            self.data, f"{DEV_LAUNCHD_PREFIX}.e2e.{identity}", self.programs / executable("soyeht"))
        self.clients = []
        self.definitions = {}
        for component in ("ptyd", "engine"):
            program = engine if component == "engine" else "soyeht-ptyd"
            argv = [self.programs / executable(program), "--data-dir", self.data]
            if component == "engine":
                argv.extend(["--listen", "127.0.0.1:0"])
            self.definitions[component] = (
                argv, {**home_variables, "ZDOTDIR": str(shell_config)})
            self.set_environment(component)

    def set_environment(self, component, **values):
        """Add environment variables to a service before it starts."""
        argv, environment = self.definitions[component]
        environment.update(values)
        self.launcher.define(component, argv, environment, self.data / LOG_FILES[component])

    def prepend_path(self, component, directory):
        """Put `directory` first on a service's PATH, ahead of the launcher's base PATH."""
        self.set_environment(component, PATH=f"{directory}{os.pathsep}{self.launcher.base_path}")

    def start(self, component):
        require(not self.launcher.exists(component), "test service already exists")
        self.launcher.start(component)

    def stop(self, component):
        if self.launcher.exists(component):
            self.launcher.stop(component)

    def stop_engine(self):
        self.launcher.stop("engine")

    def client(self, name="acceptance", capabilities=None):
        deadline = time.monotonic() + 20
        while True:
            try:
                client = Client(self.data, name, capabilities)
                self.clients.append(client)
                return client
            except (OSError, EOFError):
                require(time.monotonic() < deadline, "engine readiness timeout")
                time.sleep(0.05)

    def restart_engine(self):
        client = self.client()
        generation = client.call("engine.status", {})["generation"]
        client.close()
        self.launcher.crash("engine")
        deadline = time.monotonic() + 20
        while True:
            try:
                client = self.client()
                if client.call("engine.status", {})["generation"] > generation:
                    return client
                client.close()
            except (OSError, EOFError):
                pass
            require(time.monotonic() < deadline, "the engine did not restart")
            time.sleep(0.05)

    def cli(self, *args):
        output = subprocess.run([str(self.programs / executable("soyeht")), "--profile", "dev",
                                 "--data-dir", str(self.data), *args], cwd=self.data,
                                capture_output=True, check=True)
        return json.loads(output.stdout)

    def install_fake_acp(self, binaries):
        """Puts the fake ACP agent where the harness registry of a run looks for it."""
        fake = executable("soyeht-fake-acp")
        shutil.copy2(binaries / fake, self.binaries / fake)

    def close_supervised_processes(self):
        try:
            with connect_endpoint(self.data / PTYD_SOCKET, timeout=5, proved=True) as stream:
                # The supervisor lets a hello raise its generation by a step, not by any number.
                registry = json.loads((self.data / "ptyd-registry.json").read_text())
                send(stream, {"method": "hello", "params": {"version": self.ptyd_version, "engine_generation": registry["engine_generation"] + 1}})
                require(receive(stream)["status"] == "welcome", "cleanup supervisor handshake")
                send(stream, {"method": "list"})
                for instance in receive(stream)["value"]:
                    send(stream, {"method": "close", "params": {"instance_id": instance["instance_id"]}})
                    require(receive(stream)["status"] == "ok", "cleanup process close")
        except (OSError, EOFError):
            pass

    def close(self, last=lambda: None):
        """Stops the run and removes its folder; `last` runs between the two, for what a pane's
        program left running outside its pane. A step that fails does not keep the next ones from
        running: the first failure is raised at the end, and a later one is printed."""
        mismatches, failure = [], None
        for step in (
            *(client.close for client in self.clients),
            lambda: self.stop("engine"),
            lambda: mismatches.extend(self.contract_mismatches()),
            self.close_supervised_processes,
            lambda: self.stop("ptyd"),
            last,
            # Every service has exited by now, so no process holds a file of the folder.
            lambda: remove_directory(self.data),
        ):
            try:
                step()
            except BaseException as error:
                if failure:
                    print(f"the cleanup of the run also failed: {describe_failure(error)}", flush=True)
                failure = failure or error
        if failure:
            raise failure
        require(not mismatches, "the engine sent what the contract does not describe: " + "".join(mismatches[:1]))

    def contract_mismatches(self):
        """The engine, built with `contract-checks`, logs each event or result that breaks the contract."""
        # The engine rotates its log: the file and up to four older files beside it.
        logs = [self.data / ENGINE_LOG, *(self.data / f"{ENGINE_LOG}.{n}" for n in range(1, 5))]
        lines = [line for log in logs if log.is_file() for line in log.read_text(errors="replace").splitlines()]
        return [line for line in lines if "engine.contract_mismatch" in line]


def wait_pane(client, pane_id):
    deadline = time.monotonic() + 15
    while True:
        pane = client.pane(pane_id)
        if pane and pane.get("pid") and b"E2E_READY>" in client.replay(pane_id)[1]:
            return pane
        require(time.monotonic() < deadline, "shell was not adopted")
        time.sleep(0.05)


def acceptances(services, results):
    created = services.cli("pane", "create", "--shell", "--idempotency-key", "acceptance-create")
    pane_id = created["paneId"]
    writer = services.client("writer")
    original = wait_pane(writer, pane_id)
    writer.mutate("pane.input", paneId=pane_id, bytes=base64.b64encode(b"printf 'ACCEPTANCE_SCREEN\\n'\n").decode())
    deadline = time.monotonic() + 15
    while True:
        _, tail, _ = writer.replay(pane_id)
        if b"ACCEPTANCE_SCREEN" in tail:
            break
        require(time.monotonic() < deadline, "shell output did not arrive")
        time.sleep(0.05)
    writer.close()
    writer = services.client("writer")
    require(wait_pane(writer, pane_id)["pid"] == original["pid"], "closing the client replaced the shell")
    require(b"ACCEPTANCE_SCREEN" in writer.replay(pane_id)[1], "reopened client lost its screen")
    results.append({"acceptance": 1, "name": "reopen_client", "passed": True})

    observer = services.restart_engine()
    restored = wait_pane(observer, pane_id)
    require(restored["pid"] == original["pid"] and restored["generation"] == original["generation"],
            "engine restart replaced its live shell")
    results.append({"acceptance": 2, "name": "launchd_adoption", "passed": True})

    observer.close()
    writer = services.client("writer")
    workspace = original["workspaceId"]
    writer.mutate("workspace.rename", workspaceId=workspace, name="While disconnected")
    observer = services.client("observer")
    snapshot, state = observer.snapshot()
    require(next(w for w in state["workspaces"] if w["workspaceId"] == workspace)["name"] == "While disconnected",
            "snapshot omitted a disconnected change")
    for index in range(4):
        writer.mutate("workspace.rename", workspaceId=workspace, name=f"Replay {index}")
    observer.pending.clear()
    observer.call("events.subscribe", {"since": snapshot["cursor"]})
    events = [m for m in observer.pending if m.get("method") == "workspace.renamed"]
    require([m["params"]["workspace"]["name"] for m in events] == [f"Replay {i}" for i in range(4)],
            "snapshot-to-subscription lost or duplicated a change")
    observer.pending.clear()
    ids = [int(m["params"]["eventId"]) for m in events]
    require(ids == sorted(set(ids)) and ids[0] > int(snapshot["cursor"]), "event cursor is not exclusive and monotonic")
    writer.mutate("workspace.rename", workspaceId=workspace, name="Live")
    # Only other methods are skipped: a duplicate or out-of-order rename is the next
    # `workspace.renamed` and fails the checks below.
    live = observer.wait_event("workspace.renamed", message="live event did not follow replay")
    require(live["params"]["workspace"]["name"] == "Live"
            and int(live["params"]["eventId"]) > ids[-1], "live event did not follow replay")
    results.append({"acceptance": 3, "name": "snapshot_then_events", "passed": True})

    writer.mutate("pane.close", paneId=pane_id)
    observer.wait_event("pane.closed", lambda params: params.get("paneId") == pane_id,
                        message="other client did not receive the close event")
    require(writer.pane(pane_id) is None and observer.pane(pane_id) is None, "closed pane remains visible")
    writer = services.restart_engine()
    require(writer.pane(pane_id) is None, "closed pane resurrected after restart")
    results.append({"acceptance": 4, "name": "close_is_durable", "passed": True})

    params = {"workspaceId": workspace, "mode": "terminal", "idempotencyKey": "duplicate-create"}
    first = writer.call("pane.create", params)
    require(writer.call("pane.create", params) == first, "duplicate request returned another pane")
    pane_id = first["paneId"]
    wait_pane(writer, pane_id)
    require(len(writer.snapshot()[1]["panes"]) == 1, "duplicate creation left multiple panes")
    registry = json.loads((services.data / "ptyd-registry.json").read_text())
    require(sum(not p["closed"] for p in registry["instances"].values()) == 1, "duplicate creation left multiple processes")
    results.append({"acceptance": 5, "name": "create_is_idempotent", "passed": True})

    before, _, _ = writer.replay(pane_id)
    command=b"sleep 0.2; head -c 9437184 /dev/zero; printf done > overflow.done\n"
    accepted=writer.mutate("pane.input", paneId=pane_id,bytes=base64.b64encode(command).decode())
    require(accepted["acceptedBytes"]==len(command),"overflow command was only partially accepted")
    services.stop_engine()
    deadline = time.monotonic() + 20
    while not (services.data / "overflow.done").exists():
        if time.monotonic() >= deadline:
            raise AssertionError("full supervisor buffer blocked the shell")
        time.sleep(0.05)
    services.start("engine")
    writer = services.client("writer")
    deadline = time.monotonic() + 20
    while True:
        _, state = writer.snapshot()
        stream = next(s for s in state["streams"] if s["paneId"] == pane_id)
        if int(stream["nextOffset"]) >= 9437184:
            break
        require(time.monotonic() < deadline, "retained output was not ingested")
        time.sleep(0.05)
    _, _, gaps = writer.replay(pane_id, {"streamId": before["streamId"], "offset": before["nextOffset"]})
    require(gaps > 0, "overflow did not produce an explicit gap")
    results.append({"acceptance": 6, "name": "overflow_reports_gap", "passed": True})
    writer.mutate("pane.close", paneId=pane_id)
    return results


def argument_parser(description, bin_dir=ROOT / "engine/target/debug"):
    """The parser every acceptance script starts from: where the programs are, where to report."""
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--bin-dir", type=Path, default=bin_dir)
    parser.add_argument("--report", type=Path)
    return parser


def require_binaries(binaries, names, hint):
    require(all((binaries / executable(name)).is_file() for name in names), hint)


def staged_programs(bin_dir, names, hint):
    """The folder a test starts `names` from: `bin_dir` as it is, or on macOS the stable copy of them
    that the suites start, so the TCC guard around the suites sees this run too."""
    binaries = bin_dir.resolve()
    require_binaries(binaries, names, hint)
    return stage_programs(binaries, tuple(map(executable, names))) if MACOS else binaries


def finish_report(report, path):
    """Writes the report where asked, prints it, and fails the run unless it passed."""
    if path:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))
    if not report["passed"]:
        raise SystemExit(1)


def describe_failure(error):
    return f"{type(error).__name__}: {error}"


def finish_timed_report(report, started, path):
    """Closes a report that holds an `error` when the run failed: pass flag, duration, output."""
    report["passed"] = "error" not in report
    report["seconds"] = round(time.monotonic() - started, 2)
    finish_report(report, path)


def run_suite(services, setup, run, expected, report_path):
    """Starts the supervisor and the engine, runs `run(results)` and reports `expected` results.

    `setup` runs first; the services are closed at the end whatever happens. The first failure is
    the report's `error`; one of the cleanup after it is told beside it.
    """
    started, results, failures = time.monotonic(), [], {}
    try:
        setup()
        services.start("ptyd")
        services.start("engine")
        run(results)
    except Exception as error:
        failures["error"] = describe_failure(error)
    finally:
        try:
            services.close()
        except Exception as error:
            failures["cleanupError" if failures else "error"] = f"cleanup failed: {error}"
    report = {
        "passed": not failures and len(results) == expected,
        "seconds": round(time.monotonic() - started, 2),
        "results": results,
        **failures,
    }
    finish_report(report, report_path)


def main():
    args = argument_parser(__doc__).parse_args()
    binaries = args.bin_dir.resolve()
    require_binaries(binaries, PRODUCT_NAMES, "build workspace binaries before running acceptances")
    services = Services(binaries)

    def run(results):
        services.client().close()
        acceptances(services, results)

    run_suite(services, lambda: None, run, 6, args.report)


if __name__ == "__main__":
    main()
