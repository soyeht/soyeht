"""Writes, or checks, the vector file of the `ssh` route to a remote machine (contract 22, section 4).

    uv run python contracts/ssh_route_vectors.py          write contracts/vectors/ssh-route.json
    uv run python contracts/ssh_route_vectors.py --check  fail when the file is not what this script writes

The cases are written here by hand from the rules of `docs/contracts/22-remote-machines.md`. The
script lays them out and builds each argument list from the values of `x-clientPolicy.remote` in
`protocol.json`, so that the file cannot drift from the policy. Every client that starts `ssh`
passes the whole file: what a target is, the exact arguments, the command a person is shown, where
the greeting is, what an end of the route means, and the command that makes an account linger.
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OUTPUT = ROOT / "vectors" / "ssh-route.json"
POLICY = json.loads((ROOT / "protocol.json").read_text())["x-clientPolicy"]
REMOTE = POLICY["remote"]
TEXTS = POLICY["texts"]
CAP = POLICY["caps"]["bridgePreambleBytes"]

# Options a configuration may set that only a later `ssh` knows. An `ssh` from before them reads
# `IgnoreUnknown` first and skips them; one that knows them takes the value given here.
LATER_OPTIONS = ["SessionType", "StdinNull", "ForkAfterAuthentication"]


def options():
    """The arguments before the port and the target, the same for every machine."""
    fixed = [
        "IgnoreUnknown=" + ",".join(LATER_OPTIONS),
        "BatchMode=yes",
        "RemoteCommand=none",
        "SessionType=default",
        "StdinNull=no",
        "ForkAfterAuthentication=no",
        "ControlPath=none",
        "ClearAllForwardings=yes",
        "ForwardAgent=no",
        "ForwardX11=no",
        "PermitLocalCommand=no",
        "LogLevel=ERROR",
        f"ConnectTimeout={REMOTE['sshConnectSeconds']}",
        f"ServerAliveInterval={REMOTE['sshAliveSeconds']}",
        f"ServerAliveCountMax={REMOTE['sshAliveMisses']}",
    ]
    arguments = ["-T", "-e", "none"]
    for option in fixed:
        arguments += ["-o", option]
    return arguments


def destination(user, host):
    return f"{user}@{host}" if user else host


def arguments(user, host, port):
    """Everything after the program for one target: options, port, `--`, destination, command."""
    port_arguments = ["-p", str(port)] if port else []
    return options() + port_arguments + ["--", destination(user, host), REMOTE["bridgeCommand"]]


def shown(user, host, port):
    """The command a person runs once in a terminal to sign in or to check a host key."""
    return " ".join(["ssh", *(["-p", str(port)] if port else []), destination(user, host)])


# What the person types, and the user, host and port it is: (text, user, host, port).
TARGETS = [
    ("gpu-box", None, "gpu-box", None),
    ("ana@gpu-box", "ana", "gpu-box", None),
    ("ana@gpu-box.example.org:2222", "ana", "gpu-box.example.org", 2222),
    ("10.0.0.7", None, "10.0.0.7", None),
    ("deploy_1@10.0.0.7:22", "deploy_1", "10.0.0.7", 22),
    ("build.server_2", None, "build.server_2", None),
    ("[2001:db8::7]", None, "2001:db8::7", None),
    ("ana@[2001:db8::7]:2222", "ana", "2001:db8::7", 2222),
    ("[fe80::1%en0]", None, "fe80::1%en0", None),
    ("box:65535", None, "box", 65535),
    ("a" * 64 + "@" + "h" * 253, "a" * 64, "h" * 253, None),
]

# Texts that are no target, each with why. None of them reaches `ssh`.
REFUSED = [
    ("", "empty"),
    (" ", "a blank"),
    ("gpu box", "a blank"),
    ("gpu-box ", "a blank"),
    ("gpu\tbox", "a control character"),
    ("gpu-box\n", "a control character"),
    ("gpu\u0000box", "a control character"),
    ("-oProxyCommand=id", "starts with a hyphen"),
    ("-l", "starts with a hyphen"),
    ("ana@-gpu-box", "a host that starts with a hyphen"),
    ("-ana@gpu-box", "starts with a hyphen"),
    ("@gpu-box", "an empty user"),
    ("ana@", "an empty host"),
    ("ana@bia@gpu-box", "two users"),
    ("ana:secret@gpu-box", "a character a user name does not have"),
    ("gpu-box:", "an empty port"),
    ("gpu-box:0", "a port out of range"),
    ("gpu-box:65536", "a port out of range"),
    ("gpu-box:22:22", "two ports"),
    ("gpu-box:ssh", "a port that is not a number"),
    ("gpu-box:+22", "a port that is not a number"),
    ("gpu-box:２２", "a port in digits that are not ASCII"),
    ("ssh://ana@gpu-box", "an address form this version does not take"),
    ("2001:db8::7", "an IPv6 address outside brackets"),
    ("[2001:db8::7", "an open bracket"),
    ("[gpu-box]", "brackets around a name"),
    ("gpu-box;id", "a character a host does not have"),
    ("gpu-box$(id)", "a character a host does not have"),
    ("gpu-box/path", "a character a host does not have"),
    (".gpu-box", "a host that starts with a dot"),
    ("gpu‮box", "a character that hides text"),
    ("aná@gpu-box", "a user with a letter that is not ASCII"),
    ("gpu-böx", "a host with a letter that is not ASCII"),
    ("例え.jp", "a host in letters that are not ASCII"),
    ("gpu-bоx", "a host with a letter that only looks like an ASCII one"),
    ("a" * 65 + "@gpu-box", "a user that is too long"),
    ("h" * 254, "a host that is too long"),
]

GREETING = REMOTE["bridgeGreeting"]

# What the client reads first, and what it makes of it. `frames` is what follows the greeting line.
# A case with `repeats` and `times` reads that text that many times, then `then`. The bytes before
# the greeting line are the preamble, and it may hold up to bridgePreambleBytes.
GREETINGS = [
    {"reads": f"\n{GREETING}\nFRAMES", "is": "bridge", "frames": "FRAMES"},
    {"reads": f"{GREETING}\nFRAMES", "is": "bridge", "frames": "FRAMES"},
    {"reads": f"Last login: Mon\nWelcome to gpu-box\n\n{GREETING}\nFRAMES", "is": "bridge",
     "frames": "FRAMES"},
    {"reads": f"Welcome \n{GREETING}\nFRAMES", "is": "bridge", "frames": "FRAMES",
     "why": "a login left a line unfinished, and the bridge's own line feed ends it"},
    {"reads": f"{GREETING}\r\nFRAMES", "is": "bridge", "frames": "FRAMES",
     "why": "a carriage return before the line feed is not part of the line"},
    {"reads": f"Welcome {GREETING}\n", "is": "waiting",
     "why": "the greeting is a whole line; a line that only ends with it is login text"},
    {"reads": f" {GREETING}\n", "is": "waiting", "why": "a blank before it makes another line"},
    {"reads": f"{GREETING} \n", "is": "waiting", "why": "a blank after it makes another line"},
    {"reads": "soyeht-connect\n", "is": "waiting", "why": "no version"},
    {"reads": GREETING, "is": "waiting", "why": "the line has not ended"},
    {"reads": "soyeht-connect 2\n", "is": "version",
     "why": "a bridge of a later version: this client is the older one"},
    {"reads": "soyeht-connect 10\n", "is": "version", "why": "10 is not 1"},
    {"reads": "soyeht-connect 01\n", "is": "waiting", "why": "not a version as the bridge writes one"},
    {"repeats": "x", "times": CAP - 1, "then": f"\n{GREETING}\nFRAMES", "is": "bridge",
     "frames": "FRAMES", "why": "a preamble of exactly bridgePreambleBytes, its line feed counted"},
    {"repeats": "x", "times": CAP, "then": f"\n{GREETING}\nFRAMES", "is": "not_soyeht",
     "why": "one byte more than bridgePreambleBytes before the greeting"},
    {"repeats": "x", "times": CAP + 1, "then": "", "is": "not_soyeht",
     "why": "a line that never ends is given up on at the bound, not waited for"},
    {"repeats": "motd\n", "times": CAP // 5 + 1, "then": "", "is": "not_soyeht",
     "why": "more than bridgePreambleBytes of lines without a greeting"},
]

# How the route ended, and the reason the client shows. `status` is the exit status of `ssh`,
# which is the remote command's when `ssh` itself worked, and null when the client ended it or
# `ssh` was ended by a signal. `spawned` false is an `ssh` that is missing or could not start.
# The rows of one status are tried in this order and the first that matches wins.
OUTCOMES = [
    # after, spawned, status, stderr, reason
    (True, True, 0, "", "ended"),
    (True, True, 255, "client_loop: send disconnect: Broken pipe", "ended"),
    (True, True, 255, "Timeout, server gpu-box not responding.", "ended"),
    (True, True, 6, "", "ended"),
    (True, True, None, "", "ended"),
    (False, False, None, "", "ssh_unusable"),
    (False, True, 127, "sh: 1: soyeht: not found", "not_installed"),
    (False, True, 127, "sh: line 1: exec: soyeht: not found", "not_installed"),
    (False, True, 127, "bash: line 1: soyeht: command not found", "not_installed"),
    (False, True, 126, "sh: 1: soyeht: Permission denied", "not_installed"),
    (False, True, 5, '{"event":"cli.connect_failed","kind":"not_registered"}', "not_registered"),
    (False, True, 6, '{"event":"cli.connect_failed","kind":"not_started"}', "not_started"),
    (False, True, 3, '{"event":"cli.connect_failed","kind":"no_engine"}', "not_started"),
    (False, True, 4, '{"event":"cli.connect_failed","kind":"refused"}', "refused"),
    (False, True, 1, '{"event":"cli.connect_failed","kind":"failed"}', "failed"),
    (False, True, 1, "", "failed"),
    (False, True, 255, "command-line: line 0: Bad configuration option: sessiontype", "ssh_unusable"),
    (False, True, 255, "/Users/ana/.ssh/config: line 7: Bad configuration option: nosuchoption",
     "ssh_unusable"),
    (False, True, 255, "Bad owner or permissions on /home/ana/.ssh/config", "ssh_unusable"),
    (False, True, 255, "Host key verification failed.", "host_key"),
    (False, True, 255, "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @", "host_key"),
    (False, True, 255,
     "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @\n"
     "Password authentication is disabled to avoid man-in-the-middle attacks.\n"
     "ana@gpu-box: Permission denied (publickey,password).", "host_key"),
    (False, True, 255, "ana@gpu-box: Permission denied (publickey).", "needs_login"),
    (False, True, 255, "ana@gpu-box: Permission denied (publickey,password,keyboard-interactive).",
     "needs_login"),
    (False, True, 255, "Received disconnect from 10.0.0.7 port 22:2: Too many authentication failures",
     "needs_login"),
    (False, True, 255, "ssh: Could not resolve hostname gpu-box: nodename nor servname provided, or not known",
     "unreachable"),
    (False, True, 255, "ssh: connect to host gpu-box port 22: Connection refused", "unreachable"),
    (False, True, 255, "ssh: connect to host gpu-box port 22: Operation timed out", "unreachable"),
    (False, True, 255, "Connection closed by 10.0.0.7 port 22", "unreachable"),
    (False, True, 255, "", "unreachable"),
    (False, True, None, "", "unreachable"),
    (False, True, 0, "", "not_soyeht"),
    (False, True, 2, "", "not_soyeht"),
    (False, True, 130, "", "not_soyeht"),
]

# What a text on standard error means when `ssh` itself failed (status 255), in the order tried.
STDERR_RULES = [
    {"holds": ["Bad configuration option", "Bad owner or permissions"], "reason": "ssh_unusable"},
    {"holds": ["Host key verification failed", "REMOTE HOST IDENTIFICATION HAS CHANGED"],
     "reason": "host_key"},
    {"holds": ["Permission denied", "Too many authentication failures"], "reason": "needs_login"},
]

# The reasons a timer tries again by itself. Every other reason waits for the person.
RETRIED = ["unreachable", "ended"]
REASONS = [
    "ended", "unreachable", "needs_login", "host_key", "ssh_unusable", "not_installed",
    "not_registered", "not_started", "refused", "failed", "version", "not_soyeht",
]

# The command a person is shown to make an account linger (section 6): it names `machine.user` only
# when that is a user of the target grammar, because the person pastes it into a root shell. For
# any other, the fixed text, which names the account of whoever runs it.
LINGER_USERS = [
    ("ana", True), ("deploy_1.x-y", True), ("a" * 64, True),
    (None, False), ("", False), ("-ana", False), ("ana; reboot", False), ("$(id)", False),
    ("ana root", False), ("ana\nroot", False), ("ana\n", False), ("an\u00e3", False),
    ("ana`id`", False), ("ana'x", False), ("\u0663\u0664", False), ("a" * 65, False),
]


def linger_command(user, named):
    return f"{TEXTS['machineLingerCommandFor']} {user}" if named else TEXTS["machineLingerCommand"]


def document():
    return {
        "description": (
            "The ssh route to a remote machine (contract 22, section 4): which texts are a "
            "target, the arguments a client gives ssh for each (after the program) and the "
            "command a person is shown for it, where the bridge's greeting is in what the "
            "client reads, what an end of the route means, and the command that makes the "
            "engine's account linger (section 6). Written by contracts/ssh_route_vectors.py "
            "for the values of x-clientPolicy.remote and its texts."
        ),
        "policy": "x-clientPolicy.remote",
        "options": options(),
        "command": REMOTE["bridgeCommand"],
        "greeting": GREETING,
        "targets": [
            {"text": text, "user": user, "host": host, "port": port,
             "arguments": arguments(user, host, port), "shown": shown(user, host, port)}
            for text, user, host, port in TARGETS
        ],
        "refused": [{"text": text, "why": why} for text, why in REFUSED],
        "greetings": GREETINGS,
        "stderrRules": STDERR_RULES,
        "outcomes": [
            {"afterGreeting": after, "spawned": spawned, "status": status, "stderr": stderr,
             "reason": reason}
            for after, spawned, status, stderr, reason in OUTCOMES
        ],
        "reasons": REASONS,
        "retried": RETRIED,
        "lingerCommands": [
            {"user": user, "command": linger_command(user, named)} for user, named in LINGER_USERS
        ],
    }


TEXT = json.dumps(document(), indent=2, ensure_ascii=True) + "\n"


def main(argv):
    if "--check" in argv:
        if not OUTPUT.is_file() or OUTPUT.read_text() != TEXT:
            print(f"stale: {OUTPUT.name}; run contracts/ssh_route_vectors.py", file=sys.stderr)
            return 1
        return 0
    OUTPUT.write_text(TEXT)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
