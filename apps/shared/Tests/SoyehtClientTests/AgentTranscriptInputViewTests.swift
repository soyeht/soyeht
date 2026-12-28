#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  /// The transcript's scroll view with its watcher under it, and another pane's scroll view
  /// beside it, in a window that is never put on screen. Events are handed to the watcher as
  /// its monitor would: nothing is posted to the system.
  @MainActor private struct Panes {
    let input = TranscriptPersonInput()
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 800, height: 400), styleMask: .borderless,
      backing: .buffered, defer: false)
    let transcript = NSScrollView(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
    let terminal = NSScrollView(frame: CGRect(x: 400, y: 0, width: 400, height: 400))
    let inTranscript = Keyboard(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    let inTerminal = Keyboard(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
    let watcher: TranscriptInputView
    let layout = AgentTranscriptLayout()

    final class Keyboard: NSView {
      override var acceptsFirstResponder: Bool { true }
    }

    init() {
      watcher = TranscriptInputView(input: input)
      watcher.frame = transcript.frame
      let content = NSView(frame: CGRect(x: 0, y: 0, width: 800, height: 400))
      transcript.documentView = inTranscript
      terminal.documentView = inTerminal
      content.addSubview(watcher)
      content.addSubview(transcript)
      content.addSubview(terminal)
      window.contentView = content
      layout.scroller.marker = inTranscript
      watcher.layout = layout
    }

    var isPerson: Bool { input.isActive(buttonsDown: false) }

    @discardableResult func key(_ code: UInt16, in responder: NSResponder) throws -> Bool {
      #expect(window.makeFirstResponder(responder))
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "",
        charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)
      return watcher.saw(try #require(event))
    }

    /// Makes the transcript five pages long, in its middle; returns where that is.
    func inTheMiddle() -> CGFloat {
      inTranscript.setFrameSize(NSSize(width: 400, height: 2000))
      transcript.contentView.scroll(to: NSPoint(x: 0, y: 800))
      return transcript.contentView.bounds.minY
    }

    func mouse(_ type: NSEvent.EventType, x: CGFloat, y: CGFloat) throws {
      let event = NSEvent.mouseEvent(
        with: type, location: CGPoint(x: x, y: y), modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
        pressure: 1)
      watcher.saw(try #require(event))
    }

    func live(_ name: NSNotification.Name, in scroll: NSScrollView) {
      NotificationCenter.default.post(name: name, object: scroll)
    }
  }

  @MainActor @Test func anArrowKeyInATerminalBesideTheTranscriptIsNotAScrollOfIt() throws {
    let panes = Panes()
    try panes.key(126, in: panes.inTerminal)
    try panes.key(116, in: panes.inTerminal)
    #expect(!panes.isPerson)
    try panes.key(126, in: panes.inTranscript)
    #expect(panes.isPerson)
  }

  /// From the composer, and after a click in the transcript that left the keyboard with the window.
  @MainActor @Test(arguments: [true, false])
  func aPageKeyMovesTheTranscriptOfThePersonsConversation(composing: Bool) throws {
    let panes = Panes()
    let composer = NSTextView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
    panes.window.contentView?.addSubview(composer)
    panes.watcher.composerHasKeyboard = composing
    if !composing { try panes.mouse(.leftMouseDown, x: 100, y: 200) }
    let responder: NSResponder = composing ? composer : panes.window
    let from = panes.inTheMiddle()
    let page = panes.transcript.frame.height - panes.transcript.verticalPageScroll
    #expect(try panes.key(121, in: responder))
    #expect(panes.isPerson)
    #expect(panes.transcript.contentView.bounds.minY == from + page)
    #expect(try panes.key(116, in: responder))
    #expect(panes.transcript.contentView.bounds.minY == from)
    // Any other key is the composer's, and so is a page of an input method's list.
    #expect(try !panes.key(126, in: responder))
    guard composing else { return }
    composer.setMarkedText(
      "ni", selectedRange: NSRange(location: 2, length: 0),
      replacementRange: NSRange(location: 0, length: 0))
    try #require(composer.hasMarkedText())
    #expect(try !panes.key(121, in: composer))
  }

  /// The person clicked in the transcript, and then went to type somewhere else.
  @MainActor @Test func aPageKeyInATerminalOrAnotherFieldIsNotTheTranscripts() throws {
    let panes = Panes()
    let field = NSTextView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
    panes.window.contentView?.addSubview(field)
    let from = panes.inTheMiddle()
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    #expect(try !panes.key(121, in: panes.inTerminal))
    #expect(try !panes.key(121, in: field))
    // A click in the pane beside it, which leaves the keyboard with the window.
    try panes.mouse(.leftMouseDown, x: 600, y: 200)
    #expect(try !panes.key(121, in: panes.window))
    #expect(panes.transcript.contentView.bounds.minY == from && !panes.isPerson)
  }

  /// The person went from the composer to the text of another pane, which has the keyboard in the
  /// same step; the composer is not told yet.
  @MainActor @Test func aPageKeyInTheTextOfAnotherPaneIsNotTheTranscriptsOfTheOneLeft() throws {
    let panes = Panes()
    let text = HostFileTextView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
    panes.window.contentView?.addSubview(text)
    panes.watcher.composerHasKeyboard = true
    let from = panes.inTheMiddle()
    #expect(try !panes.key(121, in: text))
    #expect(panes.transcript.contentView.bounds.minY == from && !panes.isPerson)
  }

  /// The rule of every key of a pane: under a sheet or with an overlay up it is not the pane's,
  /// though the composer may still be the window's first responder.
  @MainActor @Test(arguments: [nil] + WindowOverlay.allCases.map(Optional.some))
  func aPageKeyWithACoverUpIsNotTheTranscripts(overlay: WindowOverlay?) throws {
    let panes = Panes()
    let composer = NSTextView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
    panes.window.contentView?.addSubview(composer)
    panes.watcher.composerHasKeyboard = true
    let (menu, view) = (PaneMenuAvailability(), UUID())
    OverlayKeyboardView.rules.setObject(menu, forKey: panes.window)
    var facts = PaneWindowFacts(destination: .agents)
    menu.report(facts, by: view)
    let from = panes.inTheMiddle()
    if let overlay {
      #expect(menu.open(overlay))
    } else {
      facts.closingPane = true
      menu.report(facts, by: view)
    }
    #expect(try !panes.key(121, in: composer))
    #expect(panes.transcript.contentView.bounds.minY == from && !panes.isPerson)
    if let overlay {
      menu.close(overlay)
    } else {
      facts.closingPane = false
      menu.report(facts, by: view)
    }
    #expect(try panes.key(121, in: composer))
    #expect(panes.transcript.contentView.bounds.minY > from)
  }

  @MainActor @Test func aDragThatBeganInTheTranscriptHoldsUntilReleaseAndAClickDoesNot() throws {
    let panes = Panes()
    // A click alone in the transcript, and a drag that began in the pane beside it, do not hold.
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    #expect(!panes.input.isActive(buttonsDown: true))
    try panes.mouse(.leftMouseDown, x: 600, y: 200)
    try panes.mouse(.leftMouseDragged, x: 100, y: 500)
    #expect(!panes.input.isActive(buttonsDown: true))
    // Selecting text inside holds while the button is down, and lets go after release.
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    try panes.mouse(.leftMouseDragged, x: 200, y: 250)
    #expect(panes.input.isActive(at: .greatestFiniteMagnitude, buttonsDown: true))
    #expect(panes.input.isActive(at: 100, buttonsDown: false))
    #expect(!panes.input.isActive(at: 101, buttonsDown: false))
    // Leaving the window gives the hold back.
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    try panes.mouse(.leftMouseDragged, x: 100, y: 450)
    panes.watcher.removeFromSuperview()
    #expect(!panes.input.isActive(at: .greatestFiniteMagnitude, buttonsDown: true))
  }

  @MainActor @Test func onlyTheTranscriptsOwnLiveScrollCountsAndNoneIsLeftHanging() {
    let panes = Panes()
    let block = NSScrollView(frame: CGRect(x: 20, y: 20, width: 200, height: 50))
    panes.window.contentView?.addSubview(block)
    panes.live(NSScrollView.willStartLiveScrollNotification, in: block)
    panes.live(NSScrollView.didLiveScrollNotification, in: panes.terminal)
    #expect(!panes.isPerson)
    panes.live(NSScrollView.willStartLiveScrollNotification, in: panes.transcript)
    #expect(panes.isPerson)
    // The watcher leaves the window before the scroll ends.
    panes.watcher.removeFromSuperview()
    #expect(!panes.input.isActive(at: .greatestFiniteMagnitude, buttonsDown: false))
  }
#endif
