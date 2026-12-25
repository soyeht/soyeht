#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// The text and the screenplay of the Mac without their looks: the view they are
  /// (`WritingScrollViewport`), with the text in a page view.
  private struct PagedPane: WritingScrollViewport {
    let client: EngineClient
    let view: EditorFileView
    let kind: WritingSurfaceKind

    @MainActor final class Coordinator: WritingTextDelegate, WritingViewportCoordinator {
      var parent: PagedPane
      let textView = HostFileTextView(usingTextLayoutManager: false)
      let caret = EditorCaretKeeper()
      var text = WritingViewportText()
      private var pageView: WritingPageView?

      var client: EngineClient { parent.client }
      var file: EditorFileView { parent.view }

      init(_ parent: PagedPane) { self.parent = parent }

      func makeScrollView() -> NSScrollView {
        let scroll = NSScrollView()
        pageView = WritingPageView(
          holding: textView, in: scroll, followsWidth: parent.kind == .text)
        textView.delegate = self
        listen()
        return scroll
      }

      func update(_ scrollView: NSScrollView) { redraw() }

      func takePalette() {}

      func redraw() { if let taken = takePage()?.selection { draw(taken) } }

      private func draw(_ selection: NSRange) {
        pageView?.replaceText {
          textView.string = text.source
          textView.setSelectedRange(text.clamped(selection))
        }
      }

      override func edit(_ range: NSRange, _ replacement: String) {
        guard let made = type(replacement, over: range) else { return }
        draw(NSRange(location: made.cursor, length: 0))
      }
    }
  }

  private struct PagedPaneStage: View {
    let client: EngineClient
    let kind: WritingSurfaceKind

    var body: some View {
      if let view = client.editorFiles["file-1"] {
        PagedPane(client: client, view: view, kind: kind).paneKeyboard(of: "pane-1", in: client)
      }
    }
  }

  /// The person selects the pane, as in the sidebar, and types without a click. The text is not the
  /// document of its scroll view, and has to be found all the same.
  @MainActor @Test(arguments: WritingSurfaceKind.allCases)
  func aWritingPaneInAPageViewTakesTheKeysWhenItIsSelected(kind: WritingSurfaceKind) async throws {
    let engine = try TextEngine("abc")
    let client = engine.client
    client.selectedPaneId = "pane-2"
    let window = hiddenWindow(width: 400, height: 300)
    defer { window.close() }
    let host = NSHostingView(rootView: PagedPaneStage(client: client, kind: kind))
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    #expect(!(window.firstResponder is HostFileTextView))

    client.selectedPaneId = "pane-1"
    try await until {
      host.layoutSubtreeIfNeeded()
      return window.firstResponder is HostFileTextView
    }
    try window.type("d")
    try await until { engine.isSettled }
    #expect(engine.text.count == 4 && engine.text.contains("d"))
  }
#endif
