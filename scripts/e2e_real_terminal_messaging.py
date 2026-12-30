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

Set SOYEHT_TERMINAL_RIG=1 to run it; `remote_gate.sh` does on the Linux gate host. On a Mac some
of these programs look for a keychain in the home they are given and find none, so run it on a test
machine and not on the one you work on.
"""

import base64
import itertools
import json
import os
import re
import shlex
import socket
import struct
import time
import uuid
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
from e2e_agents import query, until
from e2e_model_server import Call, ModelServer
from e2e_platform import LAUNCHER_ENV, raise_file_limit

# A harness may take this long to draw its first screen, and a turn to go through its hooks.
START_SECONDS = 120
TURN_SECONDS = 120
# One harness takes an Enter that follows text at once for a line of a paste, not for the key, and
# one ignores an Enter that comes as its question appears.
ENTER_PAUSE_SECONDS = 1
POLL_SECONDS = 0.2
COLUMNS, ROWS = 120, 40
SCREEN_BYTES = 262144
REQUIRED = ("any", "stand-in", "all")
# As long as what one agent writes to another: a harness shows a paste of this length as a label.
MESSAGE = (
    "rig message: the plan has three parts, and each of them is written here in whole words.\n\n"
    "1. Read the file `src/main.rs` and say what the function on its first page returns.\n"
    "2. Change it so that an empty list is refused, with a test that fails before the change.\n"
    "3. Run the tests, and write back what failed and what you did about it.\n\n"
    "When a part cannot be done, stop there and say why; do not go on to the next one.")
DRAFT = "words nobody sent"
# The harnesses that answer a message with a command in their own shell, with the tool that runs it:
# the first has message tools when Soyeht starts it.
SHELL_TOOLS = {"claude": "Bash", "opencode": "shell"}
# How long a draft must hold a message back: the engine looks at the line two seconds after a key.
DRAFT_SECONDS = 6
# A turn that draws more than the 256 KiB the engine reads back of a screen, at 12 KiB a second.
LONG_TURN_SECONDS = 30
# The key that empties the input line of the harnesses (Control-U).
DELETE_LINE = "\x15"
# The variables a run keeps: what a pane may see, where the installed programs are, and how the
# services start.
KEPT_VARIABLES = (*harnesses.PANE_VARIABLES, "XDG_CACHE_HOME", LAUNCHER_ENV)
CONTROL_SEQUENCES = re.compile(
    r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[PX^_].*?\x1b\\|\x1b\[[0-9;:?<>=]*[ -/]*[@-~]"
    r"|\x1b[ -/]*[0-~]", re.S)


def wait(action, message, seconds=TURN_SECONDS):
    """`until` for a read of a whole screen or view, too much to ask fifty times a second."""
    return until(action, message, seconds, POLL_SECONDS)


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
    by_hand: bool = False


class Rig:
    """The services, the model and one terminal pane per harness, each in a workspace of its own."""

    def __init__(self, services, model):
        self.services = services
        self.model = model
        self.client = None
        self.panes = []
        self.senders = 0
        self.typed = 0
        self.results = []

    def folder(self, name):
        path = self.services.data / "work" / name
        path.mkdir(parents=True, exist_ok=True)
        return path

    def start(self, chosen):
        for harness in chosen:
            harness.configure(self.services.home, [self.folder(item.key) for item in chosen],
                              self.model.url)
        # What a harness leaves in the temporary folder goes with the run. `harnesses.stop` takes it
        # from here, and so do the services and their panes where they are this process's children;
        # launchd gives a service on a Mac an environment of its own.
        temporary = self.services.data / "tmp"
        temporary.mkdir(mode=0o700)
        os.environ["TMPDIR"] = str(temporary)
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

    def type_harness(self, pane):
        """Starts the harness of `pane` again in a shell of its own, by hand, as a person does."""
        self.typed += 1
        workspace = self.client.pane(pane.pane_id)["workspaceId"]
        pane_id = self.client.mutate(
            "pane.create", workspaceId=workspace, mode="terminal", name=f"Hand {pane.harness.key} {self.typed}",
            cols=COLUMNS, rows=ROWS)["paneId"]
        wait_pane(self.client, pane_id)
        command = [str(harnesses.program(pane.harness)), *pane.harness.by_hand]
        self.input(pane_id, f"{shlex.join(command)}\n")
        started = Pane(pane.harness, pane_id, self.client.pane(pane_id)["name"], by_hand=True)
        self.settle(started)
        return started

    def settle(self, pane):
        """Answers what the harness asks at its first start in this home, until it takes a prompt."""
        asked = list(pane.harness.opening)

        def ready():
            screen = self.screen(pane)
            if asked and unspaced(asked[0][0]) in screen:
                self.input(pane.pane_id, asked.pop(0)[1])
            return unspaced(pane.harness.ready) in screen

        wait(ready, lambda: f"{pane.harness.key} did not get to its prompt: {self.screen(pane)[-600:]}",
             START_SECONDS)

    def screen(self, pane):
        return drawn(self.client.replay(pane.pane_id, keep=SCREEN_BYTES)[1])

    def shows(self, pane, text, seconds=TURN_SECONDS):
        wait(lambda: unspaced(text) in self.screen(pane),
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

    def run(self, sender, program, *arguments, given=""):
        """Runs one of Soyeht's programs in the shell `sender`, which gives it the pane's binding,
        with `given` as its input. Answers what it printed; it must succeed."""
        folder = self.services.data / f"run-{time.monotonic_ns()}"
        folder.mkdir()
        (folder / "in").write_text(given)
        command = shlex.join([str(self.services.programs / executable(program)), *arguments])
        (folder / "run").write_text(
            f"{command} < '{folder}/in' > '{folder}/out' 2>&1\n"
            f"echo $? > '{folder}/part'\nmv '{folder}/part' '{folder}/status'\n")
        self.input(sender, f"sh '{folder}/run'\n")
        until((folder / "status").is_file, f"{program} did not end", TURN_SECONDS)
        status, output = (folder / "status").read_text().strip(), (folder / "out").read_text()
        require(status == "0", f"{program} {arguments} ended with {status}: {output}")
        return output

    def message(self, sender, recipient, *options):
        """What `soyeht message` answers in the shell `sender` for `MESSAGE` to `recipient`."""
        return json.loads(self.run(
            sender, "soyeht", "--profile", "dev", "--data-dir", str(self.services.data), "message",
            recipient.name, MESSAGE, *options))

    def listed(self, sender):
        """What the tool `list_agents` says of each pane, by its id, to a harness in `sender`."""
        requests = [{"method": "initialize", "params": {}},
                    {"method": "tools/call", "params": {"name": "list_agents", "arguments": {}}}]
        output = self.run(sender, "soyeht-mcp", "--data-dir", str(self.services.data), given="".join(
            json.dumps({"jsonrpc": "2.0", "id": number, **request}) + "\n"
            for number, request in enumerate(requests)))
        answer = json.loads(output.splitlines()[-1])
        return {item["paneId"]: item for item in answer["result"]["structuredContent"]["items"]}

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


def view_holds(rig, pane, scripts, before=()):
    """Waits until the pane's conversation is what it held `before`, then the finished turns of
    `scripts`, and nothing else."""
    wanted = [*before, *(item for script in scripts for item in turn(script))]
    wait(lambda: said(rig.view(pane)[1]) == wanted,
         lambda: f"the view of {pane.harness.key} holds {said(rig.view(pane)[1])}")


def panes_report_their_harness(rig):
    for pane in rig.panes:
        harness = pane.harness
        wait(lambda: (rig.client.pane(pane.pane_id).get("terminalHarness") or {}).get("id")
             == harness.registry_id, f"the pane does not say it runs {harness.key}", START_SECONDS)
        wait(lambda: (rig.view(pane)[0] != "unbound") == (harness.bound == harnesses.CHOSEN),
             f"{harness.key} is not bound at its start as contract 28 says", START_SECONDS)
    rig.results.append({"name": "panes_report_their_harness", "passed": True})


def turns_run_at_once(rig):
    """Every harness takes a prompt while the others' turns run, each in a workspace of its own."""
    scripts = [rig.prompt(pane) for pane in rig.panes]
    for pane, script in zip(rig.panes, scripts, strict=True):
        ended = [kind for kind, _ in said(rig.view(pane)[1]) if kind == "turn_end"]
        require(not ended, f"{pane.harness.key} ended a turn whose reply had not come")
        script.release()
    for pane, script in zip(rig.panes, scripts, strict=True):
        rig.shows(pane, script.reply)
        view_holds(rig, pane, [script])
    rig.results.append({"name": "turns_run_at_once", "passed": True})


def restart_keeps_the_panes(rig):
    """The harnesses run on and take prompts. The view of a session Soyeht chose is as it was; what
    a hook told is gone until the harness starts another session (contract 28, section 3)."""
    pids = [rig.client.pane(pane.pane_id)["pid"] for pane in rig.panes]
    before = [said(rig.view(pane)[1]) for pane in rig.panes]
    rig.restart_engine()
    require([rig.client.pane(pane.pane_id)["pid"] for pane in rig.panes] == pids,
            "the engine restart replaced a harness's process")
    for pane, items in zip(rig.panes, before, strict=True):
        kept = pane.harness.bound == harnesses.CHOSEN
        expected = ("live", items) if kept else ("unbound", [])

        def held():
            state, now = rig.view(pane)
            return state, said(now)

        wait(lambda: held() == expected,
             lambda: f"after the restart the view of {pane.harness.key} is {held()}", START_SECONDS)
        if pane.harness.bound == harnesses.TOLD:
            rig.enter(pane, pane.harness.new_session)
        script = rig.prompt(pane)
        script.release()
        rig.shows(pane, script.reply)
        view_holds(rig, pane, pane.prompts if kept else [script])
    rig.results.append({"name": "restart_keeps_the_panes", "passed": True})


def stored(rig, sender, pane, ahead, *options):
    """Sends `MESSAGE` to a harness at work and requires the answer contracts 08 and 29 give: its
    id, and why it waits (`ahead`: behind an earlier one) or is held."""
    answer = rig.message(sender, pane, *options)
    expected = "waiting", "behind" if ahead else "busy"
    require(answer["queued"] and (answer["delivery"], answer["reason"]) == expected,
            f"a message to {pane.harness.key} was not stored as {expected}: {answer}")
    require(re.fullmatch("m:[0-9A-Z]{4,5}", answer["messageId"]), f"no message id: {answer}")
    return answer


def inbox_holds(rig, pane, ids):
    """Requires that the store has the messages `ids` for the pane, in this order, and that the
    engine began to type none. The answer to a sender does not say so for a harness that is held."""
    rows = query(rig.services, "SELECT 'm:' || message_id, state, attempts, text"
                 " FROM terminal_messages WHERE pane_id=? ORDER BY seq", (pane.pane_id,))
    require(rows == [(message, "queued", 0, MESSAGE) for message in ids],
            f"the store does not hold {ids} for {pane.harness.key}: {rows}")


# What a harness itself puts before the first prompt of a session, and around a long paste.
OWN_NOTE = re.compile(r"<system-reminder>.*?</system-reminder>|</?pasted_content[^>]*>", re.DOTALL)
# The line that tells a harness with no message tools how to answer.
ANSWER_LINE = r"(?:\(reply: (?P<command>.+ message m:\w+) '\.\.\.'\)\n)"


def arrives(rig, pane, message, taken, by_hand=False):
    """Waits until the harness took the message, which a model received once by itself: its header,
    and nothing but the text after it. One with a hook of its turns, which a harness started by hand
    has not, tells that it took it. Of another, that it began to work is all there is to know."""
    told = "delivered" if pane.harness.tells_turns and not by_hand else "unconfirmed"

    def state():
        return query(rig.services, "SELECT state FROM terminal_messages WHERE 'm:' || message_id=?",
                     (message,))

    wait(lambda: state() == [(told,)],
         lambda: f"{message} for {pane.harness.key} is {state()}")
    by_command = pane.harness.key in SHELL_TOOLS and (pane.by_hand or not pane.harness.tells_turns)
    line = ANSWER_LINE if by_command else ""
    alone = re.compile(rf"\[[^\n]* · {re.escape(message)}\]\n{line}{re.escape(MESSAGE)}")
    wait(lambda: any(alone.fullmatch(OWN_NOTE.sub("", text).strip()) for text in taken.received),
         lambda: f"no model received {message} by itself: {taken.received}")


def rests(rig, pane):
    """Waits until the turn the harness runs is over."""
    wait(lambda: rig.client.pane(pane.pane_id)["state"] == "idle",
         f"{pane.harness.key} did not rest")


def held_by_a_draft(rig, sender, pane):
    """Sends a message to a harness with a draft in its input line, requires that it is not typed,
    and deletes the draft. Answers the message."""
    rig.input(pane.pane_id, DRAFT)
    rig.shows(pane, DRAFT)
    held = rig.message(sender, pane)["messageId"]
    time.sleep(DRAFT_SECONDS)
    rows = query(rig.services, "SELECT state, attempts FROM terminal_messages"
                 " WHERE 'm:' || message_id=?", (held,))
    require(rows == [("queued", 0)], f"a draft did not hold {pane.harness.key}'s message: {rows}")
    rig.input(pane.pane_id, DELETE_LINE)
    return held


def a_message_is_typed_when_the_harness_waits(rig):
    """Another pane finds each harness by name and sends it messages while its turn runs. They are
    stored in order, and typed one for each turn once it ends. A draft in the input line holds a
    message back, and deleting the draft lets it go. One sent after an engine restart arrives too."""
    sender = rig.sender()
    listed = rig.listed(sender)
    taken = rig.model.script(MESSAGE, "the message was read")
    running = [rig.prompt(pane) for pane in rig.panes]
    ids = {}
    for pane in rig.panes:
        item = listed.get(pane.pane_id, {})
        told = (item.get("name"), item.get("canReceive"), item.get("reason"))
        require(told == (pane.name, True, None),
                f"{pane.harness.key} is not listed as one that receives: {item}")
        again = ("--idempotency-key", str(uuid.uuid4()))
        first = stored(rig, sender, pane, False, *again)
        second = stored(rig, sender, pane, True)
        require(rig.message(sender, pane, *again) == first, "a repeat did not get its first answer")
        ids[pane.pane_id] = [first["messageId"], second["messageId"]]
        inbox_holds(rig, pane, ids[pane.pane_id])
    for script in running:
        script.release()
    for pane in rig.panes:
        for message in ids[pane.pane_id]:
            arrives(rig, pane, message, taken)
        rests(rig, pane)
        arrives(rig, pane, held_by_a_draft(rig, sender, pane), taken)
        rests(rig, pane)
    rig.restart_engine()
    for pane in rig.panes:
        answer = rig.message(sender, pane)
        if not pane.harness.tells_turns:
            # What it said before the restart is not known, so the message waits for its next turn
            # (contract 29, H5: no live report).
            require((answer["delivery"], answer["reason"]) == ("held", "by_hand"),
                    f"a message to {pane.harness.key} after the restart is {answer}")
            rig.prompt(pane).release()
        arrives(rig, pane, answer["messageId"], taken)
    rig.results.append({"name": "a_message_is_typed_when_the_harness_waits", "passed": True})


def a_message_is_typed_after_a_long_turn(rig):
    """A harness with no hooks is known by its screen. One that draws only what changed writes more
    in a long turn than the engine reads back, and its input line is not in it any more."""
    sender = rig.sender()
    taken = rig.model.script(MESSAGE, "the message was read")
    for pane in (pane for pane in rig.panes if not pane.harness.tells_turns):
        turn = rig.prompt(pane)
        time.sleep(LONG_TURN_SECONDS)
        message = rig.message(sender, pane)["messageId"]
        turn.release()
        arrives(rig, pane, message, taken)
    rig.results.append({"name": "a_message_is_typed_after_a_long_turn", "passed": True})


def a_message_is_typed_into_a_harness_started_by_hand(rig):
    """A harness typed at a shell gets its messages too, and a draft in its line holds them back."""
    sender = rig.sender()
    taken = rig.model.script(MESSAGE, "the message was read")
    for pane in [rig.type_harness(pane) for pane in rig.panes]:
        def listed(pane=pane):
            item = rig.listed(sender).get(pane.pane_id, {})
            return item.get("canReceive"), item.get("reason")

        wait(lambda: listed() == (True, None),
             lambda: f"{pane.harness.key}, started by hand, is listed as {listed()}")
        arrives(rig, pane, rig.message(sender, pane)["messageId"], taken, by_hand=True)
        arrives(rig, pane, held_by_a_draft(rig, sender, pane), taken, by_hand=True)
    rig.results.append(
        {"name": "a_message_is_typed_into_a_harness_started_by_hand", "passed": True})


def make_file(harness, name):
    """The call with which the model of `harness` asks to run a command that makes the file `name`
    in the workspace, and that the harness asks the person about first."""
    command = f"touch ./{name}"
    return {
        "claude": Call("Bash", lambda _: {"command": command, "description": "Make a file"}),
        "codex": Call("exec_command", lambda _: {
            "cmd": command, "sandbox_permissions": "require_escalated",
            "justification": "make a file"}),
    }.get(harness.key)


def a_question_is_answered_from_the_view(rig):
    """A harness that asks before it runs a command shows the question on the pane's view, as on a
    phone. Allowing it there runs the command, and refusing it there does not."""
    for pane in rig.panes:
        for choice in ("allow_once", "reject_once"):
            name = f"{pane.harness.key}-{choice}"
            call = make_file(pane.harness, name)
            if call is None:
                continue
            asked = f"rig: ask before {name}"
            rig.model.script(asked, f"after {name}", call=call)
            rig.enter(pane, asked)

            def question():
                asking = [item for item in rig.view(pane)[1]
                          if item["kind"] == "permission_request" and item.get("options")]
                return asking[-1:]

            wait(question, lambda: f"no question of {pane.harness.key} can be answered: "
                 f"{json.dumps(rig.view(pane)[1][-2:])} on {rig.screen(pane)[-600:]}")
            item, = question()
            option, = [option for option in item["options"] if option["kind"] == choice]
            rig.client.mutate("pane.view.answer", paneId=pane.pane_id, itemId=item["localId"],
                              optionId=option["optionId"])
            rests(rig, pane)
            made = (rig.folder(pane.harness.key) / name).exists()
            require(made == (choice == "allow_once"),
                    f"{choice} for {pane.harness.key}: the command ran is {made}")
    rig.results.append({"name": "a_question_is_answered_from_the_view", "passed": True})


# The first line of a message as its recipient reads it: who sent it, and its id.
HEADER = re.compile(r"\[(?P<sender>[^\n]+) → [^\n]+ · m:(?P<id>\w+)\]\n")


def two_harnesses_talk(rig):
    """One harness sends its plan to another with the message tool, the other answers with a review,
    and the first one reads it. The person only asks for the plan, and approves nothing."""
    talkers = [pane for pane in rig.panes if pane.harness.tells_turns]
    for planner, reviewer in itertools.permutations(talkers, 2):
        plan, review = (f"{what} by {pane.harness.key}: one, then two" for what, pane in (
            ("rig plan", planner), ("rig review", reviewer)))
        asked = f"rig: have {reviewer.harness.key} look at a plan"

        def answer(text, review=review):
            header = HEADER.search(text)
            return {"targetName": header["sender"], "inReplyTo": header["id"], "text": review}

        def send(_, to=reviewer.name, plan=plan):
            return {"targetName": to, "text": plan}

        rig.model.script(asked, "the plan is out", call=Call("message_agent", send))
        rig.model.script(plan, f"{reviewer.harness.key} sent the review",
                         call=Call("message_agent", answer))
        read = rig.model.script(review, f"{planner.harness.key} read the review")
        rig.enter(planner, asked)
        wait(lambda: read.received,
             f"{planner.harness.key} got no review from {reviewer.harness.key}")
        require(HEADER.search(read.received[0])["sender"] == reviewer.name,
                f"the review does not say who wrote it: {read.received[0]}")
        # The last words of both turns: the view may have nothing to say after an engine restart.
        rig.shows(planner, f"{planner.harness.key} read the review")
        rig.shows(reviewer, f"{reviewer.harness.key} sent the review")
    rig.results.append({"name": "two_harnesses_talk", "passed": True})


def a_harness_with_no_tools_answers(rig):
    """A harness that has no message tools runs the command under the header of a message in its own
    shell, and its answer reaches the sender under the name of its pane, whoever started it."""
    writer = next(pane for pane in rig.panes if pane.harness.key == "claude")
    watcher = rig.sender()
    answering = [pane for pane in rig.panes if pane.harness.key in SHELL_TOOLS]
    without_tools = [pane for pane in answering if not pane.harness.tells_turns]
    for pane in [*without_tools, *map(rig.type_harness, answering)]:
        asked, question, answer = (f"rig {what} for {pane.name}" for what in (
            "errand", "question", "answer"))

        def command(text, answer=answer):
            line = re.search(ANSWER_LINE, text)["command"]
            # In words of their own, as Windows PowerShell 5.1 makes of a text with quotes in it.
            return {"command": f"{line} {answer}", "description": "Answer the message"}

        rig.model.script(asked, "the question is out", call=Call(
            "message_agent", lambda _, pane=pane: {"targetPaneId": pane.pane_id, "text": question}))
        rig.model.script(question, "the answer is out", call=Call(
            SHELL_TOOLS[pane.harness.key], command))
        read = rig.model.script(answer, "the answer was read")
        wait(lambda pane=pane: rig.listed(watcher).get(pane.pane_id, {}).get("canReceive"),
             f"{pane.name} is not listed as one that receives")
        rig.enter(writer, asked)
        if pane.harness.key == "claude":
            # The person of this run wants to be asked before a command.
            rig.shows(pane, "Do you want to proceed?")
            time.sleep(ENTER_PAUSE_SECONDS)
            rig.input(pane.pane_id, "\r")
        wait(lambda: read.received, lambda: f"no answer from {pane.name}: {rig.screen(pane)[-900:]}")
        require(HEADER.search(read.received[0])["sender"] == pane.name,
                f"the answer does not say who wrote it: {read.received[0]}")
        rests(rig, writer)
    rig.results.append({"name": "a_harness_with_no_tools_answers", "passed": True})


# In order, on one set of panes. The changes that deliver more messages add theirs here.
ACCEPTANCES = (
    panes_report_their_harness,
    turns_run_at_once,
    restart_keeps_the_panes,
    a_question_is_answered_from_the_view,
    a_message_is_typed_when_the_harness_waits,
    a_message_is_typed_after_a_long_turn,
    two_harnesses_talk,
    a_harness_with_no_tools_answers,
    a_message_is_typed_into_a_harness_started_by_hand,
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


def keep_only(names):
    """Drops the other variables: the services and the harnesses are given what this process has,
    and a gate's may hold tokens and the restricted vocabulary."""
    for name in set(os.environ) - set(names):
        del os.environ[name]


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
    # The services last: from here on their folder is there, and only the `finally` removes it.
    model, services, rig = ModelServer(), Services(binaries), None
    try:
        rig = Rig(services, model)
        report["results"] = rig.results
        rig.start(chosen)
        for pane in [rig.open(harness) for harness in chosen]:
            rig.settle(pane)
        for acceptance in ACCEPTANCES:
            started, done = time.monotonic(), len(rig.results)
            acceptance(rig)
            require(len(rig.results) == done + 1, f"{acceptance.__name__} recorded no result")
            rig.results[-1]["seconds"] = round(time.monotonic() - started, 1)
            print(f"{acceptance.__name__}: passed in {rig.results[-1]['seconds']}s", flush=True)
    except Exception as error:
        # Said here, so that a cleanup that fails too does not replace it.
        report["error"] = describe_failure(error)
        if rig:
            rig.explain()
    finally:
        def end_harnesses():
            for harness in chosen:
                harnesses.stop(harness, services.home)
            if report["loopbackOnly"]:
                harnesses.end_leftovers()

        try:
            model.close()
        finally:
            services.close(end_harnesses)


def main():
    parser = argument_parser(__doc__)
    keys = [harness.key for harness in harnesses.HARNESSES]
    parser.add_argument("--harness", choices=keys, action="append",
                        help="run only this harness (repeat for several); default: all")
    parser.add_argument("--install", action="store_true",
                        help="fetch the pinned releases this machine lacks before the run")
    parser.add_argument("--require", choices=REQUIRED, default="any",
                        help="the skipped harnesses that fail the run; default: none")
    parser.add_argument("--require-loopback", action="store_true",
                        help="fail where the system lets the run reach more than this computer")
    args = parser.parse_args()
    if os.environ.get("SOYEHT_TERMINAL_RIG") != "1":
        raise SystemExit("Set SOYEHT_TERMINAL_RIG=1 to run real harness programs in terminal panes")
    raise_file_limit()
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
        require(report["loopbackOnly"] or not args.require_loopback,
                "this system does not limit the run to the loopback address")
        keep_only(KEPT_VARIABLES)
        for key, reason in report["skipped"].items():
            print(f"SKIPPED {key}: {reason}", flush=True)
        missing = unmet(args.require, report["skipped"])
        require(not missing, f"harnesses that must run were skipped: {', '.join(missing)}")
        require(chosen, "no harness could run")
        run_acceptances(binaries, chosen, report)
    except Exception as error:
        # The first failure is the run's error; one of the cleanup after it is told beside it.
        report["cleanupError" if "error" in report else "error"] = describe_failure(error)
    finish_timed_report(report, started, args.report)


if __name__ == "__main__":
    main()
