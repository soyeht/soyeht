#!/usr/bin/env python3
"""Exercise the source side of moving a live session between computers (contract 26).

Two disposable services stand for the two computers, a bare repository is their `origin`, and each has
its own clone. The test is the carrier: it speaks the wire of the contract to the source and, with git
alone, checks that what the source packed can be carried. The target's own methods are slice M5.
"""
import hashlib
import json
import os
import struct
import subprocess
import time
import uuid
from pathlib import Path

from e2e import (
    PRODUCT_NAMES,
    TEST_ENGINE,
    Services,
    argument_parser,
    finish_report,
    describe_failure,
    require,
    require_binaries,
    send,
)
from e2e_agents import harness_registry, until
from e2e_platform import process_exists, read_exact, remove_directory, short_temp_root

GIT_ENVIRONMENT = {
    "GIT_AUTHOR_NAME": "Mover", "GIT_AUTHOR_EMAIL": "mover@example.invalid",
    "GIT_COMMITTER_NAME": "Mover", "GIT_COMMITTER_EMAIL": "mover@example.invalid",
    "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull,
}
PEER = {"engineId": "engine-target", "name": "Studio"}


def git(folder, *arguments):
    return subprocess.run(["git", *arguments], cwd=folder, check=True, capture_output=True,
                          text=True, env={**os.environ, **GIT_ENVIRONMENT}).stdout.strip()


def folder_hash(folder):
    """What the folder holds outside `.git`, name by name: the proof the source's files are as they were."""
    digest = hashlib.sha256()
    for path in sorted(p for p in Path(folder).rglob("*") if p.is_file() and ".git" not in p.parts):
        digest.update(str(path.relative_to(folder)).encode())
        digest.update(path.read_bytes())
    return digest.hexdigest()


def make_machines(base):
    """A bare `origin` and a clone of it for each machine; the source's clone carries uncommitted work."""
    origin = base / "origin.git"
    origin.mkdir(parents=True)
    git(origin, "init", "--bare", "-b", "main")
    seed = base / "seed"
    git(base, "clone", str(origin), str(seed))
    git(seed, "checkout", "-b", "main")
    (seed / "a.txt").write_text("one\n")
    git(seed, "add", "a.txt")
    git(seed, "commit", "-m", "baseline")
    git(seed, "push", "origin", "main")
    clones = {}
    for name in ("source", "target"):
        clones[name] = base / name
        git(base, "clone", str(origin), str(clones[name]))
    work = clones["source"]
    (work / "a.txt").write_text("one\ntwo\n")
    (work / "new.txt").write_text("new\n")
    (work / ".env").write_text("SECRET=1\n")
    return clones


class Carrier:
    """The client of one engine that speaks the move methods, with the attachment frames of a part."""

    def __init__(self, services, client):
        self.services = services
        self.client = client
        self.refresh()

    def refresh(self):
        cursor = self.client.snapshot()[0]["cursor"]
        self.client.pending.clear()
        self.client.call("events.subscribe", {"since": cursor})

    def reconnect(self, client):
        self.client = client
        self.refresh()

    def call(self, method, **params):
        return self.client.mutate(method, **params)

    def fail(self, method, **params):
        """The error a request is refused with, as `(kind, moveReason, message)`."""
        params.setdefault("idempotencyKey", str(uuid.uuid4()))
        client = self.client
        client.next += 1
        send(client.stream, {"jsonrpc": "2.0", "id": client.next, "method": method, "params": params})
        message = self.read_response(client.next)[0]
        require("error" in message, f"{method} was not refused: {message}")
        data = message["error"].get("data", {})
        return data.get("kind"), data.get("moveReason"), message["error"].get("message")

    def read_response(self, request_id):
        """The response to `request_id` and the attachment bytes that came before it, by id."""
        attachments = {}
        while True:
            kind, size = struct.unpack(">BI", read_exact(self.client.stream, 5))
            body = read_exact(self.client.stream, size)
            if kind == 3:
                header = str(uuid.UUID(bytes=body[:16]))
                attachments[header] = attachments.get(header, b"") + body[16:]
            elif kind == 1:
                message = json.loads(body)
                if message.get("id") == request_id:
                    return message, attachments
                self.client.pending.append(message)

    def part(self, move_id, artifact, index):
        client = self.client
        client.next += 1
        send(client.stream, {"jsonrpc": "2.0", "id": client.next, "method": "move.part.get",
                             "params": {"moveId": move_id, "artifact": artifact, "index": index}})
        message, attachments = self.read_response(client.next)
        require("error" not in message, f"move.part.get failed: {message}")
        result = message["result"]
        return result, attachments[result["data"]["attachmentId"]]

    def updated(self, move_id, state, seconds=30, reason=None):
        def matches(params):
            return (params["moveId"] == move_id and params["state"] == state
                    and (reason is None or params.get("reason") == reason))
        return self.client.wait_event("move.updated", matches, seconds,
                                      f"move {move_id} did not reach {state}")["params"]

    def status(self, move_id):
        moves = self.call("move.status", moveId=move_id)["moves"]
        return moves[0] if moves else None

    def pane(self, pane):
        return self.client.pane(pane)


class Machines:
    def __init__(self, binaries, base):
        self.binaries = binaries
        self.base = base
        self.clones = make_machines(base)
        self.source = None
        self.target = None
        self.carrier = None
        self.target_carrier = None

    def start(self):
        # Each machine is kept as soon as it is made, so a failure while the second is made or
        # started still closes the first.
        for name in ("source", "target"):
            services = Services(self.binaries, engine=TEST_ENGINE)
            setattr(self, name, services)
            services.install_fake_acp(self.binaries)
            services.start("ptyd")
            services.start("engine")
        self.carrier = Carrier(self.source, self.source.client("carrier"))
        self.target_carrier = Carrier(self.target, self.target.client("carrier"))
        harness_registry(self.source)

    def restart_source(self):
        self.carrier.reconnect(self.source.restart_engine())

    def close(self):
        failure = None
        for services in (self.source, self.target):
            if services is None:
                continue
            try:
                services.close()
            except Exception as error:
                failure = failure or error
        if failure:
            raise failure

    def agent(self, name):
        """A new agent pane in a workspace of its own over the source machine's clone (every pane shares it)."""
        folder = self.clones["source"]
        client = self.carrier.client
        workspace = client.mutate("workspace.create", name=name, path=str(folder))["workspace"]["workspaceId"]
        pane = client.mutate("pane.create", workspaceId=workspace, mode="agent", harness="test")["paneId"]
        until(lambda: client.pane(pane)["agent"].get("sessionId"), "the agent session did not open")
        return pane

    def prepare(self, pane, move_id, **extra):
        return self.carrier.call("move.prepare", paneId=pane, moveId=move_id, peer=PEER, **extra)


def verified_parts(carrier, manifest, move_id):
    """Reads every part and checks each hash and the whole, as a target would; returns the bytes by kind."""
    held = {}
    for artifact in manifest["artifacts"]:
        whole, data = hashlib.sha256(), b""
        require(artifact["parts"] == len(artifact["partHashes"]), "the parts do not match their hashes")
        for index, expected in enumerate(artifact["partHashes"]):
            part, bytes_ = carrier.part(move_id, artifact["kind"], index)
            require(part["sha256"] == expected and hashlib.sha256(bytes_).hexdigest() == expected,
                    f"part {index} of {artifact['kind']} differs from the manifest")
            whole.update(bytes_)
            data += bytes_
        require(whole.hexdigest() == artifact["sha256"] and len(data) == int(artifact["bytes"]),
                f"the {artifact['kind']} artifact differs from the manifest")
        held[artifact["kind"]] = data
    return held


def case_check_and_prepare(machines, results):
    carrier = machines.carrier
    pane = machines.agent("prepare")
    before_hash = folder_hash(machines.clones["source"])
    pid = carrier.pane(pane)["pid"]
    sheet = carrier.client.call("move.check", {"paneId": pane})
    require(sheet["movable"] and sheet["summary"]["branch"] == "main"
            and sheet["summary"]["leftBehind"]["secret"]["names"] == [".env"], f"the sheet: {sheet}")

    started = machines.prepare(pane, "move-prepare")
    require(started == {"moveId": "move-prepare", "state": "preparing"}, f"prepare answered {started}")
    prepared = carrier.updated("move-prepare", "prepared")
    manifest = prepared["manifest"]
    held = verified_parts(carrier, manifest, "move-prepare")

    # The agent is stopped, the pane says why, and the source's files are as they were.
    until(lambda: not process_exists(pid), "the fenced agent's process kept running")
    view = carrier.pane(pane)
    require(view["move"]["state"] == "prepared" and view["phrase"] == "Moving to Studio", f"pane: {view}")
    require(folder_hash(machines.clones["source"]) == before_hash, "the source's files changed")

    # What was packed carries: the bundle holds the head and the two snapshots, and the target clone,
    # which has only what origin has, can read them.
    bundle = machines.base / "move-prepare.bundle"
    bundle.write_bytes(held["git"])
    target = machines.clones["target"]
    git(target, "bundle", "verify", str(bundle))
    git(target, "fetch", str(bundle), "refs/soyeht/move/move-prepare/*:refs/soyeht/move/move-prepare/*")
    require(git(target, "rev-parse", "refs/soyeht/move/move-prepare/work^{tree}"),
            "the work snapshot did not reach the target clone")
    transcript = json.loads(held["transcript"])
    require(transcript["version"] == 1 and isinstance(transcript["messages"], list), "transcript artifact")
    # A carrier that missed the event reads the same manifest from move.status.
    reported = carrier.status("move-prepare")
    require(reported["state"] == "prepared" and reported["manifest"] == manifest, "move.status disagrees")
    require(machines.target_carrier.call("move.status")["moves"] == [], "the target knows of the move")
    carrier.call("move.cancel", moveId="move-prepare")
    carrier.updated("move-prepare", "released")
    results.append({"case": "check_prepare_parts_and_bundle", "passed": True})


def case_fence_table(machines, results):
    carrier = machines.carrier
    pane = machines.agent("fence")
    machines.prepare(pane, "move-fence")
    carrier.updated("move-fence", "prepared")
    calls = [
        ("pane.prompt", {"paneId": pane, "text": "hello"}),
        ("pane.input", {"paneId": pane, "bytes": "aGk="}),
        ("pane.config.set", {"paneId": pane, "configId": "model", "value": "model-b"}),
        ("pane.draft", {"paneId": pane, "active": True}),
        ("pane.close", {"paneId": pane}),
        ("pane.harness.switch", {"paneId": pane, "harness": "advertised"}),
    ]
    for method, params in calls:
        kind, _, message = carrier.fail(method, **params)
        require(kind == "pane_busy", f"{method} on a fenced pane answered {kind}")
        require(method == "pane.harness.switch" or message == "This session is moving to Studio.",
                f"{method} said {message}")
    carrier.call("pane.rename", paneId=pane, name="Renamed")
    carrier.client.call("pane.transcript", {"paneId": pane})
    require(carrier.pane(pane)["name"] == "Renamed", "a rename of a fenced pane was refused")
    carrier.call("move.cancel", moveId="move-fence")
    carrier.updated("move-fence", "released")
    results.append({"case": "fenced_pane_table", "passed": True})


def case_commit(machines, results):
    carrier = machines.carrier
    pane = machines.agent("commit")
    before_hash = folder_hash(machines.clones["source"])
    machines.prepare(pane, "move-commit")
    carrier.updated("move-commit", "prepared")
    key = str(uuid.uuid4())
    answer = carrier.call("move.commit", moveId="move-commit", idempotencyKey=key)
    require(answer["state"] == "committing", f"commit answered {answer}")
    require(carrier.call("move.commit", moveId="move-commit", idempotencyKey=key) == answer,
            "the same key was not the same answer")
    committed = carrier.updated("move-commit", "committed")
    require(committed["commitSeq"] == "1", f"commitSeq: {committed}")
    require(carrier.pane(pane)["move"]["state"] == "committed", "the pane is not the record")
    require(folder_hash(machines.clones["source"]) == before_hash, "commit changed the source's files")
    # The target has what it needs once the source commits: the artifacts are taken away.
    until(lambda: not (machines.source.data / "moves" / "move-commit").exists(),
          "the artifacts of a committed move were kept")
    kind, reason, message = carrier.fail("pane.prompt", paneId=pane, text="hi")
    require(kind == "pane_busy" and message == "This session moved to Studio.", f"record said {message}")
    kind, reason, _ = carrier.fail("move.cancel", moveId="move-commit")
    require(kind == "move_refused" and reason == "already_moved", f"plain cancel: {kind} {reason}")
    kind, reason, _ = carrier.fail("move.cancel", moveId="move-commit", force=True)
    require(kind == "move_refused" and reason == "lease_running", f"early force: {kind} {reason}")
    carrier.call("move.cancel", moveId="move-commit", targetCancelled=True)
    carrier.updated("move-commit", "released")
    until(lambda: carrier.pane(pane)["agent"].get("sessionId") and "move" not in carrier.pane(pane),
          "the agent did not resume after the target cancelled")
    require(folder_hash(machines.clones["source"]) == before_hash, "release changed the source's files")
    results.append({"case": "commit_record_and_cancel", "passed": True})


def case_forced_release(machines, results):
    carrier = machines.carrier
    # The engine counts whole seconds from the commit: the lease is longer than the sheet it is asked on.
    (machines.source.data / "test-move-lease-sec").write_text("5")
    pane = machines.agent("lease")
    machines.prepare(pane, "move-lease")
    carrier.updated("move-lease", "prepared")
    carrier.call("move.commit", moveId="move-lease")
    committed = carrier.updated("move-lease", "committed")
    require(int(committed["commitSeq"]) >= 1, "commitSeq missing")
    kind, reason, _ = carrier.fail("move.cancel", moveId="move-lease", force=True)
    require(reason == "lease_running", f"force before the lease ended: {kind} {reason}")
    time.sleep(6.2)
    carrier.call("move.cancel", moveId="move-lease", force=True)
    released = carrier.updated("move-lease", "released")
    require(released.get("reason") == "forced", f"released: {released}")
    until(lambda: carrier.pane(pane)["state"] != "dead", "the agent did not resume after a forced release")
    (machines.source.data / "test-move-lease-sec").unlink()
    results.append({"case": "forced_release_after_the_lease", "passed": True})


def case_changed_since_prepare(machines, results):
    carrier = machines.carrier
    pane = machines.agent("changed")
    machines.prepare(pane, "move-changed")
    carrier.updated("move-changed", "prepared")
    new = machines.clones["source"] / "new.txt"
    original = new.read_text()
    new.write_text("changed since the capture\n")
    carrier.call("move.commit", moveId="move-changed")
    back = carrier.updated("move-changed", "prepared", reason="changed_since_prepare")
    require(back["state"] == "prepared" and carrier.pane(pane)["move"]["state"] == "prepared", "not prepared")
    carrier.call("move.cancel", moveId="move-changed")
    carrier.updated("move-changed", "released")
    require(new.read_text() == "changed since the capture\n", "the source's file was touched")
    new.write_text(original)
    results.append({"case": "folder_changed_between_prepare_and_commit", "passed": True})


def case_restarts(machines, results):
    carrier = machines.carrier
    pane = machines.agent("restart")
    session = carrier.pane(pane)["agent"]["sessionId"]
    machines.prepare(pane, "move-restart")
    carrier.updated("move-restart", "prepared")
    generation = carrier.pane(pane)["generation"]
    machines.restart_source()
    time.sleep(2)
    view = carrier.pane(pane)
    require(view["move"]["state"] == "prepared" and view["generation"] == generation
            and view["phrase"] == "Moving to Studio", f"the fence did not survive a restart: {view}")
    require(carrier.status("move-restart")["state"] == "prepared", "the move did not survive a restart")
    require(carrier.fail("pane.prompt", paneId=pane, text="hi")[0] == "pane_busy", "prompt after restart")

    # A restart while the commit reads the folder: prepared again, and the carrier asks again.
    (machines.source.data / "test-move-commit-delay-ms").write_text("60000")
    carrier.call("move.commit", moveId="move-restart")
    require(carrier.status("move-restart")["state"] == "committing", "commit did not start")
    machines.restart_source()
    until(lambda: (carrier.status("move-restart") or {}).get("state") == "prepared",
          "a commit that was reading did not go back to prepared")
    (machines.source.data / "test-move-commit-delay-ms").unlink()
    carrier.call("move.commit", moveId="move-restart")
    committed = carrier.updated("move-restart", "committed")

    # A committed move stays committed across a restart, with its commitSeq, and the agent stays down.
    machines.restart_source()
    time.sleep(2)
    again = carrier.status("move-restart")
    require(again["state"] == "committed" and again["commitSeq"] == committed["commitSeq"],
            f"committed did not survive a restart: {again}")
    require(carrier.pane(pane)["move"]["state"] == "committed", "the record did not survive")
    carrier.call("move.cancel", moveId="move-restart", targetCancelled=True)
    carrier.updated("move-restart", "released")
    until(lambda: carrier.pane(pane)["agent"].get("sessionId") == session,
          "the native session was not kept by a release")
    results.append({"case": "fence_and_states_survive_restarts", "passed": True})


def case_identity_and_limits(machines, results):
    carrier = machines.carrier
    first, second = machines.agent("identity-one"), machines.agent("identity-two")
    key = str(uuid.uuid4())
    one = carrier.call("move.prepare", paneId=first, moveId="move-identity", peer=PEER, idempotencyKey=key)
    require(carrier.call("move.prepare", paneId=first, moveId="move-identity", peer=PEER,
                         idempotencyKey=key) == one, "the same key was not the same answer")
    require(carrier.fail("move.prepare", paneId=second, moveId="move-identity", peer=PEER)[0]
            == "idempotency_conflict", "a moveId was reused for another pane")
    carrier.updated("move-identity", "prepared")
    third = machines.agent("identity-three")
    machines.prepare(second, "move-identity-two")
    carrier.updated("move-identity-two", "prepared")
    require(carrier.fail("move.prepare", paneId=third, moveId="move-identity-three", peer=PEER)[1]
            == "too_many_moves", "a third open move was accepted")
    for move_id in ("move-identity", "move-identity-two"):
        carrier.call("move.cancel", moveId=move_id)
        carrier.updated(move_id, "released")
    results.append({"case": "move_id_binding_and_open_move_limit", "passed": True})


def settled(carrier, move_id, state):
    """The move's status once it is `state`: read from the engine, never waited for as an event, which
    a client that connected after it was written does not receive."""
    def reached():
        status = carrier.status(move_id)
        return status if status and status["state"] == state else None

    return until(reached, f"{move_id} did not reach {state}", seconds=60)


def case_restart_while_packing(machines, results):
    carrier = machines.carrier
    pane = machines.agent("packing")
    delay = machines.source.data / "test-move-pack-delay-ms"
    delay.write_text("60000")
    machines.prepare(pane, "move-packing")
    require(carrier.status("move-packing")["state"] == "preparing", "the move is not preparing")
    require(carrier.fail("pane.prompt", paneId=pane, text="hi")[0] == "pane_busy", "no fence while packing")
    delay.unlink()
    machines.restart_source()
    # The fence held while the engine was away, and the packing starts again by itself.
    require(carrier.fail("pane.prompt", paneId=pane, text="hi")[0] == "pane_busy",
            "the fence did not hold across the restart")
    settled(carrier, "move-packing", "prepared")
    require(carrier.pane(pane)["move"]["state"] == "prepared", "the pane does not carry the move")
    carrier.call("move.cancel", moveId="move-packing")
    settled(carrier, "move-packing", "released")
    results.append({"case": "engine_restarted_while_packing", "passed": True})


def case_carrier_killed_at_each_state(machines, results):
    """The carrier's connection ends at each state; the next client finishes the move from the engine."""
    pane = machines.agent("carrier-killed")
    source = machines.source

    def next_carrier(name):
        machines.carrier.client.close()
        machines.carrier = Carrier(source, source.client(name))
        return machines.carrier

    (source.data / "test-move-pack-delay-ms").write_text("4000")
    machines.prepare(pane, "move-killed")
    carrier = next_carrier("carrier-after-preparing")
    require(carrier.status("move-killed")["state"] == "preparing", "state after the first kill")
    prepared = settled(carrier, "move-killed", "prepared")
    (source.data / "test-move-pack-delay-ms").unlink()
    # A carrier that missed the event reads the manifest from move.status and finishes the copy.
    carrier = next_carrier("carrier-after-prepared")
    require(carrier.status("move-killed")["manifest"] == prepared["manifest"],
            "the next client could not read the manifest")
    verified_parts(carrier, prepared["manifest"], "move-killed")
    (source.data / "test-move-commit-delay-ms").write_text("4000")
    carrier.call("move.commit", moveId="move-killed")
    carrier = next_carrier("carrier-after-commit")
    require(carrier.status("move-killed")["state"] == "committing", "state after the commit call")
    committed = settled(carrier, "move-killed", "committed")
    (source.data / "test-move-commit-delay-ms").unlink()
    carrier = next_carrier("carrier-after-committed")
    again = carrier.status("move-killed")
    require(again["state"] == "committed" and again["commitSeq"] == committed["commitSeq"], f"{again}")
    carrier.call("move.cancel", moveId="move-killed", targetCancelled=True)
    settled(carrier, "move-killed", "released")
    results.append({"case": "carrier_killed_at_each_state", "passed": True})


CASES = [case_check_and_prepare, case_fence_table, case_commit, case_forced_release,
         case_changed_since_prepare, case_restarts, case_restart_while_packing,
         case_carrier_killed_at_each_state, case_identity_and_limits]


def main():
    args = argument_parser(__doc__).parse_args()
    binaries = args.bin_dir.resolve()
    require_binaries(binaries, (*PRODUCT_NAMES, TEST_ENGINE, "soyeht-fake-acp"),
                     "build the workspace and `soyeht-engine-test` (--features test-hooks) first")
    started, results, failure = time.monotonic(), [], None
    base = short_temp_root() / f"sn-move-{uuid.uuid4()}"
    machines = None
    try:
        machines = Machines(binaries, base)
        machines.start()
        for case in CASES:
            case(machines, results)
    except Exception as error:
        failure = describe_failure(error)
    finally:
        try:
            if machines is not None:
                machines.close()
        except Exception as error:
            failure = failure or f"cleanup failed: {error}"
        remove_directory(base)
    report = {"passed": failure is None and len(results) == len(CASES),
              "seconds": round(time.monotonic() - started, 2), "results": results}
    if failure:
        report["error"] = failure
    finish_report(report, args.report)


if __name__ == "__main__":
    main()
