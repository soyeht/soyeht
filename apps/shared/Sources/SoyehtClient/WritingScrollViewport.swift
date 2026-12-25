#if os(macOS)
  import AppKit
  import SwiftUI

  /// What a writing text viewport's coordinator does for its scroll view.
  @MainActor public protocol WritingViewportCoordinator: WritingTextCoordinator
  where TextView: HostFileTextView {
    associatedtype Parent
    init(_ parent: Parent)
    var parent: Parent { get set }
    func makeScrollView() -> NSScrollView
    func update(_ scrollView: NSScrollView)
  }

  /// A writing text viewport: a scroll view of text that its coordinator keeps in step with the
  /// document, and that tells the coordinator when it scrolls.
  public protocol WritingScrollViewport: NSViewRepresentable
  where
    NSViewType == NSScrollView, Coordinator: WritingViewportCoordinator,
    Coordinator.Parent == Self
  {}

  extension WritingScrollViewport {
    public func makeCoordinator() -> Coordinator { Coordinator(self) }

    public func makeNSView(context: Context) -> NSScrollView {
      context.coordinator.makeScrollView()
    }

    public func updateNSView(_ scrollView: NSScrollView, context: Context) {
      context.coordinator.parent = self
      context.coordinator.update(scrollView)
      context.coordinator.takeKeyboard(context.environment.paneKeyboard)
    }

    public static func dismantleNSView(_ scrollView: NSScrollView, coordinator: Coordinator) {
      NotificationCenter.default.removeObserver(
        coordinator, name: NSView.boundsDidChangeNotification, object: scrollView.contentView)
    }
  }
#endif
