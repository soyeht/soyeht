import SwiftUI

/// A control that opens a floating menu of `FloatingMenuRow`s in a popover under it, where the
/// system's own menu cannot draw the rows of proposal C (a second line, a check and no fill). The
/// rows get a closure that closes the popover. The Mac's composer chips use it; the iPhone and
/// iPad keep their system menus.
public struct FloatingMenuPopover<Label: View, Rows: View>: View {
  @State private var presented = false
  @ViewBuilder let label: Label
  @ViewBuilder let rows: (_ dismiss: @escaping () -> Void) -> Rows

  public init(
    @ViewBuilder label: () -> Label,
    @ViewBuilder rows: @escaping (_ dismiss: @escaping () -> Void) -> Rows
  ) {
    self.label = label()
    self.rows = rows
  }

  public var body: some View {
    Button {
      presented.toggle()
    } label: {
      label
    }
    .buttonStyle(.plain)
    .fixedSize()
    .popover(isPresented: $presented, arrowEdge: .top) {
      // The system frames the popover and casts its shadow: the surface draws only the face.
      FloatingMenu(casts: false) { rows { presented = false } }
    }
  }
}
