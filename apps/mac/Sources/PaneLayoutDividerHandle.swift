import AppKit
import SoyehtClient
import SwiftUI

/// The hit area between two sibling panes: drag to resize, double-click to equalize.
struct PaneLayoutDividerHandle: View {
  let axis: PaneLayoutAxis
  let accessibilityID: String
  let onChanged: (CGSize) -> Void
  let onEnded: () -> Void
  let onDoubleClick: () -> Void
  @State private var cursorIsActive = false

  var body: some View {
    Color.clear
      .contentShape(Rectangle())
      .gesture(
        DragGesture(minimumDistance: 2, coordinateSpace: .global)
          .onChanged { onChanged($0.translation) }
          .onEnded { _ in onEnded() }
      )
      .onTapGesture(count: 2, perform: onDoubleClick)
      .onHover { inside in
        guard inside != cursorIsActive else { return }
        cursorIsActive = inside
        if inside {
          resizeCursor.push()
        } else {
          NSCursor.pop()
        }
      }
      .onDisappear {
        if cursorIsActive {
          NSCursor.pop()
          cursorIsActive = false
        }
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(axis == .horizontal ? "Resize columns" : "Resize rows")
      .accessibilityAction(named: "Equalize panes", onDoubleClick)
      .accessibilityAdjustableAction { direction in
        let step = CGFloat(PaneLayoutSpacing.paneGap)
        let delta: CGFloat
        switch direction {
        case .increment: delta = step
        case .decrement: delta = -step
        @unknown default: return
        }
        onChanged(
          axis == .horizontal ? CGSize(width: delta, height: 0) : CGSize(width: 0, height: delta))
        onEnded()
      }
      .accessibilityIdentifier(accessibilityID)
  }

  private var resizeCursor: NSCursor {
    axis == .horizontal ? .resizeLeftRight : .resizeUpDown
  }
}
