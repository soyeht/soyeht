import Foundation
import SwiftUI

#if os(macOS)
  import AppKit
#endif

/// Whether a person is moving a transcript's scroll view right now.
///
/// The scroll view's offset cannot tell: SwiftUI's lazy stack estimates the height of the rows it
/// has not laid out and moves the offset by itself when it measures them, also at rest and with
/// the content unchanged. Read as a person's scroll, one such move released the pin and left the
/// answer under the composer. So the pin is released only while the person's own input is seen:
/// the scroll phase (a finger, on iOS and iPadOS), and on the Mac, where the phase misses a wheel
/// in lines, the scroller and the keyboard, the events and live-scroll notices themselves.
@MainActor final class TranscriptPersonInput {
  /// How long after an input the offset it moved is still the person's: a wheel notch and a page
  /// key are animated, and their reports come after the event.
  static let lingering: TimeInterval = 0.4

  private var lastInput: TimeInterval = -.infinity
  /// The scroll views a live scroll was heard to begin in and not yet to end in.
  private var liveScrolls: Set<ObjectIdentifier> = []
  private var holdsPointer = false

  func note(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    lastInput = now
  }

  /// A scroll the system tracks (a scroller being dragged, a gesture) began or ended.
  /// The end of one whose beginning was not heard is not of this transcript.
  func liveScroll(
    _ scroll: ObjectIdentifier, began: Bool,
    at now: TimeInterval = ProcessInfo.processInfo.systemUptime
  ) {
    if began {
      liveScrolls.insert(scroll)
    } else if liveScrolls.remove(scroll) == nil {
      return
    }
    note(at: now)
  }

  /// Nobody watches any more: an end that was not heard must not hold the pin released.
  func forget() {
    liveScrolls = []
    holdsPointer = false
  }

  /// The pointer holds the transcript still while the button stays down: dragging the scroller
  /// (tracked without events this can see) or dragging to select text while a reply streams in.
  func holdPointer(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    holdsPointer = true
    note(at: now)
  }

  func isActive(
    at now: TimeInterval = ProcessInfo.processInfo.systemUptime, buttonsDown: Bool
  ) -> Bool {
    if holdsPointer && !buttonsDown {
      holdsPointer = false
      note(at: now)
    }
    return holdsPointer || !liveScrolls.isEmpty || now - lastInput < Self.lingering
  }

  var isActiveNow: Bool {
    #if os(macOS)
      isActive(buttonsDown: NSEvent.pressedMouseButtons & 1 != 0)
    #else
      isActive(buttonsDown: false)
    #endif
  }
}

#if os(macOS)
  extension TranscriptPersonInput {
    /// Page Up, Page Down, Home and End, which move a scroll view and are not typing.
    static let pageKeys: Set<UInt16> = [116, 121, 115, 119]
    /// The up and down arrows: they move a scroll view only when a text field does not take them.
    static let arrowKeys: Set<UInt16> = [125, 126]

    static func keyScrolls(_ keyCode: UInt16, editingText: Bool) -> Bool {
      pageKeys.contains(keyCode) || (!editingText && arrowKeys.contains(keyCode))
    }
  }

  /// Lies under the transcript, as large as it is, and tells `input` what the person does there.
  struct TranscriptInputWatcher: NSViewRepresentable {
    let input: TranscriptPersonInput
    /// What scrolls by a page; none for a transcript that is lazy.
    let layout: AgentTranscriptLayout?
    let composerHasKeyboard: Bool

    func makeNSView(context: Context) -> TranscriptInputView { TranscriptInputView(input: input) }
    func updateNSView(_ view: TranscriptInputView, context: Context) {
      view.layout = layout
      view.composerHasKeyboard = composerHasKeyboard
    }
    static func dismantleNSView(_ view: TranscriptInputView, coordinator: ()) { view.stop() }
  }

  final class TranscriptInputView: MarkerNSView {
    private let input: TranscriptPersonInput
    private var monitor: Any?
    private var observers: [NSObjectProtocol] = []
    /// Whether the button went down in the transcript, so that a drag of it selects its text.
    private var selects = false
    /// The person types in this conversation's composer, which has no use for Page Up and Down.
    var composerHasKeyboard = false
    var layout: AgentTranscriptLayout?

    init(input: TranscriptPersonInput) {
      self.input = input
      super.init()
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      stop()
      guard window != nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(
        matching: [.scrollWheel, .leftMouseDown, .leftMouseDragged, .keyDown]
      ) { [weak self] event in
        self?.saw(event) == true ? nil : event
      }
      watch(NSScrollView.willStartLiveScrollNotification) { view, scroll in
        if view.isTranscript(scroll) {
          view.input.liveScroll(ObjectIdentifier(scroll), began: true)
        }
      }
      watch(NSScrollView.didLiveScrollNotification) { view, scroll in
        if view.isTranscript(scroll) { view.input.note() }
      }
      // Heard wherever the scroll view lies by now: it may have moved, or left the window.
      watch(NSScrollView.didEndLiveScrollNotification) { view, scroll in
        view.input.liveScroll(ObjectIdentifier(scroll), began: false)
      }
    }

    func stop() {
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
      observers.forEach(NotificationCenter.default.removeObserver)
      observers = []
      selects = false
      input.forget()
    }

    /// Whether `scroll` is the transcript's own scroll view, which lies exactly where this view
    /// does: a block that scrolls inside a row is not it, nor is another pane's.
    private func isTranscript(_ scroll: NSScrollView) -> Bool {
      guard scroll.window === window else { return false }
      let theirs = scroll.convert(scroll.bounds, to: nil)
      let ours = convert(bounds, to: nil)
      return abs(theirs.minX - ours.minX) < 2 && abs(theirs.minY - ours.minY) < 2
        && abs(theirs.width - ours.width) < 2 && abs(theirs.height - ours.height) < 2
    }

    /// Whether the keyboard is in the transcript, so that a key moves it.
    private func holdsKeyboard(_ responder: NSResponder?) -> Bool {
      var view = responder as? NSView
      while let current = view {
        if let scroll = current as? NSScrollView, isTranscript(scroll) { return true }
        view = current.superview
      }
      return false
    }

    private func watch(
      _ name: Notification.Name,
      _ tell: @escaping @MainActor (TranscriptInputView, NSScrollView) -> Void
    ) {
      observers.append(
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) {
          [weak self] notification in
          let scroll = notification.object as? NSScrollView
          // AppKit posts these on the main thread, where the scroll happens.
          MainActor.assumeIsolated {
            guard let self, let scroll else { return }
            tell(self, scroll)
          }
        })
    }

    /// Whether Page Up and Down are this transcript's: the person types in its composer, or clicked
    /// in it last and nothing else took the keyboard. A click on its text leaves the keyboard with
    /// the window or a view around the transcript; a terminal, an editor or a field is neither.
    /// None while something is over the panes: under a sheet the composer stays the first responder.
    private func takesPages(_ responder: NSResponder?) -> Bool {
      if isHiddenOrHasHiddenAncestor || window?.panesTakeKeys != true { return false }
      // An input method that is composing turns the pages of its own list.
      if (responder as? NSTextView)?.hasMarkedText() == true { return false }
      // The composer says late that it lost the keyboard: a pane selected since has it by then.
      if composerHasKeyboard { return responder is NSText && !(responder is any PaneKeyboardView) }
      if holdsKeyboard(responder) { return (responder as? NSText)?.isEditable != true }
      guard selects else { return false }
      return responder === window || (responder as? NSView).map(isDescendant(of:)) ?? false
    }

    /// Scrolls the transcript by a page; returns whether the key was one for that.
    private func page(_ event: NSEvent) -> Bool {
      let held: NSEvent.ModifierFlags = [.shift, .control, .option, .command]
      guard event.keyCode == 116 || event.keyCode == 121,
        event.modifierFlags.isDisjoint(with: held), takesPages(window?.firstResponder),
        let layout, layout.scroller.offset != nil
      else { return false }
      // First: the move can be reported before it returns.
      input.note()
      layout.page(up: event.keyCode == 116)
      return true
    }

    /// Tells `input` of the event; returns whether it was used up here.
    @discardableResult func saw(_ event: NSEvent) -> Bool {
      guard let window, event.window === window else { return false }
      if event.type == .keyDown {
        if page(event) { return true }
        guard holdsKeyboard(window.firstResponder) else { return false }
        let editing = window.firstResponder is NSText
        if TranscriptPersonInput.keyScrolls(event.keyCode, editingText: editing) { input.note() }
        return false
      }
      let point = convert(event.locationInWindow, from: nil)
      switch event.type {
      case .scrollWheel:
        if bounds.contains(point) && event.scrollingDeltaY != 0 { input.note() }
      case .leftMouseDown:
        selects = bounds.contains(point)
        guard selects else { return false }
        let hit = window.contentView?.superview?.hitTest(event.locationInWindow)
        if let scroll = (hit as? NSScroller)?.superview as? NSScrollView, isTranscript(scroll) {
          input.holdPointer()
        }
      // A drag that began in the transcript selects its text (or scrolls past an edge): hold the
      // transcript still until the button is let go so streaming chunks do not pull text away.
      case .leftMouseDragged:
        if selects { input.holdPointer() }
      default: break
      }
      return false
    }
  }
#endif
