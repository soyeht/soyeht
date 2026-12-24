#if os(macOS)
  import AppKit
  import SoyehtProtocol
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// Return and Escape on the paused sheet give the answer that changes nothing. The keys go through
  /// the sheet's window, with a composer that has the keyboard in the window under it: neither reaches
  /// the composer, and no release is sent.
  @MainActor @Suite struct TheKeysOfAPausedSheet {
    private final class Counts {
      var closed = 0
      var sent = 0
    }

    private struct Composer: View {
      @State private var text = "a draft"
      @FocusState private var focused: Bool
      let submit: () -> Void

      var body: some View {
        TextField("", text: $text).focused($focused).onSubmit(submit).onAppear { focused = true }
      }
    }

    private func window(_ view: some View) -> NSWindow {
      _ = NSApplication.shared
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 520, height: 200), styleMask: [.titled],
        backing: .buffered, defer: false)
      window.isReleasedWhenClosed = false
      window.contentView = NSHostingView(rootView: view)
      window.contentView?.layoutSubtreeIfNeeded()
      RunLoop.current.run(until: Date().addingTimeInterval(0.05))
      return window
    }

    private func press(_ character: String, _ keyCode: UInt16, in window: NSWindow) throws {
      let event = try #require(
        NSEvent.keyEvent(
          with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
          windowNumber: window.windowNumber, context: nil, characters: character,
          charactersIgnoringModifiers: character, isARepeat: false, keyCode: keyCode))
      window.sendEvent(event)
      RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    }

    @Test(arguments: [true, false])
    func returnAndEscapeCloseItAndReachNeitherTheComposerNorAnEngine(asks: Bool) async throws {
      try await LentFieldEditor.take()
      defer { LentFieldEditor.giveBack() }
      let rig = try scriptedRig(#"{"start": {"source": "committed", "target": "arrived"}}"#)
      let party = MoveParty(machine: rig.source, peer: MovePeer(engineId: "e1", name: "Mac"))
      let server = MovePeer(engineId: "e2", name: "server")
      let model = MoveSheetModel(
        paneId: "p", harness: "", source: party, computers: [.unreachable(server)],
        open: (0, "move-1"), ends: { _ in MoveEnds(reaches: !asks) },
        time: MoveClock(world: rig.world))
      model.askRelease()
      #expect((model.releaseQuestion != nil) == asks)
      let counts = Counts()
      let under = window(Composer { counts.sent += 1 })
      let sheet = window(
        VStack {
          MoveSheetCloseButton(enabled: model.sheet.canDismiss) { counts.closed += 1 }
          MovePausedPageView(model: model) { counts.closed += 1 }
        })
      defer {
        under.close()
        sheet.close()
      }
      #expect(under.firstResponder is NSTextView, "the composer has the keyboard of its window")
      try press("\r", 36, in: sheet)
      #expect(counts.closed == 1)
      try press("\u{1b}", 53, in: sheet)
      #expect(counts.closed == 2)
      #expect(counts.sent == 0 && rig.world.log.withLock { $0.isEmpty })
    }
  }
#endif
