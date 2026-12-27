import SwiftUI
import Testing

@testable import SoyehtClient

/// The composer field forgets the caret of a sent prompt: sending clears the text while the field
/// still holds the old caret, and SwiftUI stops the app on an index past the end of the text.
@MainActor struct AgentComposerCaretTests {
  @Test func aClearedPromptForgetsTheCaretOfTheSentText() {
    guard #available(macOS 15, iOS 18, *) else { return }
    let caret = AgentComposerCaret()
    caret.place(at: 11, in: "hello world")
    #expect(caret.selection(in: "") == nil)
    #expect(caret.selection(in: "h") == nil)
  }

  @Test func aCaretInsideTheTextIsKept() throws {
    guard #available(macOS 15, iOS 18, *) else { return }
    let caret = AgentComposerCaret()
    let text = "hello world"
    caret.place(at: 5, in: text)
    #expect(caret.offset(in: text) == 5)
    let selection = try #require(caret.selection(in: text))
    guard case .selection(let range) = selection.indices else {
      Issue.record("expected one range")
      return
    }
    #expect(text.distance(from: text.startIndex, to: range.upperBound) == 5)
  }

  @Test func noCaretReadsAsNone() {
    guard #available(macOS 15, iOS 18, *) else { return }
    #expect(AgentComposerCaret().selection(in: "text") == nil)
  }

  #if os(macOS)
    /// SwiftUI gives a composer the places of other texts too, and one can fit in its draft. The
    /// place kept is the one of its own field: as it is, or as it was before a field elsewhere in the
    /// window, such as the palette's, got the keyboard.
    @Test(arguments: [false, true])
    func aPlaceOfAnotherTextIsNotTheOneKept(leftFirst: Bool) throws {
      guard #available(macOS 15, *) else { return }
      let (window, own, other, caret) = try fields(typing: true)
      defer { window.close() }
      try #require(own.currentEditor()).selectedRange = NSRange(location: 3, length: 0)
      let foreign = TextSelection(insertionPoint: draft.endIndex)
      caret.take(foreign, in: draft)
      if leftFirst {
        #expect(window.makeFirstResponder(other))
        try #require(other.currentEditor()).selectedRange = NSRange(location: 4, length: 0)
        caret.take(foreign, in: draft)
      }
      caret.keep(in: draft)
      #expect(caret.takeKept() == 2)
    }

    /// The composer has the keyboard back, and the person goes on before SwiftUI has drawn its
    /// cursor: the field, which selected its text as it took the keyboard, says the end. `late`: it
    /// took the keyboard after the place was given back. `aTurn`: a turn of the main queue passes.
    @Test(arguments: [false, true], [false, true])
    func aPlaceJustGivenBackIsTheOneKept(late: Bool, aTurn: Bool) async throws {
      let (window, own, _, caret) = try fields()
      defer { window.close() }
      let place = NSRange(location: 3, length: 0)
      if !late { #expect(window.makeFirstResponder(own)) }
      caret.giveBack(2, in: draft)
      if late {
        #expect(window.makeFirstResponder(own))
      } else {
        #expect(own.currentEditor()?.selectedRange == place, "the next key goes there")
      }
      try #require(own.currentEditor()).selectedRange = NSRange(location: 5, length: 0)
      if #available(macOS 15, *) {
        caret.take(TextSelection(insertionPoint: draft.endIndex), in: draft)
        #expect(caret.offset(in: draft) == 2)
        #expect(caret.selection(in: draft) == selection(at: 2))
      }
      if aTurn {
        await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
        #expect(own.currentEditor()?.selectedRange == place)
      }
      caret.keep(in: draft)
      #expect(caret.takeKept() == 2)
    }

    /// The person typed before that turn, or moves the cursor after it: the cursor stays theirs.
    @Test(arguments: [(true, false), (true, true), (false, true)])
    func aPlaceGivenBackMovesNoCursorOfThePerson(typed: Bool, aTurn: Bool) async throws {
      let (window, own, _, caret) = try fields(typing: true)
      defer { window.close() }
      caret.giveBack(2, in: draft)
      let editor = try #require(own.currentEditor())
      if typed { editor.insertText("x") }
      if aTurn {
        await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
      }
      if !typed { editor.selectedRange = NSRange(location: 5, length: 0) }
      let text = typed ? "a\u{1F44D}xcd" : draft
      #expect(editor.string == text)
      caret.keep(in: text)
      #expect(caret.takeKept() == (typed ? 3 : 4))
    }

    /// The place of another text comes once the one given back is settled, and again while the field
    /// has no keyboard. SwiftUI is handed the composer's own to draw, both times.
    @Test func aPlaceOfAnotherTextIsNotDrawn() async throws {
      guard #available(macOS 15, *) else { return }
      let (window, own, other, caret) = try fields(typing: true)
      defer { window.close() }
      caret.giveBack(2, in: draft)
      await withCheckedContinuation { turn in DispatchQueue.main.async { turn.resume() } }
      let foreign = TextSelection(insertionPoint: draft.endIndex)
      for field in [own, other] {
        if field === other { #expect(window.makeFirstResponder(other)) }
        caret.take(foreign, in: draft)
        #expect(caret.offset(in: draft) == 2, "\(field === own)")
        #expect(caret.selection(in: draft) == selection(at: 2), "\(field === own)")
      }
    }

    /// The person moves the cursor, selects, and types a key that is not in the draft yet.
    @Test func aPlaceOfItsOwnFieldIsTaken() throws {
      guard #available(macOS 15, *) else { return }
      let (window, own, _, caret) = try fields(typing: true)
      defer { window.close() }
      let editor = try #require(own.currentEditor())
      caret.place(at: 2, in: draft)
      editor.selectedRange = NSRange(location: 4, length: 0)
      caret.take(selection(at: 3), in: draft)
      #expect(caret.offset(in: draft) == 3)
      #expect(caret.selection(in: draft) == selection(at: 3))

      editor.selectedRange = NSRange(location: 1, length: 3)
      let selected = draft.index(after: draft.startIndex)..<draft.index(before: draft.endIndex)
      caret.take(nil, in: draft)
      #expect(caret.selection(in: draft)?.indices == .selection(selected))

      editor.selectedRange = NSRange(location: 5, length: 0)
      editor.insertText("x")
      let said = TextSelection(insertionPoint: editor.string.endIndex)
      caret.take(said, in: draft)
      #expect(caret.selection(in: draft) == said)
      #expect(caret.offset(in: editor.string) == 5)
    }

    /// Dictation goes on at the end of a draft that came after a prompt was sent, while another field
    /// has the keyboard, and not where the cursor was in what was sent.
    @Test func aSentPromptLeavesNoPlaceForTheNextDraft() throws {
      guard #available(macOS 15, *) else { return }
      let (window, own, other, caret) = try fields(typing: true)
      defer { window.close() }
      try #require(own.currentEditor()).selectedRange = NSRange(location: 1, length: 0)
      caret.take(selection(at: 1), in: draft)
      #expect(window.makeFirstResponder(other))
      #expect(caret.offset(in: draft) == 1)

      #expect(caret.selection(in: "") == nil)
      #expect(caret.offset(in: draft) == nil)
    }

    /// However long the app was busy, a composer that has the keyboard because it was asked to is
    /// known by its text, all selected; a click once the wait is over keeps the cursor it put.
    @Test func aComposerThatTakesTheKeyboardAfterTheWaitIsStillTheOneAsked() throws {
      let (window, own, _, caret) = try fields()
      defer { window.close() }
      #expect(!caret.selectsAll)
      var returning = ComposerReturn()
      var answers = [returning.took(wholeDraftSelected: true, hasPlacedCursor: false)]
      #expect(answers == [false], "nothing was asked")

      let first = returning.ask()
      answers = [returning.took(wholeDraftSelected: false, hasPlacedCursor: false)]
      let second = returning.ask()
      returning.waited(for: first)
      answers.append(returning.took(wholeDraftSelected: false, hasPlacedCursor: false))
      #expect(answers == [true, true], "the wait of the first is not the second's")

      returning.waited(for: second)
      returning.waited(for: returning.ask())
      #expect(window.makeFirstResponder(own))
      answers = (0..<2).map { _ in
        returning.took(wholeDraftSelected: caret.selectsAll, hasPlacedCursor: caret.hasPlacedCursor)
      }
      #expect(answers == [true, false], "it is answered once")

      returning.waited(for: returning.ask())
      try #require(own.currentEditor()).selectedRange = NSRange(location: 3, length: 0)
      answers = [
        returning.took(wholeDraftSelected: caret.selectsAll, hasPlacedCursor: caret.hasPlacedCursor)
      ]
      #expect(answers == [false], "a click put the cursor there")
    }

    @available(macOS 15, *)
    private func selection(at offset: Int) -> TextSelection {
      TextSelection(insertionPoint: draft.index(draft.startIndex, offsetBy: offset))
    }

    /// The second character is two units of UTF-16.
    private var draft: String { "a\u{1F44D}cd" }

    /// The field of a composer and another one, each with the draft, in a window that is not shown.
    /// `typing`: the person types in the first.
    private func fields(typing: Bool = false) throws
      -> (NSWindow, NSTextField, NSTextField, AgentComposerCaret)
    {
      let window = hiddenWindow(width: 400, height: 200)
      let content = try #require(window.contentView)
      let own = NSTextField(frame: NSRect(x: 20, y: 20, width: 300, height: 30))
      let other = NSTextField(frame: NSRect(x: 20, y: 120, width: 300, height: 30))
      let place = NSView(frame: own.frame)
      for view in [place, own, other] { content.addSubview(view) }
      (own.stringValue, other.stringValue) = (draft, draft)
      let caret = AgentComposerCaret()
      caret.fieldPlace = place
      if typing { #expect(window.makeFirstResponder(own)) }
      return (window, own, other, caret)
    }
  #endif
}
