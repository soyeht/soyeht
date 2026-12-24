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
    }

    var isPerson: Bool { input.isActive(buttonsDown: false) }

    func key(_ code: UInt16, in responder: NSView) throws {
      #expect(window.makeFirstResponder(responder))
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "",
        charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)
      watcher.saw(try #require(event))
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

  @MainActor @Test func aDragIsAScrollOnlyPastTheEdgeItStartedInside() throws {
    let panes = Panes()
    // Selecting text inside, and a drag that began in the pane beside it.
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    try panes.mouse(.leftMouseDragged, x: 200, y: 250)
    try panes.mouse(.leftMouseDown, x: 600, y: 200)
    try panes.mouse(.leftMouseDragged, x: 100, y: 500)
    #expect(!panes.isPerson)
    try panes.mouse(.leftMouseDown, x: 100, y: 200)
    try panes.mouse(.leftMouseDragged, x: 100, y: 450)
    #expect(panes.isPerson)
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
