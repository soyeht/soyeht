#!/usr/bin/env python3
"""Real harness programs in terminal panes, with no login: the rig of terminal messaging.

A disposable supervisor and engine start real, pinned harness programs in terminal panes, as the
new-pane form does (`pane.create` with `mode: terminal` and a `harness`). Their home is an empty
folder of the run and their model is a stand-in server on the loopback address
(`e2e_model_server.py`), so a run spends no account and reads nothing of the person's. The
acceptances are the `ACCEPTANCES` list, in order: each is a function of the `Rig`.

A harness that needs a login cannot run here. It is named in the report's `skipped` with the
reason, like one whose pinned release is not installed. `--require stand-in` fails the run when a
harness that needs no login was skipped, and `--require all` when any was. `--install` fetches the
missing pinned releases first (`e2e_terminal_harnesses.py`); nothing else uses the network, and on
Linux the run cannot: it leaves the network behind before it starts anything (`leave_network`).

Set SOYEHT_REAL_ACP=1 to run it. On a Mac some of these programs look for a keychain in the home
they are given and find none, so run it on a test machine and not on the one you work on.
"""

import base64
import json
import os
import re
import socket
import struct
import time
from dataclasses import dataclass, field
from pathlib import Path

import e2e_terminal_harnesses as harnesses
from e2e import (
    PRODUCT_NAMES,
    Services,
    argument_parser,
    describe_failure,
    executable,
    finish_timed_report,
    require,
    require_binaries,
    wait_pane,
)
from e2e_agents import until
from e2e_model_server import ModelServer
from e2e_real_acp import authorize_real_run

# A harness may take this long to draw its first screen, and a turn to go through its hooks.
START_SECONDS = 120
TURN_SECONDS = 120
# One harness takes an Enter that follows text at once for a line of a paste, not for the key.
ENTER_PAUSE_SECONDS = 1
COLUMNS, ROWS = 120, 40
SCREEN_BYTES = 262144
REQUIRED = ("any", "stand-in", "all")
# Contracts 08 (`agent.message`) and 17: a terminal pane takes no message yet. The change that lets
# it take one flips this line and `a_message_to_a_terminal_harness_is_refused`, its only reader.
REFUSED_TODAY = "A terminal pane cannot receive messages yet"
CONTROL_SEQUENCES = re.compile(
    r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[PX^_].*?\x1b\\|\x1b\[[0-9;:?<>=]*[ -/]*[@-~]"
    r"|\x1b[ -/]*[0-~]", re.S)


def unspaced(text):
    return "".join(text.split())


def drawn(output):
    """The visible text of a terminal's output, with its control sequences and its blanks left out:
    a program often moves to a column instead of printing a blank."""
    text = output.decode("utf-8", "replace")
    return unspaced(CONTROL_SEQUENCES.sub("", text))


@dataclass
class Pane:
    harness: harnesses.Harness
    pane_id: str
    name: str
    prompts: list = field(default_factory=list)


class Rig:
    """The services, the model and one terminal pane per harness, each in a workspace of its own."""

    def __init__(self, services, model):
        self.services = services
        self.model = model
        self.client = None
        self.panes = []
        self.senders = 0
        self.results = []

    def folder(self, name):
        path = self.services.data / "work" / name
        path.mkdir(parents=True, exist_ok=True)
        return path

    def start(self, chosen):
        for harness in chosen:
            harness.configure(self.services.home, [self.folder(item.key) for item in chosen],
                              self.model.url)
        programs = os.pathsep.join(str(harnesses.program(harness).parent) for harness in chosen)
        for component in ("ptyd", "engine"):
            self.services.prepend_path(component, programs)
            self.services.start(component)
        self.connect(self.services.client("terminal-messaging"))

    def connect(self, client):
        """Watches the engine as an app does: it looks at what a terminal runs only then."""
        self.client = client
        client.call("events.subscribe", {"since": client.snapshot()[0]["cursor"]})

    def restart_engine(self):
        self.connect(self.services.restart_engine())

    def workspace(self, name):
        return self.client.mutate("workspace.create", name=name, path=str(self.folder(name)))[
            "workspace"]["workspaceId"]

    def open(self, harness):
        pane_id = self.client.mutate(
            "pane.create", workspaceId=self.workspace(harness.key), mode="terminal",
            harness=harness.registry_id, name=f"Rig {harness.key}", cols=COLUMNS, rows=ROWS)["paneId"]
        pane = Pane(harness, pane_id, self.client.pane(pane_id)["name"])
        self.panes.append(pane)
        return pane

    def settle(self, pane):
        """Answers what the harness asks at its first start in this home, until it takes a prompt."""
        asked = list(pane.harness.opening)

        def ready():
            screen = self.screen(pane)
            if asked and unspaced(asked[0][0]) in screen:
                self.input(pane.pane_id, asked.pop(0)[1])
            return unspaced(pane.harness.ready) in screen

        until(ready, f"{pane.harness.key} did not get to its prompt", START_SECONDS)

    def screen(self, pane):
        return drawn(self.client.replay(pane.pane_id, keep=SCREEN_BYTES)[1])

    def shows(self, pane, text, seconds=TURN_SECONDS):
        until(lambda: unspaced(text) in self.screen(pane),
              f"{pane.harness.key} did not show {text!r}", seconds)

    def input(self, pane_id, text):
        self.client.mutate("pane.input", paneId=pane_id,
                           bytes=base64.b64encode(text.encode()).decode())

    def view(self, pane):
        """The state and the items of a pane's rendered view, as a phone that just opened it."""
        items, cursor = {}, {}
        while True:
            page = self.client.call("pane.view.read", {"paneId": pane.pane_id, **cursor})
            items.update({item["localId"]: item for item in page["items"]})
            if not page["hasMore"]:
                return page["state"], sorted(items.values(), key=lambda item: int(item["order"]))
            cursor = {"afterSeq": page["items"][-1]["seq"], "epoch": page["epoch"]}

    def enter(self, pane, text):
        """Types a line and presses Enter, as a person does."""
        self.input(pane.pane_id, text)
        self.shows(pane, text)
        time.sleep(ENTER_PAUSE_SECONDS)
        self.input(pane.pane_id, "\r")

    def prompt(self, pane):
        """Sends a prompt from the keyboard. The reply is held: the turn runs until the
        script this answers is released."""
        number = len(pane.prompts) + 1
        text = f"rig prompt {number} for {pane.harness.key}"
        script = self.model.script(text, f"rig reply {number} from {pane.harness.key}", held=True)
        pane.prompts.append(script)
        self.enter(pane, text)
        until(lambda: script.received, f"{pane.harness.key} did not send its prompt to the model",
              TURN_SECONDS)
        return script

    def sender(self):
        """A shell in a workspace of its own, from which `message` speaks as a person would."""
        self.senders += 1
        pane_id = self.client.mutate("pane.create", mode="terminal", workspaceId=self.workspace(
            f"sender-{self.senders}"))["paneId"]
        wait_pane(self.client, pane_id)
        return pane_id

    def message(self, sender, recipient, text):
        """`soyeht message` from the shell `sender`: its exit status and what it printed."""
        folder = self.services.data / f"message-{time.monotonic_ns()}"
        folder.mkdir()
        (folder / "text").write_text(text)
        (folder / "run").write_text(
            f"'{self.services.programs / executable('soyeht')}' --profile dev"
            f" --data-dir '{self.services.data}' message '{recipient.name}'"
            f" \"$(cat '{folder}/text')\" > '{folder}/out' 2>&1\n"
            f"echo $? > '{folder}/part'\nmv '{folder}/part' '{folder}/status'\n")
        self.input(sender, f"sh '{folder}/run'\n")
        until((folder / "status").is_file, "the message command did not end", TURN_SECONDS)
        return int((folder / "status").read_text()), (folder / "out").read_text()

    def explain(self):
        """What each pane drew and what its view holds, for a run that failed."""
        for pane in self.panes:
            try:
                print(f"--- {pane.harness.key}: {self.screen(pane)[-1500:]}")
                print(f"--- {pane.harness.key}: {json.dumps(self.view(pane))[-1500:]}")
            except Exception as error:
                # The failure to report is the acceptance's, not this one.
                print(f"--- {pane.harness.key}: no answer ({type(error).__name__})")


def said(items):
    """What a conversation holds, without the bookkeeping of the wire: (kind, text or reason)."""
    return [(item["kind"], item.get("text") or item.get("stopReason")) for item in items]


def turn(script):
    """The items of one finished turn of `script`."""
    return [("user_message", script.marker), ("assistant_text", script.reply),
            ("turn_end", "end_turn")]


def view_holds(rig, pane, scripts):
    """Waits until the pane's conversation is the finished turns of `scripts` and nothing else."""
    wanted = [item for script in scripts for item in turn(script)]
    until(lambda: said(rig.view(pane)[1]) == wanted,
          lambda: f"the view of {pane.harness.key} holds {said(rig.view(pane)[1])}", TURN_SECONDS)


def panes_report_their_harness(rig):
    for pane in rig.panes:
        harness = pane.harness
        until(lambda: (rig.client.pane(pane.pane_id).get("terminalHarness") or {}).get("id")
              == harness.registry_id, f"the pane does not say it runs {harness.key}", START_SECONDS)
        require((rig.view(pane)[0] != "unbound") == (harness.bound == harnesses.CHOSEN),
                f"{harness.key} is not bound at its start as contract 28 says")
    rig.results.append({"name": "terminal_panes_report_the_harness_they_run", "passed": True})


def turns_run_at_once(rig):
    """Every harness takes a prompt while the others' turns run, each in a workspace of its own."""
    scripts = [rig.prompt(pane) for pane in rig.panes]
    for pane, script in zip(rig.panes, scripts, strict=True):
        ended = [kind for kind, _ in said(rig.view(pane)[1]) if kind == "turn_end"]
        require(not ended, f"{pane.harness.key} ended a turn whose reply had not come")
        script.release()
    for pane, script in zip(rig.panes, scripts, strict=True):
        rig.shows(pane, script.reply)
        if pane.harness.bound:
            view_holds(rig, pane, [script])
    # The engine sees no turn of the others yet; their replies were read from the screen.
    rig.results.append({"name": "typed_prompts_are_turns_the_engine_sees_end", "passed": True,
                        "seen": [pane.harness.key for pane in rig.panes if pane.harness.bound]})


def restart_keeps_the_panes(rig):
    """The harnesses run on and take prompts. The view of a session Soyeht chose is as it was; what
    a hook told is gone until the harness starts another session (contract 28, section 3)."""
    pids = [rig.client.pane(pane.pane_id)["pid"] for pane in rig.panes]
    before = [said(rig.view(pane)[1]) for pane in rig.panes]
    rig.restart_engine()
    require([rig.client.pane(pane.pane_id)["pid"] for pane in rig.panes] == pids,
            "the engine restart replaced a harness's process")
    for pane, items in zip(rig.panes, before, strict=True):
        state, now = rig.view(pane)
        kept = pane.harness.bound == harnesses.CHOSEN
        require((state, said(now)) == (("live", items) if kept else ("unbound", [])),
                f"after the restart the view of {pane.harness.key} is {state} with {said(now)}")
        if pane.harness.bound == harnesses.TOLD:
            rig.enter(pane, pane.harness.new_session)
        script = rig.prompt(pane)
        script.release()
        rig.shows(pane, script.reply)
        if pane.harness.bound:
            view_holds(rig, pane, pane.prompts if kept else [script])
    rig.results.append({"name": "engine_restart_keeps_the_panes", "passed": True})


def a_message_to_a_terminal_harness_is_refused(rig):
    sender = rig.sender()
    for pane in rig.panes:
        status, answer = rig.message(sender, pane, "rig message")
        require(status != 0 and REFUSED_TODAY in answer,
                f"a message to {pane.harness.key} was not refused as today: {status} {answer}")
        require("rig message" not in rig.screen(pane), "a refused message reached the terminal")
    rig.results.append({"name": "a_message_to_a_terminal_harness_is_refused", "passed": True})


# In order, on one set of panes. The changes that deliver messages add theirs here.
ACCEPTANCES = (
    panes_report_their_harness,
    turns_run_at_once,
    restart_keeps_the_panes,
    a_message_to_a_terminal_harness_is_refused,
)


def leave_network():
    """Moves this process and all it starts to a network of the loopback address alone, where the
    system lets an ordinary user do it (Linux). Says whether it did."""
    if not hasattr(os, "unshare"):
        return False
    # A child tries first: a system that refuses half-way would leave this process with nothing.
    child = os.fork()
    if child == 0:
        try:
            enter_loopback()
        except OSError:
            os._exit(1)
        os._exit(0)
    if os.waitpid(child, 0)[1]:
        return False
    enter_loopback()
    return True


def enter_loopback():
    import fcntl

    user, group = os.getuid(), os.getgid()
    os.unshare(os.CLONE_NEWUSER | os.CLONE_NEWNET)
    for name, line in (("setgroups", "deny"), ("uid_map", f"{user} {user} 1"),
                       ("gid_map", f"{group} {group} 1")):
        Path(f"/proc/self/{name}").write_text(line)
    set_flags, up_and_running = 0x8914, 0x41
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as control:
        fcntl.ioctl(control, set_flags, struct.pack("16sH22x", b"lo", up_and_running))


def choose(keys, install=False):
    """The harnesses a run starts, and why each other one of `keys` is skipped."""
    wanted = [harness for harness in harnesses.HARNESSES if harness.key in keys]
    if install:
        for harness in wanted:
            if not harness.login:
                harnesses.install(harness)
    reasons = {harness.key: harnesses.why_not(harness) for harness in wanted}
    return ([harness for harness in wanted if reasons[harness.key] is None],
            {key: reason for key, reason in reasons.items() if reason})


def unmet(require_mode, skipped):
    """The skipped harnesses that fail a run of this mode."""
    needs_login = {harness.key for harness in harnesses.HARNESSES if harness.login}
    if require_mode == "any":
        return []
    return sorted(key for key in skipped if require_mode == "all" or key not in needs_login)


def run_acceptances(binaries, chosen, report):
    services, model, rig = Services(binaries), ModelServer(), None
    try:
        rig = Rig(services, model)
        report["results"] = rig.results
        rig.start(chosen)
        for pane in [rig.open(harness) for harness in chosen]:
            rig.settle(pane)
        for acceptance in ACCEPTANCES:
            started = time.monotonic()
            acceptance(rig)
            rig.results[-1]["seconds"] = round(time.monotonic() - started, 1)
            print(f"{acceptance.__name__}: passed in {rig.results[-1]['seconds']}s", flush=True)
    except Exception:
        if rig:
            rig.explain()
        raise
    finally:
        model.close()
        services.close(lambda: [harnesses.stop(harness, services.home) for harness in chosen])


def main():
    parser = argument_parser(__doc__)
    keys = [harness.key for harness in harnesses.HARNESSES]
    parser.add_argument("--harness", choices=keys, action="append",
                        help="run only this harness (repeat for several); default: all")
    parser.add_argument("--install", action="store_true",
                        help="fetch the pinned releases this machine lacks before the run")
    parser.add_argument("--require", choices=REQUIRED, default="any",
                        help="the skipped harnesses that fail the run; default: none")
    args = parser.parse_args()
    authorize_real_run()
    binaries = args.bin_dir.resolve()
    require_binaries(binaries, PRODUCT_NAMES,
                     "build workspace binaries before running the terminal messaging acceptance")
    started = time.monotonic()
    report = {"results": []}
    try:
        chosen, report["skipped"] = choose(args.harness or keys, args.install)
        report["harnesses"] = {harness.key: harness.release.version for harness in chosen}
        report["loopbackOnly"] = leave_network()
        if not report["loopbackOnly"]:
            print("NOT ENFORCED: this system lets the run reach the network", flush=True)
        for key, reason in report["skipped"].items():
            print(f"SKIPPED {key}: {reason}", flush=True)
        missing = unmet(args.require, report["skipped"])
        require(not missing, f"harnesses that must run were skipped: {', '.join(missing)}")
        require(chosen, "no harness could run")
        run_acceptances(binaries, chosen, report)
        require(len(report["results"]) == len(ACCEPTANCES), "an acceptance recorded no result")
    except Exception as error:
        report["error"] = describe_failure(error)
    finish_timed_report(report, started, args.report)


if __name__ == "__main__":
    main()
