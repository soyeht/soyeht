import Foundation
import SoyehtProtocol
import SwiftUI
import Testing

@testable import SoyehtClient

#if os(macOS)
  import AppKit
#endif

// MARK: Keys

@Test func everyPaneActionHasItsOwnKeyOnTheMacAndTheOldAppsSymbolsAreKept() {
  let equivalents = PaneShortcut.allCases.map(\.keyEquivalent.character)
  #expect(Set(equivalents).count == PaneShortcut.allCases.count)
  #expect(PaneShortcut.splitRight.keyEquivalent.character == "|")
  #expect(PaneShortcut.splitDown.keyEquivalent.character == "_")
  #expect(PaneShortcut.focusLeft.keyEquivalent == .leftArrow)
  #expect(PaneShortcut.focusDown.keyEquivalent == .downArrow)
  #expect(PaneShortcut.nextPane.keyEquivalent.character == "}")
  #expect(PaneShortcut.nextWorkspace.keyEquivalent == .pageDown)
  #expect(PaneShortcut.previousWorkspace.keyEquivalent == .pageUp)
  #expect(PaneShortcut.modifiers == [.command, .shift])
}

@Test func onlyTheArrowsMoveTheFocusToward() {
  let directions = PaneShortcut.allCases.compactMap(\.focusDirection)
  #expect(directions == [.left, .right, .up, .down])
}

#if os(macOS)
  func chord(_ characters: String, _ flags: NSEvent.ModifierFlags) throws -> NSEvent {
    try #require(
      NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
        context: nil, characters: characters, charactersIgnoringModifiers: characters,
        isARepeat: false, keyCode: 0))
  }

  @Test func aTextViewKeepsOnlyCommandShiftWithAnArrow() throws {
    let left = "\u{F702}"
    #expect(try chord(left, [.command, .shift]).isPaneArrowChord)
    #expect(try chord("\u{F700}", [.command, .shift, .function]).isPaneArrowChord)
    #expect(try !chord(left, [.command]).isPaneArrowChord)
    #expect(try !chord(left, [.shift]).isPaneArrowChord)
    #expect(try !chord(left, [.command, .shift, .option]).isPaneArrowChord)
    #expect(try !chord(left, [.control, .shift]).isPaneArrowChord)
    #expect(try !chord("n", [.command, .shift]).isPaneArrowChord)
  }

  /// A window whose text view has the keyboard.
  @MainActor private func windowWithTextInFront() -> (NSWindow, NSTextView) {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled],
      backing: .buffered, defer: true)
    let text = NSTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
    window.contentView = text
    window.makeFirstResponder(text)
    return (window, text)
  }

  @MainActor @Test func aComposerThatHoldsTextKeepsTheArrowsAndAnEmptyOneGivesThemToThePanes()
    throws
  {
    let (window, text) = windowWithTextInFront()
    let left = try chord("\u{F702}", [.command, .shift])
    #expect(!NSApplication.textKeepsPaneArrow(left, in: window), "empty: the arrows are the panes'")
    text.string = "one two"
    text.setSelectedRange(NSRange(location: 7, length: 0))
    #expect(NSApplication.textKeepsPaneArrow(left, in: window))
    #expect(!NSApplication.textKeepsPaneArrow(try chord("n", [.command, .shift]), in: window))
    #expect(!NSApplication.textKeepsPaneArrow(nil, in: window))
    #expect(!NSApplication.textKeepsPaneArrow(left, in: nil))
  }

  /// A view that keeps its own history, as the code editor does: a `redo:` and no undo manager.
  @MainActor private final class OwnRedoView: NSView {
    var redone = 0
    override var acceptsFirstResponder: Bool { true }
    @objc func redo(_ sender: Any?) { redone += 1 }
  }

  @MainActor @Test func aResponderWithItsOwnRedoTakesIt() {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.titled],
      backing: .buffered, defer: true)
    let editor = OwnRedoView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
    let inner = NSView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
    editor.addSubview(inner)
    window.contentView = editor
    #expect(window.makeFirstResponder(editor))
    #expect(NSApplication.redo(in: window))
    #expect(editor.redone == 1)
    #expect(editor.undoManager?.canRedo != true, "it has nothing for the undo manager")
  }

  @MainActor @Test func redoIsATextsAndAnEmptyUndoStackLeavesTheKeyToZoom() {
    let (window, text) = windowWithTextInFront()
    text.allowsUndo = true
    #expect(!NSApplication.redo(in: window), "nothing was undone")
    let manager = text.undoManager
    manager?.groupsByEvent = false
    manager?.beginUndoGrouping()
    text.insertText("x", replacementRange: NSRange(location: 0, length: 0))
    manager?.endUndoGrouping()
    manager?.undo()
    #expect(text.string.isEmpty)
    #expect(NSApplication.redo(in: window))
    #expect(text.string == "x")
    #expect(!NSApplication.redo(in: window), "nothing left to redo")
    #expect(!NSApplication.redo(in: nil))
  }
#endif

// MARK: Focus vector

private func board(_ regions: JsonValue) throws -> PaneBoard {
  let placements = try (regions.array ?? []).map { region in
    PaneBoardPlacement(
      paneId: try #require(region["paneId"].string),
      rect: PaneLayoutRect(
        origin: PaneLayoutPoint(
          x: try #require(region["x"].double), y: try #require(region["y"].double)),
        size: PaneLayoutSize(
          width: try #require(region["width"].double),
          height: try #require(region["height"].double))))
  }
  return PaneBoard(
    placements: placements, tabs: nil, paneIds: placements.map(\.paneId),
    contentSize: PaneLayoutSize(width: 1000, height: 1000), keepsArrangement: true)
}

/// The cases of `contracts/vectors/pane-focus.json`, which the desktop client passes as well.
@Test func theArrowsMoveTheFocusAsTheDesktopDoes() throws {
  let cases = try #require(try ContractVector.load("pane-focus")["neighbor"].array)
  for entry in cases {
    let board = try board(entry["regions"])
    for step in try #require(entry["moves"].array) {
      let direction: PaneBoardDirection =
        switch step["toward"].string {
        case "left": .left
        case "right": .right
        case "up": .up
        default: .down
        }
      let from = try #require(step["from"].string)
      #expect(
        board.neighbor(of: from, toward: direction, shown: nil) == step["expected"].string,
        "\(entry["name"].string ?? ""): \(from) \(step["toward"].string ?? "")")
    }
  }
}
