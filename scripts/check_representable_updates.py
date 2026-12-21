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

The check is static. It follows the receiver through a property of the representable declared
with a type (`let controller: Controller`, `@Environment(Controller.self)`, `@State var c = C()`)
or through `Type.shared`, the methods of the class and its extensions, the helpers the update
calls, and a closure only when it runs at once (`withAnimation`, `forEach`...). A
`// update-write: reason` comment on the call's line or the line above keeps a write that
converges, one guarded by a comparison. It does not see a write made through a protocol, a
closure stored in a property, a computed property's setter or a `@Published` value, nor one in a
view's `body`; the launch smoke test of the VM measurement covers what it misses.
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
)

TYPE_DECLARATION = re.compile(r"\b(?:struct|class|enum|extension|actor)\s+(\w+)\b[^{;]*\{")
OBSERVABLE = re.compile(r"@Observable\b[^{;]*?\bclass\s+(\w+)\b")
FUNCTION = re.compile(r"\bfunc\s+(\w+)\s*(?:<[^>(]*>)?\s*\(")
PROPERTY = re.compile(r"\b(var|let)\s+(\w+)\b([^\n]*)")
MUTATING_FUNCTION = re.compile(r"\bmutating\s+func\s+(\w+)")
ATTRIBUTE_LINE = re.compile(r"^\s*(?:@\w+(?:\([^)]*\))?\s*)+$")
ENVIRONMENT = re.compile(r"@Environment\(\s*([A-Z]\w*)\.self\s*\)")
SHARED = re.compile(r"\b([A-Z]\w*)\.shared\b")
# The keywords a statement starts with when its `{` opens a block and not a closure.
BLOCK_KEYWORDS = frozenset(
    "if else guard for while switch do defer repeat catch case func init get set willSet didSet "
    "var let subscript".split()
)
# A line that ends this way continues on the next one.
CONTINUES = (",", "&&", "||", "(", "=", "?", ":")
# Calls whose closure runs before they return, so a write in it is a write in the update.
SYNC_CALLS = frozenset(
    "withAnimation withTransaction forEach map compactMap flatMap filter first contains reduce "
    "sorted min max allSatisfy sync".split()
)
MUTATING_STANDARD = (
    "append|insert|remove|removeAll|removeValue|removeFirst|removeLast|removeSubrange|popLast|"
    "popFirst|sort|swapAt|merge|updateValue|formUnion|formIntersection|subtract|toggle|reverse|"
    "shuffle|replaceSubrange|reserveCapacity"
)
ASSIGNMENT = r"(?:=(?!=)|\+=|-=|\*=|/=|\?\?=|&=|\|=)"


@dataclass
class TypeInfo:
    """What a type and its extensions declare: the code of each declaration's body."""

    observable: bool = False
    bodies: list[str] = field(default_factory=list)


@dataclass(frozen=True)
class Declaration:
    name: str
    offset: int  # of the body in the file's code
    body: str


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


def declarations(code: str) -> list[Declaration]:
    found = []
    for match in TYPE_DECLARATION.finditer(code):
        end = matching(code, match.end() - 1, "{", "}")
        found.append(Declaration(match.group(1), match.end(), code[match.end() : end]))
    return found


def is_closure(code: str, brace: int) -> bool:
    """Whether the `{` at `brace` opens a closure, and not an `if`, `guard`, `func`... block."""
    lines = code[:brace].split("\n")
    first = len(lines) - 1
    while first > 0 and lines[first - 1].rstrip().endswith(CONTINUES):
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


def methods_of(body: str) -> dict[str, list[tuple[int, str]]]:
    """The methods declared in a type's body: name -> (offset of the method body, its code)."""
    methods: dict[str, list[tuple[int, str]]] = {}
    for match in FUNCTION.finditer(members_of(body)):
        close = matching(body, match.end() - 1, "(", ")")
        brace = body.find("{", close)
        if brace < 0 or ";" in body[close:brace]:
            continue
        end = matching(body, brace, "{", "}")
        methods.setdefault(match.group(1), []).append((brace + 1, body[brace + 1 : end]))
    return methods


def tracked_properties(info: TypeInfo) -> set[str]:
    """The stored `var`s of an `@Observable` class: the ones SwiftUI observes."""
    names: set[str] = set()
    for body in info.bodies:
        lines = members_of(body).split("\n")
        for number, line in enumerate(lines):
            declared = PROPERTY.search(line)
            if declared is None or declared.group(1) != "var":
                continue
            attributes = line[: declared.start()]
            above = number - 1
            while above >= 0 and ATTRIBUTE_LINE.match(lines[above]):
                attributes += lines[above]
                above -= 1
            if re.search(r"\b(?:static|class|lazy)\b|@ObservationIgnored", attributes):
                continue
            rest = declared.group(3)
            stored = rest.strip().startswith((":", "="))
            if stored and not re.match(r"\s*(?::\s*[^={]+?)?\s*\{", rest):
                names.add(declared.group(2))
    return names


def write_pattern(head: str, mutating: set[str]) -> re.Pattern[str]:
    """A write to the property named by `head`: an assignment or a mutating call on it."""
    calls = "|".join([MUTATING_STANDARD, *sorted(mutating)])
    return re.compile(
        rf"{head}\b(?:\s*\[[^\]\n]*\])*(?:\??\.\w+)*?(?:\s*{ASSIGNMENT}|\??\.(?:{calls})\s*\()"
    )


def own(name: str) -> str:
    return rf"(?<![\w.])(?:self\.)?{re.escape(name)}"


def calls_of(name: str) -> re.Pattern[str]:
    return re.compile(rf"{own(name)}\??\s*\(")


def writers(info: TypeInfo, mutating: set[str]) -> dict[str, str]:
    """The methods of an observable class that write a tracked property: name -> what they write."""
    patterns = {name: write_pattern(own(name), mutating) for name in tracked_properties(info)}
    methods = {
        name: [without_deferred_closures(code) for _, code in versions]
        for body in info.bodies
        for name, versions in methods_of(body).items()
    }
    found: dict[str, str] = {}
    for name, codes in methods.items():
        for code in codes:
            for prop, pattern in patterns.items():
                if pattern.search(code):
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


def receivers(info: TypeInfo) -> dict[str, str]:
    """The properties of a representable that hold an object of a named type: name -> type."""
    named: dict[str, str] = {}
    for body in info.bodies:
        for line in members_of(body).split("\n"):
            declared = PROPERTY.search(line)
            if declared is None:
                continue
            rest = declared.group(3)
            kind = (
                re.match(r"\s*:\s*([A-Z]\w*)\b", rest)
                or re.match(r"\s*=\s*([A-Z]\w*)\s*[(.]", rest)
                or ENVIRONMENT.search(line[: declared.start()])
            )
            if kind:
                named[declared.group(2)] = kind.group(1)
    return named


def update_code(declaration: Declaration) -> list[tuple[str, int, str]]:
    """The update and make methods of a representable and the helpers they call, run now.

    Each is (method name, offset of its body in the file's code, code without deferred closures).
    """
    methods = methods_of(declaration.body)
    queue = [(name, at, code) for name in ENTRY_POINTS for at, code in methods.get(name, [])]
    seen = {name for name, _, _ in queue}
    found = list(queue)
    while queue:
        _, _, code = queue.pop()
        for name, versions in methods.items():
            if name not in seen and calls_of(name).search(without_deferred_closures(code)):
                seen.add(name)
                found += [(name, at, text) for at, text in versions]
                queue += [(name, at, text) for at, text in versions]
    return [
        (name, declaration.offset + at, without_deferred_closures(code))
        for name, at, code in found
    ]


def is_representable(declaration: Declaration) -> bool:
    methods = methods_of(declaration.body)
    return any(name in methods for name in ENTRY_POINTS)


@dataclass
class Model:
    """The observable classes of the sources, what they write and what they track."""

    classes: dict[str, TypeInfo]
    types: dict[str, TypeInfo]
    writers: dict[str, dict[str, str]]
    tracked: dict[str, set[str]]
    mutating: set[str]


def build_model(codes: dict[str, str]) -> Model:
    types: dict[str, TypeInfo] = {}
    observable: set[str] = set()
    mutating: set[str] = set()
    for code in codes.values():
        observable |= {match.group(1) for match in OBSERVABLE.finditer(code)}
        mutating |= {match.group(1) for match in MUTATING_FUNCTION.finditer(code)}
        for declaration in declarations(code):
            types.setdefault(declaration.name, TypeInfo()).bodies.append(declaration.body)
    classes = {name: info for name, info in types.items() if name in observable}
    return Model(
        classes,
        types,
        {name: writers(info, mutating) for name, info in classes.items()},
        {name: tracked_properties(info) for name, info in classes.items()},
        mutating,
    )


def problems_in(line: str, held: dict[str, str], model: Model) -> list[str]:
    """What a line of an update does to the observable objects it can reach."""
    found: list[str] = []
    reached = dict(held)
    reached.update({f"{m.group(1)}.shared": m.group(1) for m in SHARED.finditer(line)})
    for receiver, kind in reached.items():
        if kind not in model.classes:
            continue
        head = rf"(?<![\w.])(?:self\.)?{re.escape(receiver)}\??"
        for call in re.finditer(rf"{head}\.(\w+)\s*\(", line):
            via = model.writers[kind].get(call.group(1))
            if via:
                found.append(f"{kind}.{call.group(1)} writes `{via}`, which SwiftUI observes")
        for prop in sorted(model.tracked[kind]):
            if write_pattern(rf"{head}\.{re.escape(prop)}", model.mutating).search(line):
                found.append(f"writes `{prop}` of {kind}, which SwiftUI observes")
    return found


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


def violations(files: dict[str, str]) -> list[str]:
    codes = {path: code_only(text) for path, text in files.items()}
    model = build_model(codes)
    found: set[str] = set()
    for path, code in sorted(codes.items()):
        raw = files[path].split("\n")
        for declaration in declarations(code):
            if not is_representable(declaration):
                continue
            held = receivers(model.types.get(declaration.name, TypeInfo()))
            for entry, offset, text in update_code(declaration):
                first = code.count("\n", 0, offset) + 1
                for index, line in enumerate(text.split("\n")):
                    number = first + index
                    if noted(raw, number):
                        continue
                    for problem in problems_in(line, held, model):
                        found.add(
                            f"{path}:{number}: {declaration.name}.{entry}: {problem}; "
                            "mark the property @ObservationIgnored or write it after the update"
                        )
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
