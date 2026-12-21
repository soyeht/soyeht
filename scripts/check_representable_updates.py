#!/usr/bin/env python3
"""Keep an observed write out of a representable's update, so the window can open.

SwiftUI calls `updateNSView` / `updateUIView` (and the `make` and controller forms) while it
updates the view tree. A write to a stored property of an `@Observable` class that SwiftUI has
read invalidates the view being updated, which updates again, writes again, and so for ever:
the main thread spins and the window never gets past "Reconnecting". It shipped once: the usage
hover's `register`, called from `updateNSView`, stored a view in a plain property of an
`@Observable` controller. Unit tests, the build and the editor measurement all passed.

The rule: a representable's update does not call a method that writes a tracked property of an
`@Observable` class, and does not write one itself. Bookkeeping that no view draws is
`@ObservationIgnored`; a write that has to be observed goes in a `Task` or a
`DispatchQueue.main.async` block, which run after the update.

The check is static. From each entry point of a representable (`makeNSView`, `updateNSView`,
`sizeThatFits`, `makeCoordinator` and the UIKit and controller forms) it follows what the code
runs at once: the helpers of the same type and its extensions, and a chain of properties whose
type is named (`let controller: Controller`, `@Environment(Controller.self) var c`,
`@State var c = C()`, `context.coordinator.controller`, `parent.controller`, `Type.shared`) into
the methods of the nested `Coordinator` or of any type of the sources. A closure counts only when
it runs at once (`withAnimation`, `forEach`...); a callback, a `Task` and a `DispatchQueue`
block do not. A `// update-write: reason` comment on the line or right above it keeps a write
that converges, one guarded by a comparison.

What it does not see: a write made through a protocol, a closure stored in a property or a
computed property's setter; a `@Published` value; a write in a view's `body`; a receiver whose
type is not spelled where the property is declared (an inferred `let c = make()`, a generic); a
method that a local variable or a parameter shadows by name; and every other cause of a launch
hang (a lock, a blocking call on the main thread, an engine that never answers). Nothing yet
starts the app to see its first window, so those are found by running it.
"""

from __future__ import annotations

import pathlib
import re
import sys
from dataclasses import dataclass, field

from check_mac_view_colors import code_only

SOURCE_ROOTS = ("apps/mac/Sources", "apps/ios/Sources", "apps/shared/Sources")
MARKER = re.compile(r"//.*\bupdate-write:")

ENTRY_POINTS = (
    "updateNSView",
    "updateUIView",
    "updateNSViewController",
    "updateUIViewController",
    "makeNSView",
    "makeUIView",
    "makeNSViewController",
    "makeUIViewController",
    "makeCoordinator",
    "sizeThatFits",
)

TYPE_DECLARATION = re.compile(r"\b(?:struct|class|enum|extension|actor)\s+(\w+(?:\.\w+)*)\b[^{;]*\{")
OBSERVABLE = re.compile(r"@Observable\b[^{;]*?\bclass\s+(\w+)\b")
FUNCTION = re.compile(r"\bfunc\s+(\w+)\s*(?:<[^>(]*>)?\s*\(")
PROPERTY = re.compile(r"\b(var|let)\s+(\w+)\b([^\n]*)")
COORDINATOR = re.compile(r"\bfunc\s+makeCoordinator\s*\(\s*\)\s*->\s*([A-Z]\w*(?:\.[A-Z]\w*)*)")
MUTATING_FUNCTION = re.compile(r"\bmutating\s+func\s+(\w+)")
ATTRIBUTE_LINE = re.compile(r"^\s*(?:@\w+(?:\([^)]*\))?\s*)+$")
ENVIRONMENT = re.compile(r"@Environment\(\s*([A-Z]\w*)\.self\s*\)")
# A chain of names: `controller`, `self.controller?.state`, `context\n  .coordinator.model`.
CHAIN = re.compile(r"(?<![\w.])[A-Za-z_]\w*(?:\s*[?!]?\s*\.\s*[A-Za-z_]\w*)*")
# The keywords a statement starts with when its `{` opens a block and not a closure.
BLOCK_KEYWORDS = frozenset(
    "if else guard for while switch do defer repeat catch case func init get set willSet didSet "
    "subscript".split()
)
# A line that ends this way continues on the next one; so does a line that starts this way.
CONTINUES = (",", "&&", "||", "(", "=", "?", ":")
CONTINUING = ("&&", "||", ",", "==", "!=", "?", ":", "+", "-", "*", "/", "<", ">")
# Calls whose closure runs before they return, so a write in it is a write in the update.
SYNC_CALLS = frozenset(
    "withAnimation withTransaction forEach map compactMap flatMap filter first contains reduce "
    "sorted min max allSatisfy sync".split()
)
MUTATING_STANDARD = frozenset(
    "append insert remove removeAll removeValue removeFirst removeLast removeSubrange popLast "
    "popFirst sort swapAt merge updateValue formUnion formIntersection subtract toggle reverse "
    "shuffle replaceSubrange reserveCapacity".split()
)
ASSIGNMENT = re.compile(r"\s*(?:\[[^\]\n]*\]\s*)*(?:=(?!=)|\+=|-=|\*=|/=|\?\?=|&=|\|=)")


@dataclass(frozen=True)
class Declaration:
    path: str
    name: str  # qualified: `Outer.Inner`
    offset: int  # of the body in the file's code
    body: str


@dataclass
class TypeInfo:
    """What a type, with its extensions, declares."""

    declarations: list[Declaration] = field(default_factory=list)


@dataclass(frozen=True)
class Method:
    path: str
    offset: int  # of the method's code in the file's code
    code: str


def matching(code: str, open_index: int, opening: str, closing: str) -> int:
    """The index that closes the bracket at `open_index`, or the end of the code."""
    depth = 0
    for index in range(open_index, len(code)):
        if code[index] == opening:
            depth += 1
        elif code[index] == closing:
            depth -= 1
            if depth == 0:
                return index
    return len(code)


def blank(text: str) -> str:
    return re.sub(r"[^\n]", " ", text)


def members_of(body: str) -> str:
    """The body with what is nested in braces blanked, so only member declarations remain."""
    out: list[str] = []
    depth = 0
    for char in body:
        if char == "}":
            depth -= 1
        out.append(char if depth <= 0 or char == "\n" else " ")
        if char == "{":
            depth += 1
    return "".join(out)


def declarations(path: str, code: str) -> list[Declaration]:
    """Every type declaration of a file, named through the types it is nested in."""
    spans = []
    for match in TYPE_DECLARATION.finditer(code):
        end = matching(code, match.end() - 1, "{", "}")
        spans.append((match.start(), match.end(), end, match.group(1)))
    found = []
    for start, body_start, end, name in spans:
        outer = [
            other
            for other in spans
            if other[0] < start and other[2] >= end and other[1] <= start
        ]
        qualified = ".".join([n for *_, n in sorted(outer)] + [name])
        found.append(Declaration(path, qualified, body_start, code[body_start:end]))
    return found


def is_closure(code: str, brace: int) -> bool:
    """Whether the `{` at `brace` opens a closure, and not an `if`, `guard`, `func`... block."""
    lines = code[:brace].split("\n")
    first = len(lines) - 1
    while first > 0 and (
        lines[first - 1].rstrip().endswith(CONTINUES) or lines[first].lstrip().startswith(CONTINUING)
    ):
        first -= 1
    words = lines[first].lstrip("} \t").split()
    return not words or words[0] not in BLOCK_KEYWORDS


def callee_before(code: str, brace: int) -> str:
    match = re.search(r"(\w+)\s*(?:\([^{}]*\))?\s*$", code[:brace])
    return match.group(1) if match else ""


def without_deferred_closures(body: str) -> str:
    """The body without closures that may run after the update: a callback, a `Task`..."""
    out = list(body)
    index = 0
    while index < len(body):
        if body[index] == "{" and is_closure(body, index):
            end = matching(body, index, "{", "}")
            if callee_before(body, index) not in SYNC_CALLS:
                out[index + 1 : end] = blank(body[index + 1 : end])
                index = end
        index += 1
    return "".join(out)


def methods_of(declaration: Declaration) -> dict[str, list[Method]]:
    """The methods declared in a type's body, with where their code starts in the file."""
    body = declaration.body
    methods: dict[str, list[Method]] = {}
    for match in FUNCTION.finditer(members_of(body)):
        close = matching(body, match.end() - 1, "(", ")")
        brace = body.find("{", close)
        if brace < 0 or ";" in body[close:brace]:
            continue
        end = matching(body, brace, "{", "}")
        methods.setdefault(match.group(1), []).append(
            Method(declaration.path, declaration.offset + brace + 1, body[brace + 1 : end])
        )
    return methods


def attributes_of(lines: list[str], number: int, before: str) -> str:
    """The attributes of the declaration at `lines[number]`: on its line and the lines above."""
    attributes = before
    above = number - 1
    while above >= 0 and ATTRIBUTE_LINE.match(lines[above]):
        attributes += lines[above]
        above -= 1
    return attributes


def tracked_properties(info: TypeInfo) -> set[str]:
    """The stored `var`s of an `@Observable` class: the ones SwiftUI observes."""
    names: set[str] = set()
    for declaration in info.declarations:
        lines = members_of(declaration.body).split("\n")
        for number, line in enumerate(lines):
            declared = PROPERTY.search(line)
            if declared is None or declared.group(1) != "var":
                continue
            attributes = attributes_of(lines, number, line[: declared.start()])
            if re.search(r"\b(?:static|class|lazy)\b|@ObservationIgnored", attributes):
                continue
            rest = declared.group(3)
            stored = rest.strip().startswith((":", "="))
            if stored and not re.match(r"\s*(?::\s*[^={]+?)?\s*\{", rest):
                names.add(declared.group(2))
    return names


def receivers(info: TypeInfo) -> dict[str, str]:
    """The properties of a type whose type is named: property -> type name."""
    named: dict[str, str] = {}
    for declaration in info.declarations:
        lines = members_of(declaration.body).split("\n")
        for number, line in enumerate(lines):
            declared = PROPERTY.search(line)
            if declared is None:
                continue
            rest = declared.group(3)
            kind = (
                re.match(r"\s*:\s*([A-Z]\w*)\b", rest)
                or re.match(r"\s*=\s*([A-Z]\w*)\s*[(.]", rest)
                or ENVIRONMENT.search(attributes_of(lines, number, line[: declared.start()]))
            )
            if kind:
                named[declared.group(2)] = kind.group(1)
    return named


def own(name: str) -> str:
    return rf"(?<![\w.])(?:self\.)?{re.escape(name)}"


def write_pattern(head: str, mutating: set[str]) -> re.Pattern[str]:
    """A write to the property that `head` matches: an assignment or a mutating call on it."""
    calls = "|".join(sorted(MUTATING_STANDARD | mutating))
    return re.compile(
        rf"{head}\b(?:\s*\[[^\]\n]*\])*(?:\??\.\w+)*?"
        rf"(?:{ASSIGNMENT.pattern}|\??\.(?:{calls})\s*\()"
    )


def calls_of(name: str) -> re.Pattern[str]:
    return re.compile(rf"{own(name)}\??\s*\(")


def hidden_ranges(code: str, name: str) -> list[tuple[int, int]]:
    """Where a local declaration hides the property `name`: its scope, as far as can be read.

    A name bound by `if let` or `while let` is hidden in the block that follows; any other local
    (`let`, `guard let`, `for`, `case`) is hidden to the end of the block it is declared in.
    """
    found = []
    pattern = rf"\b(?:let|var|case)\s+(?:\w+\s*,\s*)*{re.escape(name)}\b|\bfor\s+{re.escape(name)}\s+in\b"
    for match in re.finditer(pattern, code):
        line = code[code.rfind("\n", 0, match.start()) + 1 : match.start()]
        if re.search(r"\b(?:if|while)\b", line) and not re.search(r"\bguard\b", line):
            brace = code.find("{", match.end())
            if brace >= 0:
                found.append((match.start(), matching(code, brace, "{", "}")))
            continue
        depth, end = 0, len(code)
        for index in range(match.end(), len(code)):
            depth += (code[index] == "{") - (code[index] == "}")
            if depth < 0:
                end = index
                break
        found.append((match.start(), end))
    return found


def writes(code: str, prop: str, mutating: set[str]) -> bool:
    """Whether the method writes the property: `self.prop` always, a bare `prop` unless hidden."""
    name = re.escape(prop)
    if write_pattern(rf"(?<![\w.])self\.{name}", mutating).search(code):
        return True
    hidden = hidden_ranges(code, prop)
    return any(
        not any(start <= match.start() < end for start, end in hidden)
        for match in write_pattern(rf"(?<![\w.]){name}", mutating).finditer(code)
    )


def writers(info: TypeInfo, mutating: set[str]) -> dict[str, str]:
    """The methods of an observable class that write a tracked property: name -> what they write."""
    tracked = tracked_properties(info)
    methods = {
        name: [without_deferred_closures(version.code) for version in versions]
        for declaration in info.declarations
        for name, versions in methods_of(declaration).items()
    }
    found: dict[str, str] = {}
    for prop in tracked:
        for name, codes in methods.items():
            if any(writes(code, prop, mutating) for code in codes):
                found.setdefault(name, prop)
    changed = True
    while changed:
        changed = False
        for name, codes in methods.items():
            via = next(
                (
                    f"{found[callee]} through {callee}"
                    for callee in list(found)
                    for code in codes
                    if calls_of(callee).search(code)
                ),
                None,
            )
            if via and name not in found:
                found[name] = via
                changed = True
    return found


@dataclass
class Model:
    """The types of the sources: what each holds, which are observable, and what they write."""

    types: dict[str, TypeInfo]
    observable: set[str]
    mutating: set[str]
    writers: dict[str, dict[str, str]]
    tracked: dict[str, set[str]]
    methods: dict[str, dict[str, list[Method]]]
    held: dict[str, dict[str, str]]

    def lookup(self, name: str, inside: str) -> str | None:
        """The qualified type that `name` means in the type `inside`: nested first."""
        parts = inside.split(".")
        for size in range(len(parts), -1, -1):
            candidate = ".".join([*parts[:size], name])
            if candidate in self.types:
                return candidate
        return None

    def coordinator_of(self, rep: str) -> str | None:
        """The coordinator of a representable: what `makeCoordinator` returns, else `Coordinator`."""
        for declaration in self.types[rep].declarations:
            made = COORDINATOR.search(members_of(declaration.body))
            if made:
                return self.lookup(made.group(1), rep)
        return self.lookup("Coordinator", rep)

    def is_observable(self, qualified: str) -> bool:
        return qualified.split(".")[-1] in self.observable


def build_model(codes: dict[str, str]) -> Model:
    types: dict[str, TypeInfo] = {}
    observable: set[str] = set()
    mutating: set[str] = set()
    for path, code in codes.items():
        observable |= {match.group(1) for match in OBSERVABLE.finditer(code)}
        mutating |= {match.group(1) for match in MUTATING_FUNCTION.finditer(code)}
        for declaration in declarations(path, code):
            types.setdefault(declaration.name, TypeInfo()).declarations.append(declaration)
    model = Model(types, observable, mutating, {}, {}, {}, {})
    for name, info in types.items():
        model.held[name] = receivers(info)
        model.methods[name] = {}
        for declaration in info.declarations:
            for method, versions in methods_of(declaration).items():
                model.methods[name].setdefault(method, []).extend(versions)
        if model.is_observable(name):
            model.writers[name] = writers(info, mutating)
            model.tracked[name] = tracked_properties(info)
    return model


def walk(model: Model, inside: str, elements: list[str], rep: str) -> list[str | None]:
    """The type of the object each element of a chain denotes, from the type `inside`."""
    head = elements[0]
    if head == "context":
        kinds: list[str | None] = ["context"]
        if len(elements) > 1 and elements[1] == "coordinator":
            kinds.append(model.coordinator_of(rep))
    elif head[0].isupper():
        kind = model.lookup(head, inside)
        kinds = [kind] if len(elements) > 1 and elements[1] == "shared" else [None]
        if kinds[0]:
            kinds.append(kind)  # `Type.shared` is an object of that type
    else:
        named = model.held.get(inside, {}).get(head)
        kinds = [model.lookup(named, inside) if named else None]
    for element in elements[len(kinds) :]:
        previous = kinds[-1]
        named = model.held.get(previous, {}).get(element) if previous else None
        kinds.append(model.lookup(named, previous) if named and previous else None)
    return kinds


def judge(
    model: Model, inside: str, rep: str, elements: list[str], follow: str
) -> tuple[list[str], tuple[str, str] | None]:
    """What a chain does: its problems, and the method of another type it runs, if any."""
    kinds = walk(model, inside, elements, rep)
    call = re.match(r"\s*[?!]?\s*\(", follow) is not None
    assigned = ASSIGNMENT.match(follow) is not None
    problems: list[str] = []
    last = len(elements) - 1
    for index in range(1, len(elements)):
        owner = kinds[index - 1] if index - 1 < len(kinds) else None
        if owner is None:
            break
        name = elements[index]
        if model.is_observable(owner):
            if index == last and call and (via := model.writers[owner].get(name)):
                problems.append(f"{owner}.{name} writes `{via}`, which SwiftUI observes")
            if name in model.tracked[owner] and (
                assigned
                or (index == last - 1 and call and elements[-1] in MUTATING_STANDARD | model.mutating)
            ):
                problems.append(f"writes `{name}` of {owner}, which SwiftUI observes")
        elif index == last and call and name in model.methods.get(owner, {}):
            return problems, (owner, name)
    return problems, None


def is_representable(model: Model, name: str) -> bool:
    return any(entry in model.methods[name] for entry in ENTRY_POINTS)


def noted(raw: list[str], number: int) -> bool:
    """Whether the line, or the comment lines right above it, carry an `update-write:` reason."""
    if MARKER.search(raw[number - 1]):
        return True
    above = number - 2
    while above >= 0 and raw[above].lstrip().startswith("//"):
        if MARKER.search(raw[above]):
            return True
        above -= 1
    return False


def split_chain(text: str) -> list[str]:
    return [part for part in re.split(r"\s*[?!]?\s*\.\s*", text.strip()) if part]


def reached(
    model: Model, codes: dict[str, str], raw: dict[str, list[str]], rep: str, entry: str
) -> list[str]:
    """What the entry point `rep.entry` runs at once that writes an observed property."""
    found: list[str] = []
    queue = [(rep, entry)]
    seen = {(rep, entry)}
    while queue:
        inside, name = queue.pop()
        for method in model.methods[inside].get(name, []):
            code = without_deferred_closures(method.code)
            for match in CHAIN.finditer(code):
                elements = split_chain(match.group(0))
                follow = code[match.end() :]
                if elements[0] == "self":
                    elements = elements[1:]
                if not elements:
                    continue
                if len(elements) == 1 and re.match(r"\s*\(", follow):
                    helper = (inside, elements[0])
                    if elements[0] in model.methods[inside] and helper not in seen:
                        seen.add(helper)
                        queue.append(helper)
                    continue
                problems, other = judge(model, inside, rep, elements, follow)
                if other and other not in seen:
                    seen.add(other)
                    queue.append(other)
                line = codes[method.path].count("\n", 0, method.offset + match.start()) + 1
                for problem in problems:
                    if not noted(raw[method.path], line):
                        where = "" if (inside, name) == (rep, entry) else f" (in {inside}.{name})"
                        found.append(
                            f"{method.path}:{line}: {rep}.{entry}{where}: {problem}; "
                            "mark the property @ObservationIgnored or write it after the update"
                        )
    return found


def violations(files: dict[str, str]) -> list[str]:
    codes = {path: code_only(text) for path, text in sorted(files.items())}
    raw = {path: text.split("\n") for path, text in files.items()}
    model = build_model(codes)
    found: set[str] = set()
    for rep in sorted(model.types):
        if is_representable(model, rep):
            for entry in ENTRY_POINTS:
                if entry in model.methods[rep]:
                    found.update(reached(model, codes, raw, rep, entry))
    return sorted(found)


def scan(root: pathlib.Path) -> list[str]:
    files = {
        str(path.relative_to(root)): path.read_text(encoding="utf-8")
        for source in SOURCE_ROOTS
        for path in sorted((root / source).rglob("*.swift"))
    }
    return violations(files)


def main() -> int:
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()
    problems = scan(root)
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
