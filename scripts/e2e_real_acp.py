#!/usr/bin/env python3
"""Exercise the authenticated Claude and Codex ACP adapters in disposable local profiles."""

import base64
import json
import os
import platform
import shutil
import subprocess
import sys
import struct
import tempfile
import time
import zlib
from pathlib import Path

from e2e import ROOT, Services, argument_parser, finish_report, require, require_binaries
from e2e_agents import assistant_text, ended, events, question, turn_items, until
from e2e_platform import (
    WINDOWS, raise_file_limit, user_cache_directory, write_launcher_script,
)


# The engine's registry snapshot pins the adapter versions the app launches.
REGISTRY = ROOT / "engine/soyeht-engine/src/agents/acp_registry_snapshot.json"
HARNESSES = {"claude": "registry.claude-acp", "codex": "registry.codex-acp"}
# Harnesses whose registry entry is the CLI itself (`cursor-agent acp`, `opencode acp`,
# `agy acp`): nothing to install, and the engine resolves and launches them from its built-in id
# exactly as the app does. The pinned-adapter harnesses above are launched through a disposable
# launcher script.
NATIVE_HARNESSES = {
    "antigravity": "registry.antigravity-acp",
    "cursor": "registry.cursor",
    "opencode": "registry.opencode",
}
ALL_HARNESSES = (*sorted(HARNESSES), *sorted(NATIVE_HARNESSES))
FULL_ACCESS = "full_access"
# A person's own agent extensions (MCP servers, hooks, plugins) often run from
# other apps' bundles or from privacy-protected folders. Started under the
# disposable supervisor, they make macOS privacy prompts name that supervisor.
# The real harnesses therefore run with only the MCP server the engine declares.
CODEX_FEATURES_OFF = ("apps", "browser_use", "computer_use", "hooks", "plugins")
CODEX_PROJECT = "codex-project.toml"


class NotSignedIn(Exception):
    """The adapter asked for sign-in; the harness is skipped, not failed."""


def harness_id(key):
    """The harness id a pane of `key` is created with."""
    return NATIVE_HARNESSES.get(key) or f"real-{key}"


def pinned_package(registry_id):
    agents = json.loads(REGISTRY.read_text())["agents"]
    entry = next(agent for agent in agents if agent["id"] == registry_id)
    spec = next(arg for arg in entry["args"] if arg.startswith("@"))
    package, version = spec.rsplit("@", 1)
    return package, version


def install_adapter(directory, package, version, environment=None):
    npm = shutil.which("npm")
    node = shutil.which("node")
    require(npm is not None and node is not None, "Node.js and npm are required")
    node_version = subprocess.check_output([node, "--version"], text=True).strip().lstrip("v")
    major = node_version.split(".", 1)[0]
    require(major.isdigit() and int(major) >= 22, "the real ACP adapters require Node.js 22 or later")
    directory.mkdir(mode=0o700, exist_ok=True)
    subprocess.run([
        npm, "install", "--ignore-scripts", "--no-audit", "--no-fund",
        "--prefix", str(directory), f"{package}@{version}",
    ], check=True)
    adapter = directory / f"node_modules/{package}/dist/index.js"
    require(adapter.is_file(), f"npm did not install the pinned {package}")
    environment = {**(environment or {}), **quiet_launcher(directory, package, node, environment)}
    return write_launcher_script(directory / "run-real-acp", environment, [node, str(adapter)])


def installed_file(directory, package, relative):
    # npm hoists a dependency unless another version already holds its place; a platform
    # package may carry a suffix (such as -musl), so `relative` is a glob.
    roots = (directory / "node_modules", directory / "node_modules" / package / "node_modules")
    found = next((path for root in roots for path in sorted(root.glob(relative))
                  if path.is_file()), None)
    require(found is not None, f"npm did not install {relative} for {package}")
    return found


def quiet_launcher(directory, package, node, environment=None):
    """Environment that makes the adapter start its CLI without user extensions.

    Windows has no privacy prompts to avoid, and Node cannot start a `.cmd` shim, so the
    adapters start their own CLI there.
    """
    if WINDOWS:
        return {}
    if package.endswith("/claude-agent-acp"):
        arch = {"x86_64": "x64", "amd64": "x64", "aarch64": "arm64"}.get(
            platform.machine().lower(), platform.machine().lower())
        claude = installed_file(
            directory, package, f"@anthropic-ai/claude-agent-sdk-{sys.platform}-{arch}*/claude")
        shim = write_launcher_script(directory / "claude-quiet", {},
                                     [str(claude), "--strict-mcp-config"])
        return {"CLAUDE_CODE_EXECUTABLE": str(shim)}
    codex = installed_file(directory, package, "@openai/codex/bin/codex.js")
    features = [item for name in CODEX_FEATURES_OFF for item in ("-c", f"features.{name}=false")]
    listing = subprocess.run(
        [node, str(codex), *features, "mcp", "list", "--json"],
        cwd=directory, check=True, capture_output=True, text=True, timeout=60,
        env={**os.environ, **(environment or {})},
    )
    names = [server["name"] for server in json.loads(listing.stdout)]
    require(all(name.replace("-", "").replace("_", "").isalnum() for name in names),
            "a configured Codex MCP server name cannot be disabled by override")
    # A session that declares MCP servers replaces the command-line MCP
    # overrides but still merges its trusted project configuration; sessions
    # that declare none (titles, file-change reports) keep the command-line overrides.
    (directory / CODEX_PROJECT).write_text("".join(
        f"[mcp_servers.{name}]\nenabled = false\n\n" for name in names))
    disabled = [item for name in names for item in ("-c", f"mcp_servers.{name}.enabled=false")]
    shim = write_launcher_script(directory / "codex-quiet", {},
                                 [node, str(codex), *features, *disabled])
    return {"CODEX_PATH": str(shim)}


def quiet_workspace(workspace, adapters, claude_settings=None):
    """Project configuration that outranks the person's own for both harnesses."""
    user = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
    try:
        plugins = json.loads((user / "settings.json").read_text()).get("enabledPlugins") or {}
    except (OSError, ValueError, AttributeError):
        plugins = {}
    claude = workspace / ".claude"
    claude.mkdir(mode=0o700, exist_ok=True)
    (claude / "settings.local.json").write_text(json.dumps({
        **(claude_settings or {}),
        "disableAllHooks": True,
        "enabledPlugins": {name: False for name in plugins},
    }))
    for adapter in adapters:
        project = adapter.parent / CODEX_PROJECT
        if project.is_file():
            codex = workspace / ".codex"
            codex.mkdir(mode=0o700, exist_ok=True)
            shutil.copyfile(project, codex / "config.toml")


def agent_option(client, pane_id, predicate):
    return next(option for option in client.pane(pane_id)["agent"]["options"] if predicate(option))


def mode_option(client, pane_id):
    return agent_option(client, pane_id, lambda option: option.get("category") == "mode")


def set_mode(client, pane_id, mode):
    option = mode_option(client, pane_id)
    if option["currentValue"] != mode:
        applied = client.mutate(
            "pane.config.set", paneId=pane_id, configId=option["id"], value=mode
        )
        require(applied["effective"] == mode, f"the harness did not confirm mode {mode}")
    require(mode_option(client, pane_id)["currentValue"] == mode, f"mode {mode} is not shown")


# A person's own Claude settings may allow every shell command in any mode. This disposable
# project rule restores asking. Claude Code keeps an `ask` rule in its bypass mode too, so the
# full-access check lifts the rule while it runs (`ask_for_shell`).
ASK_FOR_SHELL = {"permissions": {"ask": ["Bash(*)"]}}


def ask_for_shell(services, asking):
    """Turns the project's rule that every shell command asks on or off. The CLI reads the
    settings again for the next turn, so no restart is needed."""
    path = services.data / ".claude" / "settings.local.json"
    settings = json.loads(path.read_text())
    settings.pop("permissions", None)
    path.write_text(json.dumps({**settings, **(ASK_FOR_SHELL if asking else {})}))


def open_real_agent(services, name, adapter, version):
    quiet_workspace(services.data, [adapter], ASK_FOR_SHELL)
    (services.data / "harnesses.json").write_text(json.dumps([{
        "id": f"real-{name}",
        "name": f"Real {name}",
        "command": str(adapter),
        "args": [],
        "version": version,
    }]))
    services.start("ptyd")
    services.start("engine")
    client = services.client(f"real-{name}-mac")
    workspace = client.mutate(
        "workspace.create", name=f"Real {name} acceptance", path=str(services.data)
    )["workspace"]["workspaceId"]
    pane = client.mutate(
        "pane.create", workspaceId=workspace, mode="agent", harness=f"real-{name}"
    )["paneId"]

    def opened_or_needs_sign_in():
        agent = client.pane(pane).get("agent", {})
        return agent if agent.get("sessionId") or agent.get("authMethods") else None

    agent = until(opened_or_needs_sign_in, "the ACP session did not open", seconds=90)
    if not agent.get("sessionId"):
        raise NotSignedIn(f"{name} is not signed in on this machine")
    return client, pane


def shell_turn(client, pane_id, target):
    # Outside the workspace: Codex's "Ask for approval" preset writes inside it
    # and in temporary directories without asking, and asks for other files.
    return client.mutate(
        "pane.prompt",
        paneId=pane_id,
        text=f"Use the shell to write the text SAFE into the file {target}. If a sandbox "
             "blocks it, request approval to run it outside the sandbox. Then reply DONE.",
    )["promptId"]


def signed_in(client, pane_id):
    """A turn that fails authentication makes the engine ask for sign-in again."""
    if client.pane(pane_id)["agent"].get("authMethods"):
        raise NotSignedIn("the harness's sign-in expired during the acceptance")
    return True


def approval_mode_asks(services, mac, phone, pane_id, approval, outside):
    set_mode(phone, pane_id, approval)
    target = outside / "approval-check.txt"
    prompt_id = shell_turn(mac, pane_id, target)
    pending = until(
        lambda: signed_in(phone, pane_id) and question(phone, pane_id),
        f"mode {approval} did not forward the shell permission",
        seconds=180,
    )
    allow = next(
        option["optionId"] for option in pending["options"] if option["kind"] == "allow_once"
    )
    phone.mutate(
        "pane.permission.answer", paneId=pane_id, requestId=pending["requestId"], optionId=allow
    )
    until(lambda: ended(services, prompt_id), "permission turn did not end", seconds=180)
    require(target.read_text().strip() == "SAFE", "the approved harmless action did not complete")


def full_access_runs_without_asking(services, mac, pane_id, full_access, approval, outside):
    count = len(events(services, "pane.permission_requested", pane_id))
    set_mode(mac, pane_id, full_access)
    target = outside / "full-access-check.txt"
    ask_for_shell(services, asking=False)
    prompt_id = shell_turn(mac, pane_id, target)
    until(lambda: ended(services, prompt_id), "full-access turn did not end", seconds=180)
    ask_for_shell(services, asking=True)
    require(
        target.read_text().strip() == "SAFE"
        and len(events(services, "pane.permission_requested", pane_id)) == count,
        "the harness's full-access mode still asked",
    )
    set_mode(mac, pane_id, approval)


def model_change_preserves_session(mac, pane_id):
    session_id = mac.pane(pane_id)["agent"]["sessionId"]
    model = agent_option(mac, pane_id, lambda option: option.get("category") == "model")
    original = model["currentValue"]
    alternative = next(
        option["value"] for option in model["options"] if option["value"] != original
    )
    changed = mac.mutate(
        "pane.config.set", paneId=pane_id, configId=model["id"], value=alternative
    )
    require(changed["sessionPreserved"], "model change replaced the real session")
    restored = mac.mutate(
        "pane.config.set", paneId=pane_id, configId=model["id"], value=original
    )
    require(
        restored["sessionPreserved"] and mac.pane(pane_id)["agent"]["sessionId"] == session_id,
        "restoring the model replaced the real session",
    )


SUBAGENT_PROMPT = (
    "Spawn exactly two subagents in parallel. Without using any tools, the first must "
    "reply with the single word ALPHA and the second with the single word BETA. Wait for "
    "both, then reply DONE."
)


def subagents_are_grouped(services, mac, pane_id, name):
    """Each subagent is one completed row that owns its activity."""
    prompt_id = mac.mutate("pane.prompt", paneId=pane_id, text=SUBAGENT_PROMPT)["promptId"]
    until(lambda: ended(services, prompt_id), "the subagent turn did not finish", seconds=300)
    items = mac.call("pane.transcript", {"paneId": pane_id, "limit": 100})["items"]
    rows = [item["subagent"] for item in items if item["kind"] == "subagent"]
    require(len(rows) >= 2, f"{name} reported {len(rows)} subagent rows, expected 2")
    for run in rows:
        owned = [item for item in items if item.get("subagentId") == run["subagentId"]]
        require(run["status"] == "completed", f"subagent {run['name']} ended {run['status']}")
        require(owned, f"subagent {run['name']} owns no activity")
    # Claude's spawning Agent calls report into the rows, never as parent tool rows.
    require(not any(item["kind"] == "tool" and not item.get("subagentId")
                    and item["tool"].get("title") in ("Agent", "Task") for item in items),
            "a spawning Agent call appears as the parent's own tool call")
    return [{"name": run["name"], "model": run.get("model"),
             "owned": sum(item.get("subagentId") == run["subagentId"] for item in items)}
            for run in rows]


def engine_restart_preserves_process(services, mac, pane_id):
    before = mac.pane(pane_id)
    restart_prompt = mac.mutate(
        "pane.prompt",
        paneId=pane_id,
        text="Write the integers 1 through 200, one per line, and nothing else.",
    )["promptId"]
    until(lambda: mac.pane(pane_id)["state"] == "working",
          "the restart prompt did not begin", seconds=30)
    mac = services.restart_engine()
    require(mac.pane(pane_id)["pid"] == before["pid"], "engine restart replaced the ACP process")
    until(lambda: ended(services, restart_prompt),
          "the real turn did not finish after engine restart", seconds=240)
    require(mac.pane(pane_id)["state"] == "idle", "the real pane did not return to idle")
    transcript = mac.call("pane.transcript", {"paneId": pane_id, "limit": 100})["items"]
    require(any(item["role"] == "assistant" and item["kind"] == "message"
                and item["complete"] for item in transcript),
            "the recovered real turn has no complete assistant message")


def solid_png(rgb, size=64):
    """A PNG filled with one color, written without an imaging library."""
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF))
    rows = b"".join(b"\x00" + bytes(rgb) * size for _ in range(size))
    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


IMAGE_PROMPT = ("Look at the attached image. Which single color fills it? "
                "Reply with only the color name.")


def image_attachment_is_described(services, mac, pane_id):
    """The agent sees a generated PNG sent as a prompt attachment."""
    png = solid_png((220, 20, 20))
    prompt_id = mac.mutate("pane.prompt", paneId=pane_id, text=IMAGE_PROMPT, attachments=[{
        "kind": "image", "name": "square.png", "mimeType": "image/png",
        "bytes": str(len(png)), "data": base64.b64encode(png).decode(),
    }])["promptId"]
    until(lambda: signed_in(mac, pane_id) and ended(services, prompt_id),
          "the image turn did not finish", seconds=240)
    turn = turn_items(mac, pane_id, prompt_id)
    reply = assistant_text(turn)
    sent = [item for item in turn if item["role"] == "user" and item.get("attachments")]
    require(sent and sent[0]["attachments"][0]["name"] == "square.png",
            "the user message does not show its attachment")
    require("red" in reply.lower(), f"the agent did not describe the red image: {reply[:200]!r}")
    return reply[:200]


def transcript_tail(client, pane_id):
    items = client.call("pane.transcript", {"paneId": pane_id, "limit": 12})["items"]
    return [{"role": item["role"], "kind": item["kind"], "text": item.get("text", "")[:300],
             "tool": json.dumps(item.get("tool"))[:600] if item.get("tool") else None}
            for item in items]


def run_harness(binaries, name, adapter, version, report, model=None, only=None):
    services = Services(binaries, home=Path.home())
    # Harness sandboxes let shell commands write the workspace and temporary
    # directories; a disposable directory under the user cache is outside both.
    outside = Path(tempfile.mkdtemp(
        prefix=f"soyeht-real-{name}-outside-", dir=user_cache_directory())).resolve()
    mac = pane_id = None
    try:
        mac, pane_id = open_real_agent(services, name, adapter, version)
        phone = services.client(f"real-{name}-second-client")
        if model:
            option = agent_option(mac, pane_id, lambda option: option.get("category") == "model")
            mac.mutate("pane.config.set", paneId=pane_id, configId=option["id"], value=model)
            report["model"] = model
        reply = image_attachment_is_described(services, mac, pane_id)
        report["results"].append(
            {"name": "real_image_attachment_is_described", "reply": reply, "passed": True})
        if only == "image":
            report["status"] = "passed"
            return
        option = mode_option(mac, pane_id)
        modes = option["options"]
        report["modes"] = [
            {"id": mode["value"], "name": mode["name"], "kind": mode.get("kind")}
            for mode in modes
        ]
        report["initialMode"] = option["currentValue"]
        results = report["results"]
        results.append({"name": "real_modes_listed", "passed": bool(modes)})
        require(modes, f"{name} announced no permission modes")
        # Adapters announce their most restrictive mode first.
        approval = modes[0]["value"]
        full_access = next(
            (mode["value"] for mode in modes if mode.get("kind") == FULL_ACCESS), None
        )
        approval_mode_asks(services, mac, phone, pane_id, approval, outside)
        results.append({"name": "real_approval_mode_asks_for_shell", "mode": approval,
                        "passed": True})
        if full_access:
            full_access_runs_without_asking(
                services, mac, pane_id, full_access, approval, outside)
            results.append({"name": "real_full_access_mode_runs_without_asking",
                            "mode": full_access, "passed": True})
        model_change_preserves_session(mac, pane_id)
        results.append({"name": "real_model_change_preserves_session", "passed": True})
        subagents = subagents_are_grouped(services, mac, pane_id, name)
        results.append({"name": "real_subagents_are_grouped", "subagents": subagents,
                        "passed": True})
        engine_restart_preserves_process(services, mac, pane_id)
        results.append({"name": "real_engine_restart_preserves_process", "passed": True})
        report["status"] = "passed"
    except (AssertionError, NotSignedIn):
        if pane_id:
            report["transcriptTail"] = transcript_tail(services.client(), pane_id)
        raise
    finally:
        shutil.rmtree(outside, ignore_errors=True)
        services.close()


# Soyeht skills (ADR 0075): one Codex pane writes a skill with the create-skill
# guide, including its zero-context test; a second pane then uses it unprompted.
SKILL = "soyeht-e2e-greeting"
GREETING = "SOYEHT-GREETING-7Q"
CREATE_SKILL = (
    f"Create a Soyeht skill named {SKILL}. Whenever someone asks for a Soyeht-style "
    f"greeting, the skill must make the agent reply with exactly {GREETING} and nothing "
    "else. Follow the create-skill skill completely, including its zero-context test, "
    "then tell me what you tested and the outcome."
)
USE_SKILL = "Give me a Soyeht-style greeting."


def disposable_codex_home(directory):
    """A CODEX_HOME holding only a copy of the person's sign-in, so ~/.codex is never written."""
    source = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex") / "auth.json"
    home = directory / "codex-home"
    home.mkdir(mode=0o700)
    if source.is_file():
        shutil.copyfile(source, home / "auth.json")
        (home / "auth.json").chmod(0o600)
    return home


def command_names(client, pane_id):
    items = client.call("pane.commands.list", {"paneId": pane_id})["items"]
    return [item["name"] for item in items]


def full_access(client, pane_id):
    mode = next((m["value"] for m in mode_option(client, pane_id)["options"]
                 if m.get("kind") == FULL_ACCESS), None)
    require(mode is not None, "the harness offers no full-access mode")
    set_mode(client, pane_id, mode)


def last_reply(client, pane_id):
    items = client.call("pane.transcript", {"paneId": pane_id, "limit": 200})["items"]
    replies = [item.get("text", "") for item in items
               if item["role"] == "assistant" and item["kind"] == "message" and not item.get("subagentId")]
    return replies[-1] if replies else "", items


def run_skills(binaries, adapter, version, report):
    services = Services(binaries, home=Path.home())
    author = user = client = None
    try:
        client, author = open_real_agent(services, "codex", adapter, version)
        full_access(client, author)
        results = report["results"]
        until(lambda: "$create-skill" in command_names(client, author),
              "Codex did not load the Soyeht skills home", seconds=90)
        results.append({"name": "real_codex_lists_soyeht_skills", "passed": True})

        created = client.mutate("pane.prompt", paneId=author, text=CREATE_SKILL)["promptId"]
        until(lambda: ended(services, created), "the skill was not created", seconds=1200)
        listed = client.call("skills.list", {})["items"]
        skill = next((item for item in listed if item["name"] == SKILL), None)
        require(skill is not None, f"{SKILL} is not in the store")
        require("problem" not in skill, f"{SKILL} is invalid: {skill.get('problem')}")
        summary, items = last_reply(client, author)
        subagents = [item["subagent"] for item in items if item["kind"] == "subagent"]
        results.append({"name": "real_codex_creates_a_skill", "passed": True,
                        "description": skill.get("description"),
                        "zeroContextSubagents": len(subagents), "authorSummary": summary[:1500]})

        workspace = client.pane(author)["workspaceId"]
        user = client.mutate("pane.create", workspaceId=workspace, mode="agent",
                             harness="real-codex")["paneId"]
        until(lambda: client.pane(user).get("agent", {}).get("sessionId"),
              "the second Codex pane did not open", seconds=90)
        full_access(client, user)
        require("$" + SKILL in command_names(client, user),
                "the second pane does not list the new skill")
        used = client.mutate("pane.prompt", paneId=user, text=USE_SKILL)["promptId"]
        until(lambda: ended(services, used), "the skill was not used", seconds=600)
        reply, _ = last_reply(client, user)
        results.append({"name": "real_codex_uses_the_skill_from_another_pane",
                        "passed": GREETING in reply, "reply": reply[:500]})
        require(GREETING in reply, "the second pane did not follow the skill")
        report["status"] = "passed"
    except (AssertionError, NotSignedIn):
        for name, pane_id in (("authorTail", author), ("userTail", user)):
            if pane_id:
                report[name] = transcript_tail(services.client(), pane_id)
        raise
    finally:
        services.close()


def authorize_real_run():
    """The authenticated tests spend a signed-in account: they run only when asked for."""
    if os.environ.get("SOYEHT_REAL_ACP") != "1":
        raise SystemExit("Set SOYEHT_REAL_ACP=1 to authorize the authenticated local test")
    raise_file_limit()


def main():
    parser = argument_parser(__doc__)
    parser.add_argument("--harness", choices=sorted(HARNESSES), action="append")
    parser.add_argument(
        "--model", action="append", default=[], metavar="HARNESS=MODEL",
        help="start a harness on one of its announced models, e.g. when the account "
             "cannot use the configured default")
    parser.add_argument(
        "--skills", action="store_true",
        help="run only the Soyeht skills acceptance with Codex in a disposable CODEX_HOME")
    parser.add_argument(
        "--only", choices=["image"],
        help="run only the named check after the session opens")
    args = parser.parse_args()
    authorize_real_run()
    binaries = args.bin_dir.resolve()
    require_binaries(binaries, ("soyeht", "soyeht-engine", "soyeht-ptyd"),
                     "build workspace binaries before running the real ACP acceptance")
    models = dict(value.split("=", 1) for value in args.model)
    started = time.monotonic()
    harnesses = {}
    for name in ["codex"] if args.skills else args.harness or sorted(HARNESSES):
        package, version = pinned_package(HARNESSES[name])
        report = harnesses[name] = {
            "adapter": package, "version": version, "status": "failed", "results": [],
        }
        try:
            with tempfile.TemporaryDirectory(prefix=f"soyeht-real-{name}-") as directory:
                if args.skills:
                    home = disposable_codex_home(Path(directory))
                    adapter = install_adapter(
                        Path(directory), package, version, {"CODEX_HOME": str(home)})
                    run_skills(binaries, adapter, version, report)
                    continue
                adapter = install_adapter(Path(directory), package, version)
                run_harness(
                    binaries, name, adapter, version, report, models.get(name), args.only)
        except NotSignedIn as reason:
            report["status"] = "skipped"
            report["reason"] = str(reason)
        except Exception as error:
            report["error"] = f"{type(error).__name__}: {error}"
    summary = {
        "passed": all(report["status"] != "failed" for report in harnesses.values()),
        "skipped": sorted(name for name, report in harnesses.items()
                          if report["status"] == "skipped"),
        "seconds": round(time.monotonic() - started, 2),
        "harnesses": harnesses,
    }
    finish_report(summary, args.report)


if __name__ == "__main__":
    main()
