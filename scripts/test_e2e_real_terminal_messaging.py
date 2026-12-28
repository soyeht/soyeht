import contextlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import unittest
import urllib.request
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import e2e_terminal_harnesses as harnesses
import test_gate_list as gate_list
from e2e_model_server import UNSCRIPTED, Call, ModelServer, user_texts
from e2e_real_terminal_messaging import (
    MESSAGE,
    choose,
    drawn,
    keep_only,
    said,
    unmet,
    unspaced,
)


def ask(server, path, body):
    request = urllib.request.Request(server.url + path, json.dumps(body).encode())
    with urllib.request.urlopen(request, timeout=10) as response:
        return response.read().decode()


class ModelServerTest(unittest.TestCase):
    def setUp(self):
        self.server = ModelServer()
        self.addCleanup(self.server.close)

    def test_every_protocol_gives_the_scripted_reply_streamed_and_whole(self):
        self.server.script("ping", "pong")
        prompt = [{"role": "user", "content": [{"type": "text", "text": "say ping"}]}]
        for path, field, end in (("/v1/messages?beta=true", "messages", "message_stop"),
                                 ("/v1/responses", "input", "response.completed"),
                                 ("/v1/chat/completions", "messages", "[DONE]")):
            for stream in (True, False):
                with self.subTest(path=path, stream=stream):
                    answer = ask(self.server, path, {field: prompt, "stream": stream})
                    self.assertIn("pong", answer)
                    self.assertEqual(end in answer, stream)

    def test_every_reply_is_a_message_of_its_own(self):
        self.server.script("ping", "pong")
        body = {"messages": [{"role": "user", "content": "ping"}], "input": "ping"}
        for path in ("/v1/messages", "/v1/responses"):
            with self.subTest(path=path):
                ids = [set(re.findall(r"msg_\w+", ask(self.server, path, {**body, "stream": stream})))
                       for stream in (True, True, False)]
                self.assertEqual([len(found) for found in ids], [1, 1, 1])
                self.assertEqual(len(set.union(*ids)), 3)

    def test_the_newest_scripted_prompt_is_answered_and_kept_as_it_was_sent(self):
        first, second = self.server.script("one", "1"), self.server.script("two", "2")
        body = {"messages": [{"role": "user", "content": "one"},
                             {"role": "assistant", "content": "1"},
                             {"role": "user", "content": "two\nand more"},
                             {"role": "user", "content": "a reminder of the harness"}]}
        self.assertIn('"2"', ask(self.server, "/v1/chat/completions", body))
        self.assertEqual((first.received, second.received), ([], ["two\nand more"]))

    def test_a_request_with_no_scripted_prompt_is_answered_at_once(self):
        self.server.script("ping", "pong", held=True)
        self.assertIn(UNSCRIPTED, ask(self.server, "/v1/responses", {"input": "a title"}))

    def test_a_held_reply_waits_for_its_release(self):
        script = self.server.script("ping", "pong", held=True)
        with self.assertRaises(TimeoutError), urllib.request.urlopen(urllib.request.Request(
                self.server.url + "/v1/responses", b'{"input": "ping"}'), timeout=0.2):
            pass
        script.release()
        self.assertIn("pong", ask(self.server, "/v1/responses", {"input": "ping"}))

    def test_a_scripted_call_is_looked_up_made_once_and_followed_by_the_reply(self):
        self.server.script("ping", "pong", call=Call("send", lambda text: {"text": text.upper()}))
        asked = {"role": "user", "content": "ping"}
        lookup, tool = {"name": "ToolSearch"}, {"name": "mcp__x__send"}
        space = {"type": "namespace", "name": "mcp__x", "tools": [{"name": "send"}]}
        used = {"role": "assistant", "content": [{"type": "tool_use", "name": tool["name"]}]}
        made = {"type": "function_call", "name": "send"}

        def answer(path, items, tools):
            field = "messages" if path.endswith("messages") else "input"
            return ask(self.server, path, {field: items, "tools": tools, "stream": True})

        self.assertIn('"ToolSearch"', answer("/v1/messages", [asked], [lookup]))
        called = answer("/v1/messages", [asked], [lookup, tool])
        self.assertIn('"mcp__x__send"', called)
        self.assertIn("PING", called)
        self.assertIn('"namespace": "mcp__x"', answer("/v1/responses", [asked], [space]))
        for items, tools in (([asked, used], [tool]), ([asked], [])):
            self.assertIn("pong", answer("/v1/messages", items, tools))
        self.assertIn("pong", answer("/v1/responses", [asked, made], [space]))

    def test_only_the_users_words_are_read(self):
        self.assertEqual(user_texts({"input": [
            {"type": "function_call_output", "output": "x"}, {"role": "developer", "content": "y"},
            {"role": "user", "content": [{"type": "input_text", "text": "a"},
                                         {"type": "input_image"}]}]}), ["a\n"])


class HarnessesTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        cache = patch.object(harnesses, "user_cache_directory", lambda: Path(folder.name))
        cache.start()
        self.addCleanup(cache.stop)

    def test_every_harness_that_does_not_run_says_why(self):
        self.assertIn("account", harnesses.why_not(harnesses.CURSOR))
        self.assertIn("plan9-vax", harnesses.why_not(harnesses.CODEX, "plan9-vax"))
        self.assertIn("--install", harnesses.why_not(harnesses.CODEX, "linux-x86_64"))
        program = harnesses.program(harnesses.CODEX)
        program.parent.mkdir(parents=True)
        program.write_bytes(b"put here by hand")
        self.assertIn("--install", harnesses.why_not(harnesses.CODEX, "linux-x86_64"))
        with patch.object(harnesses, "intact", return_value=True):
            self.assertIsNone(harnesses.why_not(harnesses.CODEX, "linux-x86_64"))

    def test_an_install_keeps_the_pinned_program_and_refuses_any_other(self):
        archive = io.BytesIO()
        with tarfile.open(fileobj=archive, mode="w:gz") as tar:
            member = tarfile.TarInfo("vendor/t/codex")
            member.size = 7
            tar.addfile(member, io.BytesIO(b"program"))
        data = archive.getvalue()
        for pinned in (b"another archive", data):
            build = harnesses.Build("n", harnesses.digest(pinned, "sha512"), "t")
            harness = replace(harnesses.CODEX, release=harnesses.Release(
                "1", "https://example.invalid/{name}-{version}.tgz", "vendor/{target}/codex",
                {harnesses.this_system(): build}))
            with patch("urllib.request.urlopen", return_value=io.BytesIO(data)):
                if pinned != data:
                    with self.assertRaisesRegex(AssertionError, "n-1.tgz is not the pinned"):
                        harnesses.install(harness)
                    self.assertFalse(harnesses.program(harness).exists())
                    continue
                harnesses.install(harness)
        program = harnesses.program(harness)
        self.assertEqual(program.read_bytes(), b"program")
        self.assertEqual(sorted(path.name for path in program.parent.iterdir()),
                         ["codex", "codex.sha256"])
        self.assertTrue(harnesses.intact(harness))
        # A program that changed since is not run, and the next install puts the pinned one back.
        program.write_bytes(b"changed")
        self.assertFalse(harnesses.intact(harness))
        with patch("urllib.request.urlopen", return_value=io.BytesIO(data)):
            harnesses.install(harness)
        self.assertTrue(harnesses.intact(harness))

    def test_a_download_is_tried_twice_and_then_blames_the_network(self):
        with patch.object(harnesses, "RETRY_SECONDS", 0):
            with patch("urllib.request.urlopen", side_effect=[TimeoutError(), io.BytesIO(b"x")]):
                self.assertEqual(harnesses.fetch("https://example.invalid/a"), b"x")
            with patch("urllib.request.urlopen", side_effect=TimeoutError()) as opened:
                with self.assertRaisesRegex(RuntimeError, "install failed: network"):
                    harnesses.fetch("https://example.invalid/a")
        self.assertEqual(opened.call_count, 2)

    def test_a_failed_stop_is_said_and_gets_only_what_a_pane_gets(self):
        program = harnesses.program(harnesses.OPENCODE)
        home = program.parent / "home"
        home.mkdir(parents=True)
        program.write_text('#!/bin/sh\nenv > "$HOME/seen"\nexit 3\n')
        program.chmod(0o700)
        secret = {"XDG_CONFIG_HOME": "/person", "SOME_TOKEN": "s", "FORBIDDEN_TERMS": "t"}
        with patch.dict(os.environ, secret), contextlib.redirect_stdout(io.StringIO()) as said_:
            harnesses.stop(harnesses.OPENCODE, home)
        self.assertIn("exit 3", said_.getvalue())
        seen = dict(line.split("=", 1) for line in (home / "seen").read_text().splitlines())
        self.assertEqual(seen["HOME"], str(home))
        self.assertFalse(secret.keys() & seen.keys())

    @unittest.skipUnless(sys.platform == "linux", "only Linux says which network a process is in")
    def test_what_a_harness_left_in_the_runs_network_is_ended(self):
        child = subprocess.Popen(["sleep", "600"])
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        self.assertIn(child.pid, harnesses.leftovers())
        with (patch.object(harnesses, "leftovers", side_effect=[[child.pid], []]),
              patch.object(harnesses, "SHARED_NETWORK", "net:[0]"),
              patch.object(harnesses, "process_exists", lambda _: child.poll() is None),
              contextlib.redirect_stdout(io.StringIO())):
            harnesses.end_leftovers()
        self.assertIsNotNone(child.poll())

    def test_a_process_that_is_not_ours_does_not_stop_the_sweep(self):
        answers = {1: PermissionError(), 2: ProcessLookupError(), 3: None}
        asked = []

        def kill(pid, _):
            asked.append(pid)
            if answers[pid]:
                raise answers[pid]

        output = io.StringIO()
        # The id 4 is another process's by the time its turn comes.
        with (patch.object(harnesses, "network", lambda pid: "net:[9]" if pid == 4 else "net:[1]"),
              patch.object(harnesses, "leftovers", side_effect=[[1, 2, 4, 3], []]),
              patch.object(harnesses, "process_exists", return_value=False),
              patch.object(harnesses.os, "kill", kill), contextlib.redirect_stdout(output)):
            harnesses.end_leftovers()
        self.assertEqual(asked, [1, 2, 3])
        self.assertIn("process 1 is not ours to end", output.getvalue())

    def test_nothing_is_ended_in_the_network_the_process_was_started_in(self):
        with patch.object(harnesses.os, "kill") as kill:
            with self.assertRaisesRegex(AssertionError, "no network of its own"):
                harnesses.end_leftovers()
        kill.assert_not_called()

    def test_a_skipped_harness_fails_only_the_run_that_requires_it(self):
        keys = [harness.key for harness in harnesses.HARNESSES]
        chosen, skipped = choose(keys)
        self.assertEqual((chosen, list(skipped)), ([], keys))
        self.assertEqual(unmet("any", skipped), [])
        self.assertEqual(unmet("stand-in", skipped), ["claude", "codex", "opencode"])
        self.assertEqual(unmet("all", skipped), sorted(keys))
        self.assertEqual(choose(["cursor"])[1].keys(), {"cursor"})


class RigTest(unittest.TestCase):
    def test_a_screen_is_compared_by_what_it_draws(self):
        output = b"\x1b]0;title\x07\x1b[2J\x1b[1;4Hrig\x1b[38;5;2m\x1b[7Gprompt\x1b[0m\r\n 1\x1b(B \xe2\x94"
        self.assertEqual(drawn(output), "rigprompt1\ufffd")
        self.assertIn(unspaced(MESSAGE), drawn(MESSAGE.encode()))

    def test_a_run_keeps_only_the_variables_it_names(self):
        with patch.dict(os.environ, {"KEPT": "1", "SOME_TOKEN": "s"}):
            keep_only(["KEPT", "ABSENT"])
            self.assertEqual(dict(os.environ), {"KEPT": "1"})

    def test_a_conversation_is_its_kinds_and_words(self):
        self.assertEqual(said([{"kind": "user_message", "text": "a", "seq": "1"},
                               {"kind": "turn_end", "stopReason": "end_turn", "seq": "2"}]),
                         [("user_message", "a"), ("turn_end", "end_turn")])


class GateStepTest(unittest.TestCase):
    """The two steps of the rig in `check_all.sh`, kept here beside what they run."""

    CHECK_ALL = (gate_list.ROOT / "scripts/check_all.sh").read_text()
    UNIT = "e2e-real-terminal-messaging:unit"

    def test_the_steps_run_where_they_are_meant_to(self):
        steps = {step_id: (area, tiers) for area, tiers, step_id in gate_list.gate_steps()}
        # Needs no account, so it is always listed; `terminal_messaging` says where it does not run.
        self.assertEqual(steps["e2e:terminal-messaging"], ("e2e", "full"))
        self.assertEqual(steps[self.UNIT], ("gate_scripts", "both"))
        for tier, files, listed in (("fast", gate_list.SCRIPTS_ONLY, True), ("full", gate_list.DOCS_ONLY, True),
                                    ("fast", gate_list.DOCS_ONLY, False), ("fast", gate_list.ENGINE_CORE, False),
                                    ("fast", gate_list.DESKTOP_ONLY, False)):
            with self.subTest(tier=tier, files=files):
                self.assertEqual(self.UNIT in gate_list.listed_steps(tier, files), listed)

    def test_the_terminal_rig_runs_only_on_a_linux_host_that_asks_for_it(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        ran = Path(scratch.name) / "ran"
        functions = "".join(re.search(rf"^{name}\(\) \{{\n.*?^\}}\n", self.CHECK_ALL, re.MULTILINE | re.DOTALL)[0]
                            for name in ("skip_note", "terminal_messaging"))
        for system, opted, reason in (("Darwin", "1", "only Linux can limit"), ("Linux", "", "set SOYEHT_TERMINAL_RIG=1"),
                                      ("Linux", "1", None)):
            with self.subTest(system=system, opted=opted):
                script = (f"skip_file=/dev/null; current_step=the:step\nuname() {{ echo {system}; }}\n"
                          f'uv() {{ echo "$@" > {ran}; }}\n{functions}SOYEHT_TERMINAL_RIG={opted} terminal_messaging')
                result = subprocess.run(["bash", "-c", script], capture_output=True, text=True)
                self.assertEqual((result.returncode, "SKIPPED the:step: " in result.stdout), (0, reason is not None))
                self.assertIn(reason or "", result.stdout)
                self.assertEqual(ran.exists(), reason is None)
        self.assertIn("scripts/e2e_real_terminal_messaging.py --install --require stand-in --require-loopback",
                      ran.read_text())
        # The one place that opts in, for every run of the gate on the Linux host.
        self.assertIn("    export SOYEHT_TERMINAL_RIG=1\n", (gate_list.ROOT / "scripts/remote_gate.sh").read_text())


if __name__ == "__main__":
    unittest.main()
