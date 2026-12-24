#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// Stands for a web pane's page: a view that can hold the keyboard.
  private final class Page: NSView {
    override var acceptsFirstResponder: Bool { true }
  }

  /// Hosted as the Mac hosts a page: one that leaves the screen is asked to give up the keyboard.
  private struct Hosted: NSViewRepresentable {
    let page: Page
    let onScreen: Bool
    func makeNSView(context: Context) -> Page { page }
    func updateNSView(_ page: Page, context: Context) {
      if !onScreen { WebPagePersonInput.releaseKeyboard(of: page) }
    }
  }

  /// Two web panes as the Mac draws them: stacked in a tab group, or side by side.
  private struct Arrangement: View {
    let pages: [Page]
    /// The tab on screen; nil draws the two side by side.
    let tab: Int?
    let covered: Bool

    var body: some View {
      Group {
        if let tab {
          ZStack {
            ForEach(0..<2) { index in
              Hosted(page: pages[index], onScreen: index == tab)
                .opacity(index == tab ? 1 : 0)
                .allowsHitTesting(index == tab)
            }
          }
        } else {
          HStack(spacing: 0) {
            ForEach(0..<2) { Hosted(page: pages[$0], onScreen: true) }
          }
        }
      }
      .overlay { if covered { Color.black } }
      .frame(width: 800, height: 400)
    }
  }

  /// The arrangement in a window that is never put on screen. Events are made and handed to the
  /// rule as each page's monitor would: nothing is posted to the system.
  @MainActor private struct Stage {
    let pages = [Page(), Page()]
    let window: NSWindow
    private let host: NSHostingView<Arrangement>
    private var tab: Int?

    init(tab: Int?, covered: Bool = false) throws {
      self.tab = tab
      host = NSHostingView(rootView: Arrangement(pages: pages, tab: tab, covered: covered))
      host.frame = CGRect(x: 0, y: 0, width: 800, height: 400)
      window = NSWindow(
        contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
      window.contentView = host
      host.layoutSubtreeIfNeeded()
      try #require(pages.allSatisfy { $0.window === window && !$0.bounds.isEmpty })
    }

    /// Puts another tab on screen, as a press on the tab strip does: the press is on a button, which
    /// takes no keyboard.
    mutating func show(tab: Int) {
      self.tab = tab
      host.rootView = Arrangement(pages: pages, tab: tab, covered: false)
      host.layoutSubtreeIfNeeded()
    }

    private func takers(of event: NSEvent) -> [Int] {
      (0..<2).filter {
        WebPagePersonInput.takes(event, page: pages[$0], onScreen: tab == nil || tab == $0)
      }
    }

    /// The pages that take a press at `x`, half way down.
    func press(x: CGFloat, _ type: NSEvent.EventType = .leftMouseDown) throws -> [Int] {
      let event = NSEvent.mouseEvent(
        with: type, location: CGPoint(x: x, y: 200), modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
        pressure: 1)
      return takers(of: try #require(event))
    }

    /// The pages that take a key while the page `holder` has the keyboard.
    func key(heldBy holder: Int) throws -> [Int] {
      try #require(window.makeFirstResponder(pages[holder]))
      return try key()
    }

    /// The pages that take a key, whoever has the keyboard.
    func key() throws -> [Int] {
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "a",
        charactersIgnoringModifiers: "a", isARepeat: false, keyCode: 0)
      return takers(of: try #require(event))
    }
  }

  @MainActor @Test func aPressInTheTabOnScreenIsNotTakenByThePageStackedWithIt() throws {
    for tab in 0..<2 {
      let stage = try Stage(tab: tab)
      #expect(try stage.press(x: 400) == [tab])
      #expect(try stage.press(x: 400, .rightMouseDown) == [tab])
      #expect(try stage.press(x: 400, .otherMouseDown) == [tab])
    }
  }

  @MainActor @Test func aKeyIsThePagesThatHoldsTheKeyboardDrawnOrNot() throws {
    let stage = try Stage(tab: 0)
    #expect(try stage.key(heldBy: 0) == [0])
    #expect(try stage.key(heldBy: 1) == [1])
  }

  @MainActor @Test func aPageLeftForAnotherTabGivesUpTheKeyboard() throws {
    var stage = try Stage(tab: 0)
    #expect(try stage.key(heldBy: 0) == [0])
    stage.show(tab: 1)
    #expect(stage.window.firstResponder !== stage.pages[0])
    #expect(try stage.key() == [])
  }

  @MainActor @Test func aPageOffScreenLeavesTheKeyboardWhereElseItIs() throws {
    var stage = try Stage(tab: 0)
    try #require(stage.window.makeFirstResponder(stage.pages[1]))
    stage.show(tab: 1)
    #expect(stage.window.firstResponder === stage.pages[1])
    #expect(try stage.key() == [1])
  }

  @MainActor @Test func ofTwoPagesSideBySideOnlyTheOneUnderThePointTakesThePress() throws {
    let stage = try Stage(tab: nil)
    #expect(try stage.press(x: 200) == [0])
    #expect(try stage.press(x: 600) == [1])
    #expect(try stage.key(heldBy: 1) == [1])
  }

  @MainActor @Test func aCoveredPageTakesNoPressAndStillTheKeysItHolds() throws {
    let stage = try Stage(tab: nil, covered: true)
    #expect(try stage.press(x: 200) == [])
    #expect(try stage.key(heldBy: 0) == [0])
  }

  @MainActor @Test func aWebPaneWatchesTheTrackpadsGesturesAsWellAsPressesKeysAndScrolls() {
    for type: NSEvent.EventTypeMask in [
      .leftMouseDown, .rightMouseDown, .otherMouseDown, .keyDown, .scrollWheel, .magnify,
      .smartMagnify, .swipe,
    ] {
      #expect(WebPagePersonInput.watched.contains(type))
    }
    #expect(!WebPagePersonInput.watched.contains(.mouseMoved))
  }

  @MainActor @Test func anEditFromTheMenuBarIsThePagesThatHoldsTheKeyboard() throws {
    let stage = try Stage(tab: nil)
    try #require(stage.window.makeFirstResponder(stage.pages[1]))
    @MainActor func takers(_ action: Selector?, keyWindow: NSWindow?) -> [Int] {
      (0..<2).filter {
        WebPagePersonInput.takes(
          menuAction: action, page: stage.pages[$0], keyWindow: keyWindow)
      }
    }
    for action in [
      #selector(NSText.paste(_:)), #selector(NSTextView.pasteAsPlainText(_:)),
      #selector(NSText.cut(_:)), #selector(NSText.delete(_:)),
      #selector(NSApplication.orderFrontCharacterPalette(_:)), Selector(("startDictation:")),
    ] {
      #expect(takers(action, keyWindow: stage.window) == [1], "\(action)")
    }
    #expect(takers(#selector(NSText.copy(_:)), keyWindow: stage.window) == [])
    #expect(takers(nil, keyWindow: stage.window) == [])
    // Chosen while another window is in front, the item acts there.
    #expect(takers(#selector(NSText.paste(_:)), keyWindow: nil) == [])
  }

  /// The Mac's column of `contracts/vectors/person-input.json`.
  @MainActor @Test func whatTheMacCountsIsWhatTheSharedCasesSay() throws {
    let stage = try Stage(tab: nil)
    try #require(stage.window.makeFirstResponder(stage.pages[0]))
    let watched = WebPagePersonInput.watched
    @MainActor func counted(_ action: Selector) -> JsonValue {
      WebPagePersonInput.takes(menuAction: action, page: stage.pages[0], keyWindow: stage.window)
        ? .bool(true) : .string("gap")
    }
    let found: [String: JsonValue] = [
      "press": .bool(watched.isSuperset(of: [.leftMouseDown, .rightMouseDown, .otherMouseDown])),
      "scroll": .bool(watched.contains(.scrollWheel)),
      "key": .bool(watched.contains(.keyDown)),
      "gesture": .bool(watched.isSuperset(of: [.magnify, .smartMagnify, .swipe])),
      "pointerMove": .bool(watched.contains(.mouseMoved)),
      "menuBarEdit": counted(#selector(NSText.paste(_:))),
      "menuBarUndo": counted(Selector(("undo:"))),
      // Nothing of the rule hears these.
      "insertedText": .string("gap"),
      "drop": .string("gap"),
      // The pane's own controls, which its view notes.
      "paneControl": .bool(true),
      "address": .bool(true),
    ]
    let vector = try ContractVector.load("person-input")
    let cases = ContractVector.cases(vector, "inputs")
    #expect(cases.count == found.count)
    for entry in cases {
      try ContractVector.expectKeys(entry, ["input", "mac", "linux", "windows"], "an input")
      let input = try need(entry["input"].string, "input")
      let expected = try need(found[input], input)
      #expect(entry["mac"] == expected, "\(input)")
    }
  }

  @MainActor @Test func touchingAnotherPaneLeavesAPaneHandedBackWithTheAgent() throws {
    var handoffs = [WebControlHandoff(), WebControlHandoff()]
    for pane in 0..<2 { handoffs[pane].noteAgentDriving() }
    for pane in try Stage(tab: 1).press(x: 400) { handoffs[pane].noteHumanInput() }
    #expect(handoffs.map(\.humanHasControl) == [false, true])
    handoffs[1].handBack()
    for pane in try Stage(tab: 0).press(x: 400) { handoffs[pane].noteHumanInput() }
    #expect(handoffs.map(\.humanHasControl) == [true, false])
  }
#endif
