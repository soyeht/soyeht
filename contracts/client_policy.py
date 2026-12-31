"""Renders the `x-clientPolicy` section of protocol.json into the clients' shared rules.

The timeouts and the reconnect wait, the page sizes, the terminal input chunk, the terminal
history length (every client's terminal keeps it), the web read's settle poll and the share of a
command's time it may spend, the usage and
context bands, the provider names, the texts two clients both store, the inline image types, what
a pane state means (whether a turn runs, the color of its dot) and the rule that tells a model,
effort or permission selector apart are defined once there. The Rust
protocol crate, the Swift protocol package and the TypeScript reader each get a generated form;
no client keeps a copy of a number or a name.
"""

import json
import re
import subprocess

RUST_OUTPUT = "engine/soyeht-protocol/src/client_policy.rs"
SWIFT_OUTPUT = "contracts/swift/Sources/SoyehtProtocol/ClientPolicy.swift"
TS_OUTPUT = "contracts/typescript/src/clientPolicy.ts"

# The section's entries that are rules rather than numbers.
PROVIDER_NAMES = "usageProviderNames"
# Which usage provider's meter reads a harness: the provider, and the text its harness id holds.
PROVIDER_HARNESSES = "usageHarnesses"
CONFIG_ROLES = "configRoles"
# The roles a configuration selector can have, and the Rust method, Rust category constant and
# Swift property of each.
ROLES = {
    "model": ("is_model", "MODEL_CATEGORY", "isModel"),
    "effort": ("is_effort", "EFFORT_CATEGORY", "isEffort"),
    "permission": ("is_permission_mode", "PERMISSION_MODE_CATEGORY", "isPermissionMode"),
}
ROLE_FIELDS = {"category", "legacyId"}
# The names of these groups' entries are already complete: no group prefix.
UNPREFIXED_GROUPS = ("timeouts", "texts")
# The group of caps, the counts the clients stop at: messages read for a queue, links found in
# one text, pages of a model catalogue, tool calls the header ticker lists after the current one.
CAPS = "caps"
# The group of web read timings: how long the walk waits for a scroll to stop moving, and the
# share of a command's time a read may spend.
WEB_READ = "webRead"
# The group of page sizes: each is a request `limit`, which the wire types as an unsigned 32-bit.
PAGE_SIZES = "pageSize"
# The group of client names: what each client sends as `client` in `hello`, a release build's name
# and the `-dev` one of a debug build, so the engine's log tells a person's app from a developer's.
CLIENT_NAMES = "clientName"
# A page size that is the protocol's own maximum for the request, not a number of the clients.
AT_MAXIMUM = "maximum"
# The request whose `limit` each page size bounds.
PAGE_REQUESTS = {
    "queue": "PaneQueueListParams",
    "harnesses": "HarnessListParams",
    "models": "ModelListParams",
    "transcript": "PaneTranscriptParams",
    "tasks": "TaskListParams",
    "writingSection": "WritingSectionListParams",
}
# The harnesses whose question dialogs the engine reports (contract 28, section 7): a client types a
# message into a terminal pane from its conversation only for one of these.
DIALOG_HARNESSES = "renderedDialogHarnesses"
INLINE_IMAGE_TYPES = "inlineImageTypes"
EDITOR_PAIRS = "editorPairs"
HIGHLIGHT_ROLES = "highlightRoles"
# The palette roles a syntax highlight can take, which each client resolves.
SYNTAX_ROLES = ("accent", "syntaxType", "warning", "muted", "success", "ink")
PANE_STATES = "paneStates"
STATE_FIELDS = {"turnRunning", "dot"}
# What a pane state's dot is colored from: a role of the palette, which each client resolves.
DOT_ROLES = ("success", "accent", "warning", "muted", "secondary")
# The keys of the window's pane actions: the same on every client, with Command and Shift on the
# Mac and Control and Shift elsewhere (ADR 0183). Each names a `key` (what the key is called with
# no modifier held: one character, or an arrow), the `label` a menu shows, and, for a key Shift
# changes, the character `typed` (what a Mac menu item is told, which matches on that).
PANE_SHORTCUTS = "paneShortcuts"
SHORTCUT_ACTIONS = (
    "splitRight",
    "splitDown",
    "focusLeft",
    "focusRight",
    "focusUp",
    "focusDown",
    "nextPane",
    "previousPane",
    "newPane",
    "closePane",
    "zoomPane",
    "nextWorkspace",
    "previousWorkspace",
)
SHORTCUT_NAMED_KEYS = ("left", "right", "up", "down", "pageup", "pagedown")
SCALAR_GROUPS = (
    "timeouts",
    WEB_READ,
    "terminal",
    "renderedInput",
    CAPS,
    PAGE_SIZES,
    "texts",
    CLIENT_NAMES,
    "usageBand",
    "contextBand",
    "usageRing",
    "usageWindow",
    "windowMarks",
    "savedMachines",
    "crashReports",
    "responseAttachments",
    "packageFetch",
    "editor",
    "writing",
    "voice",
    "avatar",
    "watch",
    "remote",
    "race",
    "permission",
    "move",
)


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def variant(value):
    return value[:1].upper() + value[1:]


def pascal(value):
    return "".join(part[:1].upper() + part[1:] for part in value.split("_"))


def literal(text):
    """`text` as a Rust or Swift string literal: a control character is `\\u{001b}` in both."""
    return re.sub(r"(?<!\\)\\u([0-9a-f]{4})", r"\\u{\1}", json.dumps(text, ensure_ascii=False))


def resolved(policy, schema):
    """The policy with every page size that says `maximum` replaced by the request's maximum."""
    sizes = {
        key: (
            schema["$defs"][PAGE_REQUESTS[key]]["properties"]["limit"]["maximum"]
            if value == AT_MAXIMUM
            else value
        )
        for key, value in policy[PAGE_SIZES].items()
    }
    return {**policy, PAGE_SIZES: sizes}


def validate(policy, schema):
    expected = {
        *SCALAR_GROUPS,
        PROVIDER_NAMES,
        PROVIDER_HARNESSES,
        CONFIG_ROLES,
        DIALOG_HARNESSES,
        INLINE_IMAGE_TYPES,
        EDITOR_PAIRS,
        HIGHLIGHT_ROLES,
        PANE_STATES,
        PANE_SHORTCUTS,
    }
    if set(policy) != expected:
        raise ValueError(f"x-clientPolicy needs exactly {sorted(expected)}")
    for group in SCALAR_GROUPS:
        for key, value in policy[group].items():
            if isinstance(value, bool) or not isinstance(value, int | float | str):
                raise ValueError(f"x-clientPolicy.{group}.{key} must be a number or a string")
    for key, value in policy[CAPS].items():
        if type(value) is not int or value <= 0:
            raise ValueError(f"x-clientPolicy.{CAPS}.{key} must be a positive whole number")
    for key, value in policy["texts"].items():
        if not isinstance(value, str) or not value:
            raise ValueError(f"x-clientPolicy.texts.{key} must be a non-empty string")
    names = policy[CLIENT_NAMES]
    clients = {"mac", "iphone", "desktop", "android"}
    if set(names) != clients | {client + "Dev" for client in clients}:
        raise ValueError("clientName names each client and its debug build")
    for key, name in names.items():
        if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9._-]{1,32}", name):
            raise ValueError(f"clientName.{key} must match [A-Za-z0-9._-]{{1,32}}")
    for client in clients:
        if names[client + "Dev"] != names[client] + "-dev":
            raise ValueError(f"clientName.{client}Dev must be the release name and -dev")
    if len(set(names.values())) != len(names):
        raise ValueError("clientName values must be unique")
    if set(policy[PAGE_SIZES]) != set(PAGE_REQUESTS):
        raise ValueError(f"pageSize needs exactly {sorted(PAGE_REQUESTS)}")
    for key, value in policy[PAGE_SIZES].items():
        limit = schema["$defs"][PAGE_REQUESTS[key]]["properties"]["limit"]
        if value != AT_MAXIMUM and (
            type(value) is not int or not limit["minimum"] <= value <= limit["maximum"]
        ):
            raise ValueError(f"pageSize.{key} must be {AT_MAXIMUM} or within the request's limit")
    harnesses = policy[DIALOG_HARNESSES]
    if len(set(harnesses)) != len(harnesses) or not all(
        re.fullmatch(r"registry\.[a-z0-9-]+", harness) for harness in harnesses
    ):
        raise ValueError(f"{DIALOG_HARNESSES} must list distinct registry ids")
    types = policy[INLINE_IMAGE_TYPES]
    if not types or len(set(types)) != len(types) or not all(
        re.fullmatch(r"image/[a-z0-9.+-]+", kind) for kind in types
    ):
        raise ValueError("inlineImageTypes must list distinct image/* media types")
    pairs = policy[EDITOR_PAIRS]
    if not pairs or any(len(k) != 1 or len(v) != 1 for k, v in pairs.items()):
        raise ValueError("editorPairs maps one opening character to one closing character")
    if list(policy[HIGHLIGHT_ROLES]) != schema["$defs"]["HighlightKind"]["enum"]:
        raise ValueError("highlightRoles must name every HighlightKind, in order")
    if not set(policy[HIGHLIGHT_ROLES].values()) <= set(SYNTAX_ROLES):
        raise ValueError(f"highlightRoles take roles of {SYNTAX_ROLES}")
    states = schema["$defs"]["PaneState"]["enum"]
    if list(policy[PANE_STATES]) != states:
        raise ValueError("paneStates must name every PaneState, in order")
    for state, rule in policy[PANE_STATES].items():
        if set(rule) != STATE_FIELDS or type(rule["turnRunning"]) is not bool:
            raise ValueError(f"paneStates.{state} takes exactly {sorted(STATE_FIELDS)}")
        if rule["dot"] not in DOT_ROLES:
            raise ValueError(f"paneStates.{state}.dot must be one of {DOT_ROLES}")
    for key, value in policy["timeouts"].items():
        if not key.endswith("Ms") or not isinstance(value, int) or value <= 0:
            raise ValueError(f"x-clientPolicy.timeouts.{key} must be positive whole milliseconds")
    for key, value in policy["remote"].items():
        # What `ssh` takes as whole seconds and counts is whole and positive; the rest is text.
        whole = key.endswith(("Seconds", "Misses"))
        bad = (type(value) is not int or value <= 0) if whole else (not isinstance(value, str) or not value)
        if bad:
            raise ValueError(f"x-clientPolicy.remote.{key} must be a positive whole number or a text")
    share = policy[WEB_READ]["deadlineShare"]
    if isinstance(share, bool) or not isinstance(share, int | float) or not 0 < share <= 1:
        raise ValueError("x-clientPolicy.webRead.deadlineShare must be a share above 0 and at most 1")
    providers = schema["$defs"]["UsageProvider"]["enum"]
    if list(policy[PROVIDER_NAMES]) != providers:
        raise ValueError("usageProviderNames must name every UsageProvider, in order")
    for provider, fragment in policy[PROVIDER_HARNESSES].items():
        if provider not in providers:
            raise ValueError(f"usageHarnesses.{provider} is not a UsageProvider")
        if not isinstance(fragment, str) or fragment != fragment.lower() or not fragment.strip():
            raise ValueError(f"usageHarnesses.{provider} must be lower-case, non-empty text")
    if set(policy[CONFIG_ROLES]) != set(ROLES):
        raise ValueError(f"configRoles must be exactly {sorted(ROLES)}")
    for role, rule in policy[CONFIG_ROLES].items():
        if "category" not in rule or set(rule) - ROLE_FIELDS:
            raise ValueError(f"configRoles.{role} takes {sorted(ROLE_FIELDS)}, category required")
    validate_voice_lists(policy)
    validate_pane_shortcuts(policy[PANE_SHORTCUTS])


def validate_pane_shortcuts(shortcuts):
    """Every action has one key, nobody shares a key, and a key is a character or an arrow."""
    if list(shortcuts) != list(SHORTCUT_ACTIONS):
        raise ValueError(f"paneShortcuts must name exactly {list(SHORTCUT_ACTIONS)}, in order")
    for action, rule in shortcuts.items():
        if not set(rule) <= {"key", "typed", "label"} or not {"key", "label"} <= set(rule):
            raise ValueError(f"paneShortcuts.{action} takes key, label and optionally typed")
        key = rule["key"]
        if not isinstance(key, str) or not (len(key) == 1 or key in SHORTCUT_NAMED_KEYS):
            raise ValueError(f"paneShortcuts.{action}.key is one character or a named key")
        if key != key.lower():
            raise ValueError(f"paneShortcuts.{action}.key is spelled in lower case")
        typed = rule.get("typed")
        if typed is not None and (not isinstance(typed, str) or len(typed) != 1 or typed == key):
            raise ValueError(f"paneShortcuts.{action}.typed is the one character Shift makes")
        if not isinstance(rule["label"], str) or not rule["label"].strip():
            raise ValueError(f"paneShortcuts.{action}.label must be text")
    keys = [rule["key"] for rule in shortcuts.values()]
    if len(set(keys)) != len(keys):
        raise ValueError("paneShortcuts: two actions share a key")


# The `voice` entries that are lists of entries separated by `|`, and which of them are ranges of
# code points ("1F000-1FAFF", or one code point).
VOICE_LISTS = (
    "continuers",
    "scriptsWithoutBlanks",
    "sentenceAbbreviations",
    "pictographs",
    "addressPrefixes",
)
VOICE_RANGE_LISTS = ("scriptsWithoutBlanks", "pictographs")
CODE_POINT_RANGE = re.compile(r"[0-9A-F]{4,6}(-[0-9A-F]{4,6})?")


def validate_voice_lists(policy):
    """A list of the `voice` group has no empty entry and none with blanks around it."""
    for key in VOICE_LISTS:
        entries = policy["voice"][key].split("|")
        for entry in entries:
            if not entry or entry != entry.strip():
                raise ValueError(f"x-clientPolicy.voice.{key} has an empty or padded entry")
        if len(set(entries)) != len(entries):
            raise ValueError(f"x-clientPolicy.voice.{key} lists an entry twice")
        if key in VOICE_RANGE_LISTS and not all(map(CODE_POINT_RANGE.fullmatch, entries)):
            raise ValueError(f"x-clientPolicy.voice.{key} takes code points or ranges of them")


def constants(policy):
    """The scalar entries as (group+key camelCase, value), in file order."""
    found = []
    for group in SCALAR_GROUPS:
        for key, value in policy[group].items():
            found.append((key if group in UNPREFIXED_GROUPS else group + variant(key), value))
    return found


def rust_constant(name, value):
    if isinstance(value, str):
        return f"pub const {snake(name).upper()}: &str = {literal(value)};"
    if isinstance(value, float):
        return f"pub const {snake(name).upper()}: f64 = {value!r};"
    kind = (
        "usize"
        if name.endswith(("Bytes", "ScrollbackLines")) or name.startswith(CAPS)
        else "u32"
        if name.startswith((PAGE_SIZES, "editor"))
        else "u64"
    )
    return f"pub const {snake(name).upper()}: {kind} = {value};"


def role_rule_rust(role, rule):
    condition = f"self.category.as_deref().unwrap_or(&self.id) == {ROLES[role][1]}"
    if "legacyId" in rule:
        condition += f" || self.id == {json.dumps(rule['legacyId'])}"
    return condition


def render_rust(policy, header):
    lines = [header, "use crate::{ConfigOption, HighlightKind, PaneState, UsageProvider};", ""]
    lines += [rust_constant(name, value) for name, value in constants(policy)]
    types = policy[INLINE_IMAGE_TYPES]
    harnesses = ", ".join(map(json.dumps, policy[DIALOG_HARNESSES]))
    lines += [
        "/// The harnesses whose question dialogs the engine reports (contract 28, section 7).",
        f"pub const RENDERED_DIALOG_HARNESSES: &[&str] = &[{harnesses}];",
        "/// Image types that claude-agent-acp and codex-acp forward as model input and that both",
        "/// providers accept; any other image is linked.",
        f"pub const INLINE_IMAGE_TYPES: &[&str] = &[{', '.join(map(json.dumps, types))}];",
    ]
    lines += [
        f"pub const {category}: &str = {json.dumps(policy[CONFIG_ROLES][role]['category'])};"
        for role, (_, category, _) in ROLES.items()
    ]
    arms = "\n".join(
        f"            Self::{variant(provider)} => {json.dumps(name)},"
        for provider, name in policy[PROVIDER_NAMES].items()
    )
    lines += render_pane_states_rust(policy[PANE_STATES])
    lines += render_pane_shortcuts_rust(policy[PANE_SHORTCUTS])
    lines += render_editor_rust(policy)
    harness_rules_rust = "\n".join(
        f"            ({json.dumps(fragment)}, Self::{variant(provider)}),"
        for provider, fragment in policy[PROVIDER_HARNESSES].items()
    )
    lines += [
        "",
        "impl UsageProvider {",
        "    /// The name the clients show for the provider.",
        "    pub fn display_name(&self) -> &'static str {",
        "        match self {",
        arms,
        "        }",
        "    }",
        "",
        "    /// The provider whose meter reads a harness: the first rule of `usageHarnesses` whose text the",
        "    /// harness id holds, whatever the case.",
        "    pub fn for_harness(harness_id: &str) -> Option<Self> {",
        "        let id = harness_id.to_lowercase();",
        "        [",
        harness_rules_rust,
        "        ]",
        "        .into_iter()",
        "        .find(|(fragment, _)| id.contains(fragment))",
        "        .map(|(_, provider)| provider)",
        "    }",
        "}",
        "",
        "impl ConfigOption {",
        "    // A selector has a role when its category (its id when it has none) names it.",
        "",
    ]
    for role, (method, _, _) in ROLES.items():
        lines += [
            f"    /// Whether this option is the agent's {role} selector.",
            f"    pub fn {method}(&self) -> bool {{",
            f"        {role_rule_rust(role, policy[CONFIG_ROLES][role])}",
            "    }",
            "",
        ]
    lines.pop()
    lines.append("}")
    source = "\n".join(lines) + "\n"
    return subprocess.run(
        ["rustfmt", "--edition", "2024"], input=source, text=True, capture_output=True, check=True
    ).stdout


def render_editor_rust(policy):
    pairs = policy[EDITOR_PAIRS]
    arms = ",\n".join(f"        {json.dumps(k)} => Some({json.dumps(v)})" for k, v in pairs.items())
    closers = " | ".join(json.dumps(v) for v in dict.fromkeys(pairs.values()))
    roles = ", ".join(pascal(role) for role in SYNTAX_ROLES)
    kinds = "\n".join(
        f"            Self::{pascal(kind)} => HighlightRole::{pascal(role)},"
        for kind, role in policy[HIGHLIGHT_ROLES].items()
    )
    return [
        "",
        "/// The character an editor types after `opening` to close the pair, when it closes one",
        "/// (brackets and quotes).",
        "pub fn editor_closing(opening: &str) -> Option<&'static str> {",
        "    match opening {",
        arms + ",",
        "        _ => None,",
        "    }",
        "}",
        "",
        "/// Whether `typed` is a character that closes a pair (a closing bracket or a quote), so",
        "/// typing it over the same character already there steps over it.",
        "pub fn editor_closes_pair(typed: &str) -> bool {",
        f"    matches!(typed, {closers})",
        "}",
        "",
        "/// The palette role a syntax highlight is colored from; each client resolves the role.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        f"pub enum HighlightRole {{ {roles} }}",
        "",
        "impl HighlightKind {",
        "    /// The role of the highlight's color.",
        "    pub fn role(&self) -> HighlightRole {",
        "        match self {",
        kinds,
        "        }",
        "    }",
        "}",
    ]


def render_pane_shortcuts_rust(shortcuts):
    names = {action: pascal(snake(action)) for action in shortcuts}

    def arms(field):
        return [
            f"            Self::{names[action]} => {json.dumps(field(rule))},"
            for action, rule in shortcuts.items()
        ]

    return [
        "",
        "/// A pane action with a keyboard shortcut, the same on every client: Command and Shift on the",
        "/// Mac, Control and Shift elsewhere.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        f"pub enum PaneShortcut {{ {', '.join(names.values())} }}",
        "",
        "impl PaneShortcut {",
        "    /// Every shortcut, in the order a menu lists them.",
        f"    pub const ALL: [Self; {len(shortcuts)}] = [{', '.join('Self::' + n for n in names.values())}];",
        "",
        "    /// The key with no modifier held: one character, or `left`, `right`, `up` or `down`.",
        "    pub fn key(&self) -> &'static str {",
        "        match self {",
        *arms(lambda rule: rule["key"]),
        "        }",
        "    }",
        "",
        "    /// The character the key types with Shift held (the key itself when Shift changes nothing).",
        "    pub fn typed(&self) -> &'static str {",
        "        match self {",
        *arms(lambda rule: rule.get("typed", rule["key"])),
        "        }",
        "    }",
        "",
        "    /// The key as a menu names it: `|`, `-`, `Left`, `N`.",
        "    pub fn label(&self) -> &'static str {",
        "        match self {",
        *arms(lambda rule: rule["label"]),
        "        }",
        "    }",
        "}",
    ]


def render_pane_states_rust(states):
    roles = ", ".join(pascal(role) for role in DOT_ROLES)
    def arms(render):
        return [f"            Self::{pascal(state)} => {render(rule)}," for state, rule in states.items()]

    running = " | ".join(f"Self::{pascal(state)}" for state, rule in states.items() if rule["turnRunning"])
    return [
        "",
        "/// The palette role a pane state's dot is colored from; each client resolves the role.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        f"pub enum StateDot {{ {roles} }}",
        "",
        "impl PaneState {",
        "    /// The wire spelling of the state (`waiting_for_you`).",
        "    pub fn as_str(&self) -> &'static str {",
        "        match self {",
        *[f"            Self::{pascal(state)} => {json.dumps(state)}," for state in states],
        "        }",
        "    }",
        "",
        "    /// Whether an agent in this state is in the middle of a turn: it can be stopped, what",
        "    /// is typed is queued, and the header counts the time.",
        "    pub fn is_turn_running(&self) -> bool {",
        f"        matches!(self, {running})",
        "    }",
        "",
        "    /// The role of the state's dot.",
        "    pub fn dot(&self) -> StateDot {",
        "        match self {",
        *arms(lambda rule: f"StateDot::{pascal(rule['dot'])}"),
        "        }",
        "    }",
        "}",
    ]


def swift_constant(name, value):
    if isinstance(value, str):
        return f"    public static let {name} = {literal(value)}"
    if isinstance(value, float):
        return f"    public static let {name}: Double = {value!r}"
    if name.startswith(PAGE_SIZES):
        return f"    public static let {name}: UInt32 = {value}"
    line = f"    public static let {name} = {value}"
    if name.endswith("Ms"):
        line += (
            f"\n    public static let {name.removesuffix('Ms')}Seconds: Double = "
            f"{float(value) / 1000!r}"
        )
    return line


def render_pane_states_swift(states):
    cases = ", ".join(DOT_ROLES)
    running = ", ".join(f".{state}" for state, rule in states.items() if rule["turnRunning"])
    dots = "\n".join(f"        case .{state}: .{rule['dot']}" for state, rule in states.items())
    return (
        "/// The palette role a pane state's dot is colored from; each client resolves the role.\n"
        "public enum StateDot: String, Sendable, CaseIterable {\n"
        f"    case {cases}\n"
        "}\n\n"
        "extension PaneState {\n"
        "    /// Whether an agent in this state is in the middle of a turn: it can be stopped, what\n"
        "    /// is typed is queued, and the header counts the time.\n"
        "    public var isTurnRunning: Bool {\n"
        "        switch self {\n"
        f"        case {running}: true\n"
        "        default: false\n"
        "        }\n"
        "    }\n\n"
        "    /// The role of the state's dot.\n"
        "    public var dot: StateDot {\n"
        "        switch self {\n"
        f"{dots}\n"
        "        }\n"
        "    }\n"
        "}"
    )


def render_pane_shortcuts_swift(shortcuts):
    cases = ", ".join(shortcuts)

    def property(name, doc, field):
        arms = "\n".join(
            f"        case .{action}: {json.dumps(field(rule))}" for action, rule in shortcuts.items()
        )
        return (
            f"    /// {doc}\n"
            f"    public var {name}: String {{\n"
            "        switch self {\n"
            f"{arms}\n"
            "        }\n"
            "    }"
        )

    properties = "\n\n".join(
        [
            property(
                "key",
                "The key with no modifier held: one character, or `left`, `right`, `up` or `down`.",
                lambda rule: rule["key"],
            ),
            property(
                "typed",
                "The character the key types with Shift held (the key itself when Shift changes nothing).",
                lambda rule: rule.get("typed", rule["key"]),
            ),
            property("label", "The key as a menu names it: `|`, `-`, `Left`, `N`.", lambda r: r["label"]),
        ]
    )
    return (
        "/// A pane action with a keyboard shortcut, the same on every client: Command and Shift on the\n"
        "/// Mac, Control and Shift elsewhere.\n"
        "public enum PaneShortcut: String, Sendable, CaseIterable {\n"
        f"    case {cases}\n\n"
        f"{properties}\n"
        "}"
    )


def render_editor_swift(policy):
    pairs = "\n".join(
        f"        case {json.dumps(k)}: {json.dumps(v)}" for k, v in policy[EDITOR_PAIRS].items()
    )
    closers = ", ".join(json.dumps(v) for v in dict.fromkeys(policy[EDITOR_PAIRS].values()))
    roles = ", ".join(SYNTAX_ROLES)
    kinds = "\n".join(
        f"        case .{kind}: .{role}" for kind, role in policy[HIGHLIGHT_ROLES].items()
    )
    return (
        "extension ClientPolicy {\n"
        "    /// The character an editor types after `opening` to close the pair, when it closes one\n"
        "    /// (brackets and quotes).\n"
        "    public static func editorClosing(_ opening: String) -> String? {\n"
        "        switch opening {\n"
        f"{pairs}\n"
        "        default: nil\n"
        "        }\n"
        "    }\n\n"
        "    /// Whether `typed` is a character that closes a pair (a closing bracket or a quote), so\n"
        "    /// typing it over the same character already there steps over it.\n"
        "    public static func editorClosesPair(_ typed: String) -> Bool {\n"
        "        switch typed {\n"
        f"        case {closers}: true\n"
        "        default: false\n"
        "        }\n"
        "    }\n"
        "}\n\n"
        "/// The palette role a syntax highlight is colored from; each client resolves the role.\n"
        "public enum HighlightRole: String, Sendable, CaseIterable {\n"
        f"    case {roles}\n"
        "}\n\n"
        "extension HighlightKind {\n"
        "    /// The role of the highlight's color.\n"
        "    public var role: HighlightRole {\n"
        "        switch self {\n"
        f"{kinds}\n"
        "        }\n"
        "    }\n"
        "}"
    )


def role_rule_swift(rule):
    condition = f"(category ?? id) == {json.dumps(rule['category'])}"
    if "legacyId" in rule:
        condition += f" || id == {json.dumps(rule['legacyId'])}"
    return condition


def render_swift(policy, header):
    constant_lines = "\n".join(swift_constant(name, value) for name, value in constants(policy))
    arms = "\n".join(
        f"            case .{provider}: {json.dumps(name)}"
        for provider, name in policy[PROVIDER_NAMES].items()
    )
    harness_rules_swift = "\n".join(
        f"            ({json.dumps(fragment)}, .{provider}),"
        for provider, fragment in policy[PROVIDER_HARNESSES].items()
    )
    roles = "\n\n".join(
        f"    /// Whether this option is the agent's {role} selector.\n"
        f"    public var {ROLES[role][2]}: Bool {{ {role_rule_swift(policy[CONFIG_ROLES][role])} }}"
        for role in ROLES
    )
    harnesses = ", ".join(map(json.dumps, policy[DIALOG_HARNESSES]))
    types = ", ".join(json.dumps(kind) for kind in policy[INLINE_IMAGE_TYPES])
    return (
        f"{header}"
        "\n"
        "/// The rules every client shares, from `x-clientPolicy` in `contracts/protocol.json`.\n"
        "public enum ClientPolicy {\n"
        f"{constant_lines}\n\n"
        "    /// The harnesses whose question dialogs the engine reports (contract 28, section 7).\n"
        f"    public static let renderedDialogHarnesses = [{harnesses}]\n"
        "    /// Image types that claude-agent-acp and codex-acp forward as model input and that both\n"
        "    /// providers accept; any other image is linked.\n"
        f"    public static let inlineImageTypes = [{types}]\n"
        "}\n\n"
        f"{render_pane_states_swift(policy[PANE_STATES])}\n\n"
        f"{render_pane_shortcuts_swift(policy[PANE_SHORTCUTS])}\n\n"
        f"{render_editor_swift(policy)}\n\n"
        "extension UsageProvider {\n"
        "    /// The name the clients show for the provider.\n"
        "    public var displayName: String {\n"
        "        switch self {\n"
        f"{arms}\n"
        "        }\n"
        "    }\n\n"
        "    /// The provider whose meter reads a harness: the first rule of `usageHarnesses` whose text the\n"
        "    /// harness id holds, whatever the case.\n"
        "    public init?(harnessId: String) {\n"
        "        let id = harnessId.lowercased()\n"
        "        let rules: [(String, UsageProvider)] = [\n"
        f"{harness_rules_swift}\n"
        "        ]\n"
        "        guard let rule = rules.first(where: { id.contains($0.0) }) else { return nil }\n"
        "        self = rule.1\n"
        "    }\n"
        "}\n\n"
        "extension ConfigOption {\n"
        "    // A selector has a role when its category (its id when it has none) names it.\n"
        f"{roles}\n"
        "}\n"
    )


def render_ts(policy, header):
    return header + "export const clientPolicy = " + json.dumps(policy, indent=2) + " as const;\n"


def render_client_policy(schema, header):
    """The generated files for protocol.json's `x-clientPolicy`, under the shared `header`."""
    policy = schema["x-clientPolicy"]
    validate(policy, schema)
    policy = resolved(policy, schema)
    return {
        RUST_OUTPUT: render_rust(policy, header),
        SWIFT_OUTPUT: render_swift(policy, header),
        TS_OUTPUT: render_ts(policy, header),
    }
