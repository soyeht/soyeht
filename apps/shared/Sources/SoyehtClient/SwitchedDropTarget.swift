import SwiftUI
import UniformTypeIdentifiers

extension View {
  /// A drop target that takes nothing while `delegate` is nil. It stays in the view tree then:
  /// `if let delegate { onDrop(...) } else { self }` is another place of the tree for each answer,
  /// so turning it on or off would make the whole view anew, with its caret and keyboard gone.
  public func dropTarget(of types: [UTType], delegate: (any DropDelegate)?) -> some View {
    onDrop(of: types, delegate: SwitchedDropDelegate(delegate: delegate))
  }
}

private struct SwitchedDropDelegate: DropDelegate {
  let delegate: (any DropDelegate)?

  func validateDrop(info: DropInfo) -> Bool { delegate?.validateDrop(info: info) ?? false }
  func dropEntered(info: DropInfo) { delegate?.dropEntered(info: info) }
  func dropUpdated(info: DropInfo) -> DropProposal? {
    guard let delegate else { return DropProposal(operation: .cancel) }
    return delegate.dropUpdated(info: info)
  }
  func dropExited(info: DropInfo) { delegate?.dropExited(info: info) }
  func performDrop(info: DropInfo) -> Bool { delegate?.performDrop(info: info) ?? false }
}
