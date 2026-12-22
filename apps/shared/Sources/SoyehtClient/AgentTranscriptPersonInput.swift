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
  private var liveScrolls = 0
  private var holdsScroller = false

  func note(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    lastInput = now
  }

  /// A scroll the system tracks (a scroller being dragged, a gesture) began or ended.
  func liveScroll(began: Bool, at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    liveScrolls = max(0, liveScrolls + (began ? 1 : -1))
    note(at: now)
  }

  /// The scroller was pressed: the drag that follows is tracked without events this can see.
  func holdScroller(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
    holdsScroller = true
    note(at: now)
  }

  func isActive(
    at now: TimeInterval = ProcessInfo.processInfo.systemUptime, buttonsDown: Bool
  ) -> Bool {
    if holdsScroller && !buttonsDown {
      holdsScroller = false
      note(at: now)
    }
    return holdsScroller || liveScrolls > 0 || now - lastInput < Self.lingering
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

    func makeNSView(context: Context) -> TranscriptInputView { TranscriptInputView(input: input) }
    func updateNSView(_ view: TranscriptInputView, context: Context) {}
    static func dismantleNSView(_ view: TranscriptInputView, coordinator: ()) { view.stop() }
  }

  final class TranscriptInputView: NSView {
    private let input: TranscriptPersonInput
    private var monitor: Any?
    private var observers: [NSObjectProtocol] = []

    init(input: TranscriptPersonInput) {
      self.input = input
      super.init(frame: .zero)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      stop()
      guard window != nil else { return }
      monitor = NSEvent.addLocalMonitorForEvents(
        matching: [.scrollWheel, .leftMouseDown, .leftMouseDragged, .keyDown]
      ) { [weak self] event in
        self?.saw(event)
        return event
      }
      watch(NSScrollView.willStartLiveScrollNotification) { $0.liveScroll(began: true) }
      watch(NSScrollView.didLiveScrollNotification) { $0.note() }
      watch(NSScrollView.didEndLiveScrollNotification) { $0.liveScroll(began: false) }
    }

    func stop() {
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
      observers.forEach(NotificationCenter.default.removeObserver)
      observers = []
    }

    /// Hears a live scroll of a scroll view that lies where this view does.
    private func watch(
      _ name: Notification.Name, _ tell: @escaping @MainActor (TranscriptPersonInput) -> Void
    ) {
      observers.append(
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) {
          [weak self] notification in
          let scroll = notification.object as? NSScrollView
          // AppKit posts these on the main thread, where the scroll happens.
          MainActor.assumeIsolated {
            guard let self, let scroll, scroll.window === self.window,
              scroll.convert(scroll.bounds, to: nil).intersects(self.convert(self.bounds, to: nil))
            else { return }
            tell(self.input)
          }
        })
    }

    private func saw(_ event: NSEvent) {
      guard let window, event.window === window else { return }
      if event.type == .keyDown {
        let editing = window.firstResponder is NSText
        if TranscriptPersonInput.keyScrolls(event.keyCode, editingText: editing) { input.note() }
        return
      }
      guard bounds.contains(convert(event.locationInWindow, from: nil)) else { return }
      switch event.type {
      case .scrollWheel:
        if event.scrollingDeltaY != 0 { input.note() }
      case .leftMouseDown:
        let hit = window.contentView?.superview?.hitTest(event.locationInWindow)
        if hit is NSScroller { input.holdScroller() }
      // A selection dragged past an edge scrolls the transcript with it.
      case .leftMouseDragged: input.note()
      default: break
      }
    }
  }
#endif
