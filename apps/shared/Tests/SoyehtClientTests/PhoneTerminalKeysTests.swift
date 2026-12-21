import Testing

@testable import SoyehtClient

@Test func everyPhoneTerminalKeyHasAFingerSizedPressArea() {
  for key in PhoneTerminalKey.all {
    #expect(key.pressSize.width >= 44, "\(key.id)")
    #expect(key.pressSize.height >= 44, "\(key.id)")
  }
  #expect(PaneInteriorMetrics.touchTarget == 44)
}

@Test func theFirstPhoneTerminalKeysAreEscapeControlTabAndTheArrows() {
  let ids = PhoneTerminalKey.scrolling.prefix(7).map(\.id)
  #expect(ids == ["escape", "control", "tab", "left", "down", "up", "right"])
  #expect(PhoneTerminalKey.scrolling[0].action == .bytes([0x1b]))
  #expect(PhoneTerminalKey.scrolling[2].action == .bytes([0x09]))
  #expect(PhoneTerminalKey.dismiss.action == .dismissKeyboard)
}

@Test func phoneTerminalKeysAreUniqueAndOnlyTheArrowsRepeat() {
  let ids = PhoneTerminalKey.all.map(\.id)
  #expect(Set(ids).count == ids.count)
  let repeating = PhoneTerminalKey.all.filter(\.repeats).map(\.id)
  #expect(repeating == ["left", "down", "up", "right"])
  #expect(PhoneTerminalKey.all.allSatisfy { !$0.label.isEmpty })
}

@Test func everyPhoneTerminalKeySendsTheBytesTheMacKeyboardSends() throws {
  func bytes(_ id: String, applicationCursor: Bool = false) -> [UInt8]? {
    PhoneTerminalKey.all.first { $0.id == id }?.sentBytes(applicationCursor: applicationCursor)
  }
  #expect(bytes("escape") == [0x1b])
  #expect(bytes("tab") == [0x09])
  // The arrows follow the terminal's cursor-key mode, as a full-screen program asks.
  #expect(bytes("up") == [0x1b, 0x5b, 0x41])
  #expect(bytes("down") == [0x1b, 0x5b, 0x42])
  #expect(bytes("right") == [0x1b, 0x5b, 0x43])
  #expect(bytes("left") == [0x1b, 0x5b, 0x44])
  #expect(bytes("up", applicationCursor: true) == [0x1b, 0x4f, 0x41])
  #expect(bytes("down", applicationCursor: true) == [0x1b, 0x4f, 0x42])
  #expect(bytes("right", applicationCursor: true) == [0x1b, 0x4f, 0x43])
  #expect(bytes("left", applicationCursor: true) == [0x1b, 0x4f, 0x44])
  // F1 to F10, in order (the terminal's own table: SS3 P to S, then the tilde sequences).
  let expected: [[UInt8]] = [
    [0x1b, 0x4f, 0x50], [0x1b, 0x4f, 0x51], [0x1b, 0x4f, 0x52], [0x1b, 0x4f, 0x53],
    [0x1b, 0x5b, 0x31, 0x35, 0x7e], [0x1b, 0x5b, 0x31, 0x37, 0x7e],
    [0x1b, 0x5b, 0x31, 0x38, 0x7e], [0x1b, 0x5b, 0x31, 0x39, 0x7e],
    [0x1b, 0x5b, 0x32, 0x30, 0x7e], [0x1b, 0x5b, 0x32, 0x31, 0x7e],
  ]
  for (index, sequence) in expected.enumerated() {
    #expect(bytes("f\(index + 1)") == sequence, "F\(index + 1)")
  }
}

@Test func theKeysThatSendNoBytesThemselvesChangeStateOrTypeText() throws {
  for id in ["control", "touch", "dismiss"] {
    let key = try #require(PhoneTerminalKey.all.first { $0.id == id })
    #expect(key.sentBytes(applicationCursor: false) == nil, "\(id)")
  }
  // A symbol goes through the terminal's text input, so it is typed as the keyboard would.
  let typed = PhoneTerminalKey.all.compactMap { key -> String? in
    if case .text(let text) = key.action { return text }
    return nil
  }
  #expect(typed == ["~", "|", "/", "-"])
}
