import SwiftUI

/// What the person chose to close, with the question they were asked: their answer is to that one,
/// whatever became of the pane while they read it.
public struct AskedClose {
  public let id: String
  public let question: CloseConfirmation

  public init(id: String, question: CloseConfirmation) {
    self.id = id
    self.question = question
  }
}

extension View {
  /// The question on screen can also go by itself: `PendingClose` says what the close becomes then.
  public func settlesClose(
    _ asked: Binding<AskedClose?>, now: PendingClose?,
    close: @escaping (String, CloseConfirmation?) -> Void
  ) -> some View {
    onChange(of: now) { _, now in
      var id = asked.wrappedValue?.id
      now?.settle(&id) { close($0, nil) }
      if id == nil { asked.wrappedValue = nil }
    }
  }
}
