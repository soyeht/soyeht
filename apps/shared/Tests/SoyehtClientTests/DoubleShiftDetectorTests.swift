import Foundation
import Testing

@testable import SoyehtClient

/// What the person does, one thing after another.
private enum Input {
  case shift(Bool)
  case command(Bool)
  /// The second Shift key goes down, or one of the two comes up: Shift is held before and after.
  case otherShift
  case key
  case wait(TimeInterval)

  static func tap(_ length: TimeInterval) -> [Input] {
    [.shift(true), .wait(length), .shift(false)]
  }
  static func letter(_ step: TimeInterval) -> [Input] { [.key, .wait(step), .key, .wait(step)] }
}

/// The places in `inputs` that open Search Everywhere.
private func opens(_ inputs: [Input]) -> [Int] {
  var (detector, time, opened) = (DoubleShiftDetector(window: 0.35), 100.0, [Int]())
  var (shift, command) = (false, false)
  for (place, input) in inputs.enumerated() {
    switch input {
    case .shift(let down): shift = down
    case .command(let down): command = down
    case .otherShift: break
    case .key:
      detector.otherInput()
      continue
    case .wait(let length):
      time += length
      continue
    }
    if detector.modifiersChanged(shift: shift, others: command, at: time) { opened.append(place) }
  }
  return opened
}

@Test(arguments: [0, 0.001, 0.01, 0.03, 0.08, 0.15, 0.3])
func capitalsNeverOpenSearchEverywhere(step: TimeInterval) {
  let capital: [Input] =
    [.shift(true), .wait(step)] + Input.letter(step) + [.shift(false), .wait(step)]
  // "A b C", each capital with a Shift press of its own, and "AC".
  #expect(opens(capital + Input.letter(step) * 3 + capital).isEmpty)
  #expect(opens(capital * 4).isEmpty)
  // A fast typist lets go of Shift before the letter.
  let rolled: [Input] = [
    .shift(true), .wait(step), .key, .wait(step), .shift(false), .wait(step), .key, .wait(step),
  ]
  #expect(opens(rolled * 4).isEmpty)
}

@Test(arguments: [0.01, 0.05, 0.15])
func aShortcutWithShiftNeverOpensIt(step: TimeInterval) {
  let shiftFirst: [Input] = [.shift(true), .wait(step), .command(true), .wait(step)]
  let commandFirst: [Input] = [.command(true), .wait(step), .shift(true), .wait(step)]
  let shiftLast: [Input] = [.command(false), .wait(step), .shift(false), .wait(step)]
  let commandLast: [Input] = [.shift(false), .wait(step), .command(false), .wait(step)]
  for before in [shiftFirst, commandFirst] {
    for after in [shiftLast, commandLast] {
      #expect(opens((before + Input.letter(step) + after) * 3).isEmpty)
      #expect(opens((before + after) * 3).isEmpty, "with no letter")
    }
  }
  #expect(
    opens(commandFirst + shiftLast + Input.tap(step)).isEmpty, "Shift held on after Command")
}

@Test func aHeldShiftIsNoTap() {
  #expect(opens(Input.tap(1) + [.wait(0.05)] + Input.tap(0.05)).isEmpty)
  #expect(opens(Input.tap(0.05) + [.wait(0.05)] + Input.tap(1)).isEmpty)
  // The other Shift key tapped once and twice while one is held, and the whole of it twice.
  let otherTap: [Input] = [.otherShift, .wait(0.05), .otherShift, .wait(0.05)]
  let start: [Input] = [.shift(true), .wait(0.05)]
  for taps in 1...2 {
    let held = start + otherTap * taps + [.shift(false), .wait(0.05)]
    #expect(opens(held).isEmpty)
    #expect(opens(held * 2).isEmpty)
  }
}

@Test func twoTapsInsideTheWindowOpenItOnce() {
  let pair = Input.tap(0.05) + [.wait(0.1)] + Input.tap(0.05)
  #expect(opens(pair) == [pair.count - 1], "as the second one ends")
  #expect(opens(pair + [.wait(0.05)] + Input.tap(0.05)) == [pair.count - 1], "a third is a first")
  #expect(opens(pair + [.wait(0.05)] + pair).count == 2)
  // What was typed before does not matter.
  #expect(opens(Input.letter(0.01) + pair).count == 1)
}

@Test func twoTapsOutsideTheWindowDoNot() {
  #expect(opens(Input.tap(0.05) + [.wait(0.31)] + Input.tap(0.05)).isEmpty)
  // The late one is the first of another pair.
  let late = Input.tap(0.05) + [.wait(0.5)] + Input.tap(0.05) + [.wait(0.1)] + Input.tap(0.05)
  #expect(opens(late) == [late.count - 1])
}

@Test func theWindowIncludesItsLastMoment() {
  /// Two taps: the length of the first, when the second goes down and when it comes up.
  func pair(_ up: TimeInterval, _ down: TimeInterval, _ end: TimeInterval) -> Bool {
    var detector = DoubleShiftDetector(window: 0.35)
    _ = detector.modifiersChanged(shift: true, others: false, at: 0)
    _ = detector.modifiersChanged(shift: false, others: false, at: up)
    _ = detector.modifiersChanged(shift: true, others: false, at: down)
    return detector.modifiersChanged(shift: false, others: false, at: end)
  }
  #expect(pair(0.1, 0.35, 0.4))
  #expect(!pair(0.1, (0.35).nextUp, 0.4))
  #expect(pair(0.35, 0.35, 0.4), "and a tap may last as long")
  #expect(!pair((0.35).nextUp, (0.35).nextUp, 0.4))
}

/// Command went down here and came up over Spotlight: its release is never seen.
@Test func aModifierReleasedElsewhereDoesNotSpoilTheNextPair() {
  var detector = DoubleShiftDetector(window: 0.35)
  func change(_ shift: Bool, _ others: Bool = false, at time: TimeInterval) -> Bool {
    detector.modifiersChanged(shift: shift, others: others, at: time)
  }
  #expect(!change(false, true, at: 0))
  #expect(!change(true, at: 5) && !change(false, at: 5.05) && !change(true, at: 5.1))
  #expect(change(false, at: 5.15))
}

@Test func somethingTypedBetweenTwoTapsEndsThePair() {
  let tap = Input.tap(0.02)
  #expect(opens(tap + Input.letter(0.01) + tap).isEmpty)
  #expect(opens(tap + [.command(true), .wait(0.01), .command(false)] + tap).isEmpty)
  #expect(opens([.command(true)] + tap + tap + [.command(false)]).isEmpty, "Command held")
}

private func * (inputs: [Input], times: Int) -> [Input] {
  Array(repeating: inputs, count: times).flatMap(\.self)
}

#if os(macOS)
  import AppKit

  /// As the window's monitor does: the detector reads each event, and the event goes on to what has the
  /// keyboard. Search Everywhere would take the keyboard as it opens.
  @MainActor @Test func everyLetterOfASentenceWithCapitalsReachesTheText() throws {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let (text, palette) = (NSTextView(), NSTextView())
    for view in [text, palette] { window.contentView?.addSubview(view) }
    window.makeFirstResponder(text)
    var (detector, time) = (DoubleShiftDetector(), 100.0)
    func send(
      _ type: NSEvent.EventType, _ key: String, _ flags: NSEvent.ModifierFlags, code: UInt16
    ) throws {
      time += 0.03
      let event = try #require(
        NSEvent.keyEvent(
          with: type, location: .zero, modifierFlags: flags, timestamp: time,
          windowNumber: window.windowNumber, context: nil, characters: key,
          charactersIgnoringModifiers: key, isARepeat: false, keyCode: code))
      if detector.receive(event) { window.makeFirstResponder(palette) }
      window.sendEvent(event)
    }
    let codes: [Character: UInt16] = ["A": 0, "b": 11, "C": 8, "d": 2, "e": 14, " ": 49]
    for letter in "A b C d e" {
      let flags: NSEvent.ModifierFlags = letter.isUppercase ? .shift : []
      let code = try #require(codes[letter])
      if letter.isUppercase { try send(.flagsChanged, "", .shift, code: 56) }
      try send(.keyDown, String(letter), flags, code: code)
      try send(.keyUp, String(letter), flags, code: code)
      if letter.isUppercase { try send(.flagsChanged, "", [], code: 56) }
    }
    #expect(text.string == "A b C d e")
    #expect(palette.string.isEmpty && window.firstResponder === text)
  }

  /// The window's events, as its monitor hands them on.
  @MainActor @Test func theWindowsEventsAreReadAsTheyCome() throws {
    var (detector, time) = (DoubleShiftDetector(window: 0.35), 100.0)
    func event(_ type: NSEvent.EventType, _ flags: NSEvent.ModifierFlags, code: UInt16 = 56) throws
      -> Bool
    {
      time += 0.04
      #expect(DoubleShiftDetector.events.contains(.init(type: type)))
      let event = try #require(
        NSEvent.keyEvent(
          with: type, location: .zero, modifierFlags: flags, timestamp: time, windowNumber: 0,
          context: nil, characters: type == .flagsChanged ? "" : "A",
          charactersIgnoringModifiers: type == .flagsChanged ? "" : "a", isARepeat: false,
          keyCode: code))
      return detector.receive(event)
    }
    func tap() throws -> [Bool] {
      [try event(.flagsChanged, .shift), try event(.flagsChanged, [])]
    }
    #expect(try tap() == [false, false])
    #expect(try tap() == [false, true])

    for _ in 0..<2 {
      #expect(try !event(.flagsChanged, .shift))
      #expect(try !event(.keyDown, .shift, code: 0))
      #expect(try !event(.keyUp, .shift, code: 0))
      #expect(try !event(.flagsChanged, []))
    }
    // Command-Shift-Z twice.
    for _ in 0..<2 {
      for flags: NSEvent.ModifierFlags in [.shift, [.shift, .command], .shift, []] {
        #expect(try !event(.flagsChanged, flags))
      }
    }
  }

  /// Feeds a detector events a moment apart.
  @MainActor private final class Events {
    var detector = DoubleShiftDetector(window: 0.35)
    var time = 100.0

    func flags(_ held: NSEvent.ModifierFlags) throws -> Bool {
      time += 0.02
      let event = NSEvent.keyEvent(
        with: .flagsChanged, location: .zero, modifierFlags: held, timestamp: time, windowNumber: 0,
        context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: 56
      )
      return detector.receive(try #require(event))
    }

    /// Whether a tap opens Search Everywhere, with `lock` on all the while.
    func tap(lock: NSEvent.ModifierFlags = []) throws -> Bool {
      let down = try flags(lock.union(.shift))
      return try flags(lock) || down
    }

    func click(_ type: NSEvent.EventType) throws {
      let event = NSEvent.mouseEvent(
        with: type, location: .zero, modifierFlags: .shift, timestamp: time, windowNumber: 0,
        context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
      #expect(DoubleShiftDetector.events.contains(.init(type: type)))
      let opened = detector.receive(try #require(event))
      #expect(!opened)
    }

    func scroll(momentum: CGMomentumScrollPhase) throws {
      let made = CGEvent(
        scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -4, wheel2: 0, wheel3: 0
      )
      made?.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
      made?.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(momentum.rawValue))
      let event = try #require(made.flatMap(NSEvent.init(cgEvent:)))
      #expect(DoubleShiftDetector.events.contains(.init(type: event.type)))
      #expect(event.momentumPhase.isEmpty == (momentum == .none))
      let opened = detector.receive(event)
      #expect(!opened)
    }
  }

  @MainActor
  @Test(arguments: [
    NSEvent.EventType.leftMouseDown, .rightMouseDown, .otherMouseDown,
  ])
  func aClickEndsAPair(button: NSEvent.EventType) throws {
    let events = Events()
    // Two Shift-clicks, then a click between two taps.
    for _ in 0..<2 {
      #expect(try !events.flags(.shift))
      try events.click(button)
      #expect(try !events.flags([]))
    }
    #expect(try !events.tap())
    try events.click(button)
    #expect(try !events.tap())
    #expect(try events.tap(), "with nothing between them")
  }

  @MainActor @Test func aScrollEndsAPairAndWhatGoesOnByItselfDoesNot() throws {
    let events = Events()
    // Shift held for two quick scrolls to the side.
    for _ in 0..<2 {
      #expect(try !events.flags(.shift))
      try events.scroll(momentum: .none)
      #expect(try !events.flags([]))
    }
    #expect(try !events.tap())
    try events.scroll(momentum: .begin)
    #expect(try events.tap())
  }

  @MainActor @Test(arguments: [NSEvent.ModifierFlags.option, .control, .function, .command])
  func anyOtherModifierEndsAPair(modifier: NSEvent.ModifierFlags) throws {
    let events = Events()
    #expect(try !events.tap())
    #expect(try !events.flags(modifier))
    #expect(try !events.flags([]))
    #expect(try !events.tap())
    #expect(try events.tap(), "with nothing between them")
    #expect(try !events.tap(lock: modifier))
    #expect(try !events.tap(lock: modifier), "held all the while")
  }

  @MainActor @Test func capsLockIsNoModifierThatIsHeld() throws {
    let events = Events()
    #expect(try !events.tap(lock: .capsLock))
    #expect(try events.tap(lock: .capsLock))
    // Its key pressed between two taps is a key like any other.
    #expect(try !events.tap())
    #expect(try !events.flags(.capsLock))
    #expect(try !events.tap(lock: .capsLock))
  }

  /// Command-Shift-Tab: both came up in the application it went to.
  @MainActor @Test func theApplicationComesBackWithNothingCounted() throws {
    let events = Events()
    #expect(try !events.flags(.shift))
    #expect(try !events.flags([.shift, .command]))
    events.detector.applicationActivated(holding: [])
    #expect(try !events.tap())
    #expect(try events.tap())
    // It comes back by the same keys, still held: letting them go is no tap.
    events.detector.applicationActivated(holding: [.shift, .command])
    #expect(try !events.flags(.shift))
    #expect(try !events.flags([]))
    #expect(try !events.tap())
    #expect(try events.tap())
  }
#endif
