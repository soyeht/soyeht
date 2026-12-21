import unittest

from check_representable_updates import violations

CONTROLLER = """
@MainActor @Observable final class Hover {
  private(set) var state = 0
  private var views: [String: Int] = [:]
  var shown: Int { state }
  func register(_ view: Int, for key: String) {
    views[key] = view
  }
}
"""

READER = """
struct Reader: NSViewRepresentable {
  let controller: Hover
  func makeNSView(context: Context) -> NSView { NSView() }
  func updateNSView(_ view: NSView, context: Context) {
    %s
  }
}
"""


def check(update: str, controller: str = CONTROLLER) -> list[str]:
    return violations({"Hover.swift": controller, "Reader.swift": READER % update})


class RepresentableUpdateTests(unittest.TestCase):
    def test_rejects_a_method_that_writes_an_observed_property(self) -> None:
        found = check("controller.register(1, for: \"a\")")
        self.assertEqual(len(found), 1)
        self.assertIn("Reader.swift:6: Reader.updateNSView: Hover.register writes `views`", found[0])

    def test_rejects_the_same_write_in_make(self) -> None:
        source = READER.replace(
            "{ NSView() }", "{\n    controller.register(1, for: \"a\")\n    return NSView()\n  }"
        )
        found = violations({"Hover.swift": CONTROLLER, "Reader.swift": source})
        self.assertEqual(len(found), 1)
        self.assertIn("Reader.makeNSView", found[0])

    def test_accepts_a_property_that_is_not_observed(self) -> None:
        ignored = CONTROLLER.replace("private var views", "@ObservationIgnored private var views")
        self.assertEqual(check("controller.register(1, for: \"a\")", ignored), [])
        above = CONTROLLER.replace(
            "  private var views", "  @ObservationIgnored\n  private var views"
        )
        self.assertEqual(check("controller.register(1, for: \"a\")", above), [])

    def test_accepts_a_class_that_is_not_observable(self) -> None:
        plain = CONTROLLER.replace("@MainActor @Observable final class", "final class")
        self.assertEqual(check("controller.register(1, for: \"a\")", plain), [])

    def test_accepts_a_call_that_writes_nothing_observed(self) -> None:
        self.assertEqual(check("_ = controller.shown"), [])
        constant = CONTROLLER.replace("private var views", "private let views")
        self.assertEqual(check("controller.register(1, for: \"a\")", constant.replace(
            "views[key] = view", "print(view)")), [])

    def test_follows_a_write_through_another_method_of_the_class(self) -> None:
        nested = CONTROLLER.replace(
            "func register(_ view: Int, for key: String) {\n    views[key] = view\n  }",
            "func register(_ view: Int, for key: String) { store(view, key) }\n"
            "  private func store(_ view: Int, _ key: String) { views[key] = view }",
        )
        found = check("controller.register(1, for: \"a\")", nested)
        self.assertEqual(len(found), 1)
        self.assertIn("`views through store`", found[0])

    def test_sees_a_method_declared_in_an_extension_and_a_mutating_call(self) -> None:
        split = CONTROLLER.replace(
            "  func register(_ view: Int, for key: String) {\n    views[key] = view\n  }\n}",
            "}\nextension Hover {\n  func add(_ view: Int) { list.append(view) }\n}",
        ).replace("private var views", "var list: [Int] = []\n  private var views")
        self.assertEqual(len(check("controller.add(1)", split)), 1)

    def test_rejects_a_direct_write_to_a_property(self) -> None:
        direct = CONTROLLER.replace("private var views", "var count = 0\n  private var views")
        found = check("controller.count += 1", direct)
        self.assertEqual(len(found), 1)
        self.assertIn("writes `count` of Hover", found[0])
        self.assertEqual(check("let n = controller.count == 1", direct), [])

    def test_follows_a_helper_the_update_calls(self) -> None:
        source = READER.replace(
            "    %s\n  }\n}", "    configure(view)\n  }\n  func configure(_ view: NSView) {\n"
            "    controller.register(1, for: \"a\")\n  }\n}"
        )
        found = violations({"Hover.swift": CONTROLLER, "Reader.swift": source})
        self.assertEqual(len(found), 1)
        self.assertIn("Reader.configure", found[0])

    def test_follows_an_environment_object_and_a_shared_one(self) -> None:
        source = READER.replace("let controller: Hover", "@Environment(Hover.self) var hover").replace(
            "%s", "hover.register(1, for: \"a\")\n    Hover.shared.register(2, for: \"b\")"
        )
        self.assertEqual(len(violations({"Hover.swift": CONTROLLER, "Reader.swift": source})), 2)

    def test_accepts_a_write_that_runs_after_the_update(self) -> None:
        for deferred in (
            "Task { @MainActor in controller.register(1, for: \"a\") }",
            "DispatchQueue.main.async { controller.register(1, for: \"a\") }",
            "view.onChange { [weak controller] in controller?.register(1, for: \"a\") }",
        ):
            self.assertEqual(check(deferred), [], deferred)

    def test_rejects_a_write_in_a_closure_that_runs_at_once(self) -> None:
        self.assertEqual(len(check("withAnimation { controller.register(1, for: \"a\") }")), 1)
        self.assertEqual(len(check("if view.isHidden { controller.register(1, for: \"a\") }")), 1)

    def test_accepts_a_write_with_a_reason(self) -> None:
        self.assertEqual(
            check("// update-write: writes once, guarded by a comparison\n    controller.register(1, for: \"a\")"),
            [],
        )
        self.assertEqual(
            check(
                "// update-write: writes once\n    // and then nothing\n"
                "    controller.register(1, for: \"a\")"
            ),
            [],
        )
        self.assertEqual(check("controller.register(1, for: \"a\") // update-write: once"), [])

    def test_ignores_a_comment_or_string_that_looks_like_a_write(self) -> None:
        self.assertEqual(check("// controller.register(1, for: \"a\")\n    print(\"controller.count = 1\")"), [])

    def test_ignores_a_type_that_is_not_a_representable(self) -> None:
        source = "struct Panel: View {\n  let controller: Hover\n  func prepare() { controller.register(1, for: \"a\") }\n}\n"
        self.assertEqual(violations({"Hover.swift": CONTROLLER, "Panel.swift": source}), [])

COORDINATED = """
struct Panel: NSViewRepresentable {
  let controller: Hover
  func makeCoordinator() -> Host { Host(controller: controller) }
  func makeNSView(context: Context) -> NSView { NSView() }
  func updateNSView(_ view: NSView, context: Context) {
    context.coordinator.parent = self
    %s
  }
  final class Host {
    var parent: Panel?
    let controller: Hover
    init(controller: Hover) { self.controller = controller }
    func apply() { controller.register(1, for: "a") }
    func relay() { parent?.controller.register(1, for: "a") }
    func later() { Task { controller.register(1, for: "a") } }
  }
}
"""


def coordinated(update: str) -> list[str]:
    return violations({"Hover.swift": CONTROLLER, "Panel.swift": COORDINATED % update})


class CoordinatorTests(unittest.TestCase):
    def test_follows_a_call_to_the_coordinator(self) -> None:
        found = coordinated("context.coordinator.apply()")
        self.assertEqual(len(found), 1)
        self.assertIn("Panel.updateNSView (in Panel.Host.apply)", found[0])

    def test_follows_the_observable_a_coordinator_holds(self) -> None:
        found = coordinated("context.coordinator.controller.register(1, for: \"a\")")
        self.assertEqual(len(found), 1)
        self.assertIn("Hover.register writes `views`", found[0])

    def test_follows_the_representable_back_through_parent(self) -> None:
        self.assertEqual(len(coordinated("context.coordinator.relay()")), 1)

    def test_accepts_a_coordinator_that_defers_the_write(self) -> None:
        self.assertEqual(coordinated("context.coordinator.later()"), [])
        self.assertEqual(coordinated("context.coordinator.parent = self"), [])

    def test_uses_the_nested_coordinator_by_default(self) -> None:
        source = COORDINATED.replace("-> Host", "-> Coordinator").replace("Host", "Coordinator")
        found = violations(
            {"Hover.swift": CONTROLLER, "Panel.swift": source % "context.coordinator.apply()"}
        )
        self.assertEqual(len(found), 1)


class ReadingTests(unittest.TestCase):
    def test_a_condition_broken_before_an_operator_is_not_a_closure(self) -> None:
        found = check("if view.isHidden\n      && view.alphaValue > 0 {\n  controller.register(1, for: \"a\")\n    }")
        self.assertEqual(len(found), 1)

    def test_a_closure_kept_in_a_constant_still_runs_later(self) -> None:
        self.assertEqual(check("let task = Task { controller.register(1, for: \"a\") }"), [])
        self.assertEqual(len(check("let all = [1].map { controller.register($0, for: \"a\") }")), 1)

    def test_a_local_that_hides_a_property_is_not_a_write(self) -> None:
        shadowed = CONTROLLER.replace(
            "  func register(",
            "  func peek(_ other: Int?) {\n    guard let state = other else { return }\n    let views = state\n"
            "    print(views)\n  }\n  func register(",
        )
        self.assertEqual(len(check("controller.register(1, for: \"a\")", shadowed)), 1)
        self.assertEqual(check("controller.peek(1)", shadowed), [])

    def test_follows_a_chain_broken_over_lines(self) -> None:
        self.assertEqual(len(check("controller\n      .register(1, for: \"a\")")), 1)

    def test_reads_an_environment_attribute_on_its_own_line(self) -> None:
        source = READER.replace("let controller: Hover", "@Environment(Hover.self)\n  var hover").replace(
            "%s", "hover.register(1, for: \"a\")"
        )
        self.assertEqual(len(violations({"Hover.swift": CONTROLLER, "Reader.swift": source})), 1)

    def test_checks_size_that_fits_and_make_coordinator(self) -> None:
        for entry in ("func sizeThatFits() { controller.register(1, for: \"a\") }",
                      "func makeCoordinator() -> Int { controller.register(1, for: \"a\"); return 1 }"):
            source = READER.replace("%s", "").replace("func makeNSView", entry + "\n  func makeNSView")
            self.assertEqual(len(violations({"Hover.swift": CONTROLLER, "Reader.swift": source})), 1, entry)


WATCHER = """
@Observable final class Watcher {
  var reachability: Int?
  var pending: Task<Void, Never>?
  %s
}
"""


def watched(method: str, update: str = "watcher.go()") -> list[str]:
    source = READER.replace("let controller: Hover", "let watcher: Watcher").replace("%s", update)
    return violations({"Watcher.swift": WATCHER % method, "Reader.swift": source})


class ShadowingTests(unittest.TestCase):
    def test_a_write_through_self_counts_when_a_local_has_the_name(self) -> None:
        found = watched("func go() { let reachability = 1; self.reachability = reachability }")
        self.assertEqual(len(found), 1)
        self.assertIn("Watcher.go writes `reachability`", found[0])

    def test_a_write_after_an_if_let_block_counts(self) -> None:
        found = watched("func go() { if let pending { pending.cancel() }\n    pending = Task {} }")
        self.assertEqual(len(found), 1)
        self.assertIn("`pending`", found[0])

    def test_a_write_to_the_local_inside_its_scope_does_not(self) -> None:
        self.assertEqual(watched("func go() { if var pending = Optional(1) { pending = 2 } }"), [])
        self.assertEqual(
            watched("func go() { guard var reachability = Optional(1) else { return }\n"
                    "    reachability = 2 }"),
            [],
        )

    def test_a_write_before_a_local_of_the_same_name_counts(self) -> None:
        found = watched("func go() {\n    reachability = 3\n    let reachability = 1\n    print(reachability) }")
        self.assertEqual(len(found), 1)


class NestedExtensionTests(unittest.TestCase):
    def test_an_extension_of_a_nested_type_belongs_to_that_type(self) -> None:
        source = """
struct Reader: NSViewRepresentable {
  func makeCoordinator() -> Outer.Inner { Outer.Inner() }
  func updateNSView(_ view: NSView, context: Context) {
    context.coordinator.apply()
  }
}
struct Outer {
  final class Inner {
    let controller: Hover = Hover()
  }
}
extension Outer.Inner {
  func apply() { controller.register(1, for: "a") }
}
"""
        found = violations({"Hover.swift": CONTROLLER, "Reader.swift": source})
        self.assertEqual(len(found), 1)
        self.assertIn("in Outer.Inner.apply", found[0])


if __name__ == "__main__":
    unittest.main()
