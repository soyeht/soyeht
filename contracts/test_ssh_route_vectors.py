"""The vector file of the ssh route is what contracts/ssh_route_vectors.py writes, and its cases agree
with the grammar and the rules of contract 22, section 4."""

import json
import re
import unittest

import ssh_route_vectors

USER = r"[A-Za-z0-9._][A-Za-z0-9._-]{0,63}"
NAME = r"[A-Za-z0-9][A-Za-z0-9._-]{0,252}"
V6 = r"\[([0-9A-Fa-f:.]{2,45}(?:%[A-Za-z0-9._-]{1,32})?)\]"
TARGET = re.compile(rf"(?:({USER})@)?(?:({NAME})|{V6})(?::([0-9]{{1,5}}))?")


def parse(text):
    """The user, host and port of a target, or None when the text is not one."""
    match = TARGET.fullmatch(text)
    if match is None or "\n" in text:
        return None
    user, name, v6, port = match.groups()
    if port is not None and not 1 <= int(port) <= 65535:
        return None
    return user, name or v6, int(port) if port else None


def classify(after_greeting, status, stderr):
    if after_greeting:
        return "ended"
    by_status = {127: "not_installed", 126: "not_installed", 5: "not_registered", 6: "not_started",
                 3: "not_started", 4: "refused", 1: "version"}
    if status in by_status:
        return by_status[status]
    if status == 255 or status is None:
        if "Permission denied" in stderr or "Too many authentication failures" in stderr:
            return "needs_login"
        if ("Host key verification failed" in stderr
                or "REMOTE HOST IDENTIFICATION HAS CHANGED" in stderr):
            return "host_key"
        return "unreachable"
    return "not_soyeht"


def read(case, greeting, cap):
    """What a client makes of the first bytes it reads."""
    text = case["repeats"] * case["times"] if "repeats" in case else case["reads"]
    consumed = 0
    while True:
        end = text.find("\n", consumed)
        if end < 0:
            return ("not_soyeht" if len(text) > cap else "waiting"), None
        line = text[consumed:end].removesuffix("\r")
        consumed = end + 1
        if line == greeting:
            return "bridge", text[consumed:]
        if re.fullmatch(r"soyeht-connect [1-9][0-9]*", line):
            return "version", None
        if consumed > cap:
            return "not_soyeht", None


class SshRouteVectorTests(unittest.TestCase):
    def setUp(self):
        self.vectors = json.loads(ssh_route_vectors.TEXT)

    def test_the_file_is_what_the_script_writes(self):
        self.assertEqual(ssh_route_vectors.main(["--check"]), 0)

    def test_every_target_is_its_user_host_and_port_and_no_refused_text_is_a_target(self):
        for target in self.vectors["targets"]:
            self.assertEqual(
                parse(target["text"]), (target["user"], target["host"], target["port"]), target["text"]
            )
        for refused in self.vectors["refused"]:
            self.assertIsNone(parse(refused["text"]), refused)

    def test_the_target_follows_two_hyphens_and_the_command_is_the_last_argument(self):
        options = self.vectors["options"]
        for target in self.vectors["targets"]:
            arguments = target["arguments"]
            self.assertEqual(arguments[: len(options)], options)
            rest = arguments[len(options):]
            if target["port"]:
                self.assertEqual(rest[:2], ["-p", str(target["port"])])
                rest = rest[2:]
            destination = (target["user"] + "@" if target["user"] else "") + target["host"]
            self.assertEqual(rest, ["--", destination, self.vectors["command"]])
            self.assertFalse(destination.startswith("-"))

    def test_the_options_take_the_route_out_of_the_persons_configuration(self):
        options = self.vectors["options"]
        given = {options[i + 1] for i, argument in enumerate(options) if argument == "-o"}
        remote = ssh_route_vectors.REMOTE
        for option in (
            "BatchMode=yes", "RemoteCommand=none", "ControlPath=none", "ClearAllForwardings=yes",
            "ForwardAgent=no", "ForwardX11=no", "PermitLocalCommand=no", "LogLevel=ERROR",
            f"ConnectTimeout={remote['sshConnectSeconds']}",
            f"ServerAliveInterval={remote['sshAliveSeconds']}",
            f"ServerAliveCountMax={remote['sshAliveMisses']}",
        ):
            self.assertIn(option, given)
        self.assertEqual(options[:3], ["-T", "-e", "none"])
        self.assertEqual(self.vectors["command"], remote["bridgeCommand"])

    def test_the_greeting_is_a_whole_line_and_a_later_version_is_told_apart(self):
        cap = ssh_route_vectors.POLICY["caps"]["bridgePreambleBytes"]
        for case in self.vectors["greetings"]:
            found, frames = read(case, self.vectors["greeting"], cap)
            self.assertEqual(found, case["is"], case.get("why", case.get("reads")))
            self.assertEqual(frames, case.get("frames"))

    def test_every_end_of_the_route_has_one_reason_and_only_two_are_tried_again(self):
        for outcome in self.vectors["outcomes"]:
            self.assertEqual(
                classify(outcome["afterGreeting"], outcome["status"], outcome["stderr"]),
                outcome["reason"],
                outcome,
            )
        named = {outcome["reason"] for outcome in self.vectors["outcomes"]}
        self.assertEqual(named, set(self.vectors["reasons"]))
        self.assertEqual(self.vectors["retried"], ["unreachable", "ended"])


if __name__ == "__main__":
    unittest.main()
