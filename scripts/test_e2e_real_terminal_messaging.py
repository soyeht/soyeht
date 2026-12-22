import io
import json
import tarfile
import tempfile
import unittest
import urllib.request
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import e2e_terminal_harnesses as harnesses
from e2e_model_server import UNSCRIPTED, ModelServer, user_texts
from e2e_real_terminal_messaging import choose, drawn, said, unmet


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
        program.touch()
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
        self.assertEqual([path.name for path in program.parent.iterdir()], ["codex"])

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

    def test_a_conversation_is_its_kinds_and_words(self):
        self.assertEqual(said([{"kind": "user_message", "text": "a", "seq": "1"},
                               {"kind": "turn_end", "stopReason": "end_turn", "seq": "2"}]),
                         [("user_message", "a"), ("turn_end", "end_turn")])


if __name__ == "__main__":
    unittest.main()
