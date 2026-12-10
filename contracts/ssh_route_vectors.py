"""Writes, or checks, the vector file of the `ssh` route to a remote machine (contract 22, section 4).

    uv run python contracts/ssh_route_vectors.py          write contracts/vectors/ssh-route.json
    uv run python contracts/ssh_route_vectors.py --check  fail when the file is not what this script writes

The cases are written here by hand from the rules of `docs/contracts/22-remote-machines.md`. The
script lays them out and builds each argument list from the values of `x-clientPolicy.remote` in
`protocol.json`, so that the file cannot drift from the policy. Every client that starts `ssh`
passes the whole file: what a target is, the exact arguments, where the greeting is, and what an
end of the route means.
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
OUTPUT = ROOT / "vectors" / "ssh-route.json"
POLICY = json.loads((ROOT / "protocol.json").read_text())["x-clientPolicy"]
REMOTE = POLICY["remote"]


def options():
    """The arguments before the port and the target, the same for every machine."""
    fixed = [
        "BatchMode=yes",
        "RemoteCommand=none",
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


def arguments(user, host, port):
    """Everything after the program for one target: options, port, `--`, destination, command."""
    destination = f"{user}@{host}" if user else host
    port_arguments = ["-p", str(port)] if port else []
    return options() + port_arguments + ["--", destination, REMOTE["bridgeCommand"]]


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
    ("ssh://ana@gpu-box", "an address form this version does not take"),
    ("2001:db8::7", "an IPv6 address outside brackets"),
    ("[2001:db8::7", "an open bracket"),
    ("[gpu-box]", "brackets around a name"),
    ("gpu-box;id", "a character a host does not have"),
    ("gpu-box$(id)", "a character a host does not have"),
    ("gpu-box/path", "a character a host does not have"),
    (".gpu-box", "a host that starts with a dot"),
    ("gpu‮box", "a character that hides text"),
    ("a" * 65 + "@gpu-box", "a user that is too long"),
    ("h" * 254, "a host that is too long"),
]

GREETING = REMOTE["bridgeGreeting"]

# What the client reads first, and what it makes of it. `frames` is what follows the greeting line.
# A case with `repeats` and `times` reads that text that many times.
GREETINGS = [
    {"reads": f"\n{GREETING}\nFRAMES", "is": "bridge", "frames": "FRAMES"},
    {"reads": f"{GREETING}\nFRAMES", "is": "bridge", "frames": "FRAMES"},
    {"reads": f"Last login: Mon\nWelcome to gpu-box\n\n{GREETING}\nFRAMES", "is": "bridge",
     "frames": "FRAMES"},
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
    {"repeats": "motd\n", "times": POLICY["caps"]["bridgePreambleBytes"] // 5 + 1,
     "is": "not_soyeht", "why": "more than bridgePreambleBytes without a greeting"},
]

# How the route ended, and the reason the client shows. `status` is the exit status of `ssh`,
# which is the remote command's when `ssh` itself worked, and null when the client ended it.
OUTCOMES = [
    (True, 0, "", "ended"),
    (True, 255, "client_loop: send disconnect: Broken pipe", "ended"),
    (True, 255, "Timeout, server gpu-box not responding.", "ended"),
    (True, 6, "", "ended"),
    (True, None, "", "ended"),
    (False, 127, "sh: 1: soyeht: not found", "not_installed"),
    (False, 127, "bash: line 1: soyeht: command not found", "not_installed"),
    (False, 126, "sh: 1: soyeht: Permission denied", "not_installed"),
    (False, 5, "", "not_registered"),
    (False, 6, "", "not_started"),
    (False, 3, "", "not_started"),
    (False, 4, "", "refused"),
    (False, 1, "unknown command", "version"),
    (False, 255, "ana@gpu-box: Permission denied (publickey).", "needs_login"),
    (False, 255, "ana@gpu-box: Permission denied (publickey,password,keyboard-interactive).",
     "needs_login"),
    (False, 255, "Received disconnect from 10.0.0.7 port 22:2: Too many authentication failures",
     "needs_login"),
    (False, 255, "Host key verification failed.", "host_key"),
    (False, 255, "@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @", "host_key"),
    (False, 255, "ssh: Could not resolve hostname gpu-box: nodename nor servname provided, or not known",
     "unreachable"),
    (False, 255, "ssh: connect to host gpu-box port 22: Connection refused", "unreachable"),
    (False, 255, "ssh: connect to host gpu-box port 22: Operation timed out", "unreachable"),
    (False, 255, "Connection closed by 10.0.0.7 port 22", "unreachable"),
    (False, 255, "", "unreachable"),
    (False, None, "", "unreachable"),
    (False, 0, "", "not_soyeht"),
    (False, 2, "", "not_soyeht"),
    (False, 130, "", "not_soyeht"),
]

# The reasons a timer tries again by itself. Every other reason waits for the person.
RETRIED = ["unreachable", "ended"]
REASONS = [
    "ended", "unreachable", "needs_login", "host_key", "not_installed", "not_registered",
    "not_started", "refused", "version", "not_soyeht",
]


def document():
    return {
        "description": (
            "The ssh route to a remote machine (contract 22, section 4): which texts are a "
            "target, the arguments a client gives ssh for each (after the program), where the "
            "bridge's greeting is in what the client reads, and what an end of the route means. "
            "Written by contracts/ssh_route_vectors.py for the values of x-clientPolicy.remote."
        ),
        "policy": "x-clientPolicy.remote",
        "options": options(),
        "command": REMOTE["bridgeCommand"],
        "greeting": GREETING,
        "targets": [
            {"text": text, "user": user, "host": host, "port": port,
             "arguments": arguments(user, host, port)}
            for text, user, host, port in TARGETS
        ],
        "refused": [{"text": text, "why": why} for text, why in REFUSED],
        "greetings": GREETINGS,
        "outcomes": [
            {"afterGreeting": after, "status": status, "stderr": stderr, "reason": reason}
            for after, status, stderr, reason in OUTCOMES
        ],
        "reasons": REASONS,
        "retried": RETRIED,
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
