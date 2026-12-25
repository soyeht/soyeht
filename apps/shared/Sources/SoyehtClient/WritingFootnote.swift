import SwiftUI

extension View {
  /// The line under the page of a writing pane. It wraps, so none of it is cut in a narrow pane or
  /// with large text, and tells in `height` how much it takes from the page.
  public func writingFootnote(height: Binding<Double>) -> some View {
    multilineTextAlignment(.center)
      .padding(PaneLayoutContentMetrics.paneCardInset)
      .frame(maxWidth: .infinity, minHeight: WritingChromeMetrics.standard.headerHeight)
      // Last: a frame with only a least height takes the height it is offered, not its rows'.
      .fixedSize(horizontal: false, vertical: true)
      .onGeometryChange(for: Double.self) {
        Double($0.size.height)
      } action: {
        height.wrappedValue = $0
      }
  }
}
