import SwiftUI

/// A control that opens a floating menu of `FloatingMenuChoice`s in a popover under it, where the
/// system's own menu cannot draw the rows of proposal C (a second line, a check and no fill). The
/// choices get a closure that closes the popover. The Mac's composer chips use it; the iPhone and
/// iPad keep their system menus.
public struct FloatingMenuPopover<Label: View>: View {
  @State private var presented = false
  @ViewBuilder let label: Label
  let choices: (_ dismiss: @escaping () -> Void) -> [FloatingMenuChoice]

  public init(
    @ViewBuilder label: () -> Label,
    choices: @escaping (_ dismiss: @escaping () -> Void) -> [FloatingMenuChoice]
  ) {
    self.label = label()
    self.choices = choices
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
      FloatingMenu(casts: false, choices: choices { presented = false })
        .ignoresStrayKeys()
    }
    .returnsFocusToComposer(whenClosed: presented)
  }
}
