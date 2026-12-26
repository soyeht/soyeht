import AppKit
import SwiftUI

/// The scroll view of the text and, beside it, the gutter of its lines.
@MainActor final class EditorViewportHostView: NSView {
  let scrollView: NSScrollView
  let gutter: EditorLineGutter

  init(scrollView: NSScrollView, gutter: EditorLineGutter) {
    self.scrollView = scrollView
    self.gutter = gutter
    super.init(frame: .zero)
    wantsLayer = true
    layer?.masksToBounds = true
    scrollView.translatesAutoresizingMaskIntoConstraints = false
    gutter.translatesAutoresizingMaskIntoConstraints = false
    addSubview(gutter)
    addSubview(scrollView)
    NSLayoutConstraint.activate([
      gutter.leadingAnchor.constraint(equalTo: leadingAnchor),
      gutter.topAnchor.constraint(equalTo: topAnchor),
      gutter.bottomAnchor.constraint(equalTo: bottomAnchor),
      gutter.widthConstraint,
      scrollView.leadingAnchor.constraint(equalTo: gutter.trailingAnchor),
      scrollView.trailingAnchor.constraint(equalTo: trailingAnchor),
      scrollView.topAnchor.constraint(equalTo: topAnchor),
      scrollView.bottomAnchor.constraint(equalTo: bottomAnchor),
    ])
  }

  required init?(coder: NSCoder) {
    nil
  }
}

extension NSScrollView {
  /// The scroll view of the code, which says when it is scrolled or gets another size.
  @MainActor static func editorScrollView(holding textView: NSTextView) -> NSScrollView {
    let scroll = NSScrollView()
    scroll.drawsBackground = true
    scroll.backgroundColor = NSColor(MacTheme.face)
    scroll.hasVerticalScroller = true
    scroll.hasHorizontalScroller = true
    scroll.autohidesScrollers = true
    scroll.borderType = .noBorder
    scroll.documentView = textView
    scroll.contentView.postsBoundsChangedNotifications = true
    scroll.contentView.postsFrameChangedNotifications = true
    return scroll
  }
}
