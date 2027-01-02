#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import Testing
  import WebKit

  @testable import SoyehtClient

  /// A page that tries to notice the app around it (ADR 0109). It records, from the first line of
  /// its own script, every change to its own world: unknown globals, message handlers, patched
  /// natives, added nodes, attributes and untrusted events. `__detect()` reports them.
  private let detectorScript = #"""
    const known = new Set(["__detect", "__log"]);
    const log = { mutations: [], untrusted: [], trusted: {}, };
    window.__log = log;
    new MutationObserver(records => {
      for (const record of records) {
        log.mutations.push(record.type + ":" + (record.target.nodeName || "") + ":" +
          (record.attributeName || "") + ":" + record.addedNodes.length);
      }
    }).observe(document, {subtree: true, childList: true, attributes: true, characterData: true});
    for (const name of ["click", "dblclick", "mousedown", "mouseup", "mouseover", "mouseenter",
      "mousemove", "pointerdown", "pointerup", "pointerover", "keydown", "keyup", "keypress",
      "input", "change", "focus", "blur", "wheel", "scroll", "touchstart", "submit"]) {
      addEventListener(name, event => {
        if (event.isTrusted) log.trusted[name] = (log.trusted[name] || 0) + 1;
        else log.untrusted.push(name);
      }, {capture: true, passive: true});
    }
    window.__detect = () => {
      const findings = [];
      const frame = document.createElement("iframe");
      frame.style.display = "none";
      document.documentElement.appendChild(frame);
      const pristine = frame.contentWindow;
      const pristineNames = new Set(Object.getOwnPropertyNames(pristine));
      const pristineToString = pristine.Function.prototype.toString;
      for (const name of Object.getOwnPropertyNames(window)) {
        // window[0] is the probe iframe itself.
        if (!/^\d+$/.test(name) && !pristineNames.has(name) && !known.has(name))
          findings.push("global:" + name);
        if (/soyeht/i.test(name)) findings.push("soyeht-global:" + name);
      }
      // A view with no script message handler has no `window.webkit` at all.
      if (typeof window.webkit !== "undefined") findings.push("webkit-namespace");
      if (window.webkit && window.webkit.messageHandlers) findings.push("message-handlers");
      const natives = {
        "console.log": console.log, "console.info": console.info, "console.warn": console.warn,
        "console.error": console.error, "console.debug": console.debug, "fetch": window.fetch,
        "XMLHttpRequest.open": XMLHttpRequest.prototype.open,
        "XMLHttpRequest.send": XMLHttpRequest.prototype.send,
        "Function.toString": Function.prototype.toString,
        "addEventListener": EventTarget.prototype.addEventListener,
        "dispatchEvent": EventTarget.prototype.dispatchEvent,
        "scrollTo": window.scrollTo, "getComputedStyle": window.getComputedStyle,
        "querySelectorAll": Document.prototype.querySelectorAll,
        "createRange": Document.prototype.createRange,
      };
      for (const [name, fn] of Object.entries(natives)) {
        const text = pristineToString.call(fn);
        if (!/\{\s*\[native code\]\s*\}$/.test(text)) findings.push("not-native:" + name);
        if (Function.prototype.toString.call(fn) !== text) findings.push("toString-differs:" + name);
      }
      if (console.log.hasOwnProperty("prototype")) findings.push("console-has-prototype");
      if (Object.keys(window.XMLHttpRequest.prototype).some(key => /soyeht/i.test(key)))
        findings.push("xhr-key");
      for (const record of log.mutations) findings.push("mutation:" + record);
      for (const name of log.untrusted) findings.push("untrusted-event:" + name);
      frame.remove();
      return JSON.stringify({findings, trusted: log.trusted, ua: navigator.userAgent,
        webdriver: navigator.webdriver === true});
    };
    """#

  private struct DetectorReport: Decodable {
    var findings: [String]
    var trusted: [String: Int]
    var ua: String
    var webdriver: Bool
  }

  @MainActor private func readerFixture(base: String) async -> WebPageFixture {
    let fixture = WebPageFixture()
    await fixture.load(WebTestPages.tall(extraScript: detectorScript), baseURL: base)
    return fixture
  }

  @MainActor private func report(_ fixture: WebPageFixture) async throws -> DetectorReport {
    let json = try await fixture.pageValue("return window.__detect()")
    return try JSONDecoder().decode(DetectorReport.self, from: Data(json.utf8))
  }

  @Test @MainActor func aPageOnAnotherSiteFindsNothingWhileTheAppReadsIt() async throws {
    let fixture = await readerFixture(base: "https://detector.example/")
    #expect(!fixture.observation.isInstalled)

    _ = try await fixture.actions.snapshot(generation: 1)
    _ = try await fixture.observation.wait(
      args: .object(["text": .string("Block 3"), "networkIdle": .bool(true)]), timeoutMs: 5_000)
    let capture = try await fixture.read(screens: 6)
    #expect(capture.screens > 1)

    let result = try await report(fixture)
    #expect(result.findings.isEmpty, "\(result.findings)")
    #expect(!result.webdriver)
    #expect(!result.ua.localizedCaseInsensitiveContains("soyeht"))
    #expect(
      result.ua.contains(" Version/") && result.ua.hasSuffix(" Safari/605.1.15"), "\(result.ua)")
    // The scrolling a read does is the view's own: the page sees trusted scroll events and no
    // key, wheel, pointer or focus event.
    #expect((result.trusted["scroll"] ?? 0) > 0)
    #expect(result.trusted.keys.sorted() == ["scroll"], "\(result.trusted)")
  }

  @Test @MainActor func theDetectorSeesTheCaptureWhereTheAppDeliberatelyInstallsIt() async throws {
    let fixture = await readerFixture(base: "http://127.0.0.1:5173/")
    #expect(fixture.observation.isInstalled)

    let result = try await report(fixture)
    #expect(result.findings.contains("webkit-namespace"))
    #expect(result.findings.contains("message-handlers"))
    #expect(result.findings.contains { $0.hasPrefix("not-native:console") })
    #expect(result.findings.contains("not-native:fetch"))
  }

  @Test @MainActor func leavingADevelopmentHostTakesTheCaptureOffBeforeTheNextPage() async throws {
    let fixture = await readerFixture(base: "http://localhost:3000/")
    #expect(fixture.observation.isInstalled)
    _ = try await fixture.pageValue("console.warn('local warning'); return ''")
    for _ in 0..<20 where fixture.observation.consoleEntries().isEmpty {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(fixture.observation.consoleEntries().count == 1)

    await fixture.load(
      WebTestPages.tall(extraScript: detectorScript), baseURL: "https://elsewhere.example/")
    #expect(!fixture.observation.isInstalled)
    #expect(fixture.observation.consoleEntries().isEmpty)
    let result = try await report(fixture)
    #expect(result.findings.isEmpty, "\(result.findings)")
  }

  @Test @MainActor func failedOrStoppedExternalNavigationKeepsLocalObservationAndHistory()
    async throws
  {
    let fixture = await readerFixture(base: "http://localhost:3000/")
    #expect(fixture.observation.isInstalled)

    _ = try await fixture.pageValue("console.warn('before'); return ''")
    for _ in 0..<20 where fixture.observation.consoleEntries().isEmpty {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(fixture.observation.consoleEntries().map(\.text) == ["before"])

    await fixture.navigate(to: try #require(URL(string: "https://unreachable.invalid/")))
    #expect(fixture.observation.isInstalled)
    #expect(fixture.observation.consoleEntries().map(\.text) == ["before"])

    _ = try await fixture.pageValue("console.error('after-fail'); return ''")
    for _ in 0..<20 where fixture.observation.consoleEntries().count < 2 {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(fixture.observation.consoleEntries().map(\.text) == ["before", "after-fail"])

    fixture.stopsNextNavigation = true
    await fixture.navigate(to: try #require(URL(string: "https://stopped.invalid/")))
    #expect(fixture.observation.isInstalled)
    #expect(fixture.observation.consoleEntries().map(\.text) == ["before", "after-fail"])

    _ = try await fixture.pageValue("console.warn('after-stop'); return ''")
    for _ in 0..<20 where fixture.observation.consoleEntries().count < 3 {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(
      fixture.observation.consoleEntries().map(\.text) == ["before", "after-fail", "after-stop"])
  }

  private func snapshotRef(in snapshot: JsonValue, matching key: String, value: String) -> String? {
    guard case .object(let fields) = snapshot, case .array(let nodes)? = fields["nodes"] else {
      return nil
    }
    return nodes.compactMap { node -> String? in
      guard case .object(let values) = node, case .string(let found)? = values[key], found == value,
        case .string(let ref)? = values["ref"]
      else { return nil }
      return ref
    }.first
  }

  @Test @MainActor func anAgentActionIsTheOneThingTheDetectorSeesBecauseItIsAnEvent() async throws {
    let fixture = WebPageFixture()
    await fixture.load(
      WebTestPages.page(body: "<button>Go</button>", script: detectorScript),
      baseURL: "https://detector.example/")

    let snapshot = try await fixture.actions.snapshot(generation: 1)
    let button = try #require(snapshotRef(in: snapshot, matching: "name", value: "Go"))
    try await fixture.actions.perform(
      .click, args: .object(["ref": .string(button)]), generation: 1)

    let result = try await report(fixture)
    #expect(result.findings == ["untrusted-event:click"])
  }

  @Test @MainActor func anAgentActionRejectsDetachedElementsAsStaleWithoutNavigation() async throws
  {
    let fixture = await WebPageFixture.loaded(
      WebTestPages.page(
        body: """
          <button id=btn>Go</button>
          <input id=inp value='a'>
          <select id=sel><option value='x'>X</option></select>
          """, script: ""))
    let snapshot = try await fixture.actions.snapshot(generation: 1)
    let button = try #require(snapshotRef(in: snapshot, matching: "role", value: "button"))
    let input = try #require(snapshotRef(in: snapshot, matching: "role", value: "textbox"))
    let select = try #require(snapshotRef(in: snapshot, matching: "role", value: "combobox"))

    _ = try await fixture.pageValue(
      "['btn','inp','sel'].forEach(id => document.getElementById(id).remove()); return ''")

    let cases: [(WebCommandKind, JsonValue)] = [
      (.click, .object(["ref": .string(button)])),
      (.hover, .object(["ref": .string(button)])),
      (.type, .object(["ref": .string(input), "text": .string("hi")])),
      (.select, .object(["ref": .string(select), "value": .string("x")])),
    ]
    for (command, args) in cases {
      do {
        try await fixture.actions.perform(command, args: args, generation: 1)
        Issue.record("\(command.rawValue) unexpectedly succeeded on a detached element")
      } catch let ClientFailure.webHost(kind, _) {
        #expect(kind == .stale_reference, "\(command.rawValue) threw \(kind)")
      }
    }
  }

  @Test @MainActor func actionsWithoutARefWorkWithoutAPriorSnapshot() async throws {
    let fixture = await WebPageFixture.loaded(
      WebTestPages.tall(
        extraScript: "addEventListener('keydown', e => { window.__key = e.key; });"))

    try await fixture.actions.perform(
      .press, args: .object(["key": .string("Enter")]), generation: 1)
    try await fixture.actions.perform(.scroll, args: .object(["dy": .number(120)]), generation: 1)

    #expect(try await fixture.pageValue("return window.__key || ''") == "Enter")
    #expect(try await fixture.pageValue("return String(window.scrollY > 0)") == "true")
  }

  @Test @MainActor func aSnapshotRefusesOldNodesWhenNavigationStartsMidFlight() async throws {
    let fixture = await WebPageFixture.loaded(
      WebTestPages.page(body: "<button>Go</button>", script: ""))

    let task = Task { try await fixture.actions.snapshot(generation: 1) }
    await Task.yield()
    fixture.actions.navigationStarted()

    do {
      _ = try await task.value
      Issue.record("snapshot unexpectedly succeeded across navigation")
    } catch let ClientFailure.webHost(kind, _) {
      #expect(kind == .stale_reference)
    }
    do {
      try await fixture.actions.perform(
        .click, args: .object(["ref": .string("e1")]), generation: 1)
      Issue.record("click unexpectedly used a ref from a refused snapshot")
    } catch let ClientFailure.webHost(kind, _) {
      #expect(kind == .stale_reference)
    }
  }

  @Test @MainActor func anActionInterruptedByNavigationReportsStaleReference() async throws {
    let fixture = await WebPageFixture.loaded(
      WebTestPages.page(body: "<button>Go</button>", script: ""))
    let snapshot = try await fixture.actions.snapshot(generation: 1)
    let button = try #require(snapshotRef(in: snapshot, matching: "name", value: "Go"))
    let run = fixture.actions.runScript
    defer { fixture.actions.runScript = run }
    let ended = NSError(
      domain: WKError.errorDomain, code: WKError.javaScriptResultTypeIsUnsupported.rawValue)

    fixture.actions.runScript = { _, _ in
      fixture.actions.navigationStarted()
      throw ended
    }
    do {
      try await fixture.actions.perform(
        .click, args: .object(["ref": .string(button)]), generation: 1)
      Issue.record("expected stale_reference")
    } catch let ClientFailure.webHost(kind, _) {
      #expect(kind == .stale_reference)
    }

    // A click that succeeds and triggers navigation is not stale.
    fixture.actions.runScript = run
    let second = try await fixture.actions.snapshot(generation: 2)
    let button2 = try #require(snapshotRef(in: second, matching: "name", value: "Go"))
    fixture.actions.runScript = { script, arguments in
      let result = try await run(script, arguments)
      fixture.actions.navigationStarted()
      return result
    }
    try await fixture.actions.perform(
      .click, args: .object(["ref": .string(button2)]), generation: 2)
  }

  @Test @MainActor func theDetectorSeesAGlobalAndANodeAddedToThePage() async throws {
    let fixture = WebPageFixture()
    await fixture.load(
      WebTestPages.tall(extraScript: detectorScript), baseURL: "https://detector.example/")
    _ = try await fixture.pageValue(
      "window.__marker = 1; document.body.setAttribute('data-x', '1'); document.body.append(document.createElement('i')); return ''"
    )

    let result = try await report(fixture)
    #expect(result.findings.contains("global:__marker"))
    #expect(result.findings.contains { $0.hasPrefix("mutation:attributes:BODY:data-x") })
    #expect(result.findings.contains { $0.hasPrefix("mutation:childList:BODY") })
  }
#endif
