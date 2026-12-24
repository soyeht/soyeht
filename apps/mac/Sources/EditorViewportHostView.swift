import AppKit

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
