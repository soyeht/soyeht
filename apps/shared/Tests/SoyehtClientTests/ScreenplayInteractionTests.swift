import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func screenplayAdvanceAndFormattingStayClosedAndFountainValid() {
  #expect(ScreenplayInteraction.nextKind(after: .scene_heading, tab: false) == .action)
  #expect(ScreenplayInteraction.nextKind(after: .action, tab: true) == .character)
  #expect(ScreenplayInteraction.nextKind(after: .character, tab: false) == .dialogue)
  #expect(ScreenplayInteraction.nextKind(after: .dialogue, tab: true) == .parenthetical)
  #expect(ScreenplayInteraction.nextKind(after: .dialogue, tab: false) == .character)
  #expect(ScreenplayInteraction.nextKind(after: .transition, tab: false) == .scene_heading)

  #expect(
    ScreenplayInteraction.formattedLine("Kitchen - day", as: .scene_heading)
      == ".KITCHEN - DAY")
  #expect(ScreenplayInteraction.formattedLine("ana", as: .character) == "@ANA")
  #expect(ScreenplayInteraction.formattedLine("quietly", as: .parenthetical) == "(quietly)")
  #expect(ScreenplayInteraction.formattedLine("cut to:", as: .transition) == ">CUT TO:")
  #expect(ScreenplayInteraction.formattedLine("close up", as: .shot) == "CLOSE UP:")
}

@Test func screenplayEnterThenTabCreatesASecondElementWithoutRewritingTheFirst() throws {
  let heading = "INT. COFFEE SHOP - DAY"
  let enter = try #require(
    ScreenplayInteraction.advanceEdit(
      source: heading, cursor: 4, kind: .scene_heading, tab: false))
  var source = (heading as NSString).replacingCharacters(in: enter.range, with: enter.replacement)
  #expect(source == "INT. COFFEE SHOP - DAY\n\n")

  let tab = try #require(
    ScreenplayInteraction.advanceEdit(
      source: source, cursor: source.utf16.count, kind: .action, tab: true))
  source = (source as NSString).replacingCharacters(in: tab.range, with: tab.replacement)
  #expect(source == "INT. COFFEE SHOP - DAY\n\n@")
  #expect(source + "BOB" == "INT. COFFEE SHOP - DAY\n\n@BOB")
}

@Test func screenplaySustainedTypingKeepsEveryCharacterAndWireEditInOrder() throws {
  let paragraph =
    "The rain rattles against the windows while every customer turns toward the door."
  var source = ""
  var cursor = 0
  var wireText = ""
  for page in 0..<2 {
    for line in 0..<55 {
      let value = String(page + 1) + "." + String(line + 1) + " " + paragraph
      for character in value + "\n" {
        let edit = try #require(
          ScreenplayInteraction.typingEdit(
            source: source, firstLine: 0, range: NSRange(location: cursor, length: 0),
            replacement: String(character)))
        source = edit.source
        cursor = edit.cursor
        wireText = apply(edit.wireEdit, to: wireText)
      }
    }
  }
  #expect(source == wireText)
  #expect(source.utf8.count > 9_000)
  #expect(source.split(separator: "\n").count == 110)
  #expect(cursor == source.utf16.count)
}

private let pausedText = WritingViewportText(source: "INT. ROOM - DAY\n\nana", firstLine: 4)

private func screenplayFile(paused: Bool) -> EditorFileView {
  var view = EditorFileView(file: screenplayStructure().document.file)
  if paused { view.refusal = .full }
  return view
}

/// The text view's `isEditable` stops what is typed; Return, Tab and the element menu make their
/// edits themselves, on the Mac and on the phone, so the file is asked.
@Test func returnAndTabMakeNoEditWhileAScreenplayIsPaused() throws {
  for tab in [false, true] {
    func advance(paused: Bool) -> ScreenplayTypingEdit? {
      screenplayFile(paused: paused)
        .screenplayAdvance(in: pausedText, cursor: 20, kind: .character, tab: tab)
    }
    #expect(advance(paused: true) == nil)
    let edit = try #require(advance(paused: false))
    #expect(edit.range == NSRange(location: 17, length: 3))
    #expect(edit.source.hasPrefix("INT. ROOM - DAY\n\nana\n\n"))
    #expect(edit.wireEdit.range.start.line == 6)
  }
}

/// The Mac's menu names a kind and keeps the words of the line, or brings the words with it.
@Test func theElementMenuOfTheMacChangesNothingWhileAScreenplayIsPaused() throws {
  let line = pausedText.contentRange(atLocation: 18)
  for (words, made) in [(nil, "@ANA"), ("bob", "@BOB")] as [(String?, String)] {
    func apply(paused: Bool) -> ScreenplayTypingEdit? {
      screenplayFile(paused: paused)
        .screenplayLine(in: pausedText, range: line, words: words, as: .character)
    }
    #expect(apply(paused: true) == nil)
    let edit = try #require(apply(paused: false))
    #expect(edit.source == "INT. ROOM - DAY\n\n" + made)
    #expect(edit.wireEdit.text == made)
  }
}

/// The phone's menu shows on an empty line, and writes the start of an element there.
@Test func theElementMenuOfThePhoneChangesNothingWhileAScreenplayIsPaused() throws {
  let empty = NSRange(location: 16, length: 0)
  func apply(paused: Bool) -> ScreenplayTypingEdit? {
    screenplayFile(paused: paused)
      .screenplayLine(in: pausedText, range: empty, words: "", as: .scene_heading)
  }
  #expect(apply(paused: true) == nil)
  let edit = try #require(apply(paused: false))
  #expect(edit.source == "INT. ROOM - DAY\n.INT. \nana")
  #expect(edit.cursor == 22)
}

@Test func screenplaySmartTypeUsesOnlyKnownBoundedFacts() {
  let structure = screenplayStructure()
  #expect(ScreenplayInteraction.suggestions(for: .character, prefix: "a", in: structure) == ["ANA"])
  #expect(
    ScreenplayInteraction.suggestions(for: .scene_heading, prefix: "kit", in: structure)
      == ["KITCHEN"])
  #expect(
    ScreenplayInteraction.suggestions(for: .transition, prefix: "cut", in: structure)
      == ["CUT TO:"])
  #expect(
    ScreenplayInteraction.suggestions(for: .parenthetical, prefix: "(v", in: structure)
      == ["(V.O.)"])
  #expect(ScreenplayInteraction.suggestionKind(at: 2, in: structure) == .character)
  #expect(ScreenplayInteraction.suggestionKind(at: 3, in: structure) == .dialogue)
  #expect(
    ScreenplayInteraction.suggestionKind(at: 0, in: emptyScreenplayStructure()) == .scene_heading)
}

@Test func screenplayVariantCyclingWrapsWithoutChangingTheWriterSelection() {
  let variants = screenplayStructure().variants[0]
  #expect(ScreenplayInteraction.adjacentVariant(in: variants, delta: 1)?.variantId == "v3")
  #expect(ScreenplayInteraction.adjacentVariant(in: variants, delta: -1)?.variantId == "v1")
  #expect(variants.selectedIndex == 1)
}

@Test func screenplayProjectionHidesOnlySourceMarkersAndKeepsOpeningTransitionLeading() {
  #expect(
    ScreenplayInteraction.lineProjection(source: ".INT. ROOM - DAY", kind: .scene_heading)
      == ScreenplayLineProjection(
        hiddenRanges: [NSRange(location: 0, length: 1)], openingTransition: false))
  #expect(
    ScreenplayInteraction.lineProjection(source: "@ANA:", kind: .character)
      == ScreenplayLineProjection(
        hiddenRanges: [NSRange(location: 0, length: 1), NSRange(location: 4, length: 1)],
        openingTransition: false))
  #expect(
    ScreenplayInteraction.lineProjection(source: ">FADE IN:", kind: .transition)
      == ScreenplayLineProjection(
        hiddenRanges: [NSRange(location: 0, length: 1)], openingTransition: true))
  #expect(
    ScreenplayInteraction.lineProjection(source: ">CUT TO:>", kind: .transition)
      == ScreenplayLineProjection(
        hiddenRanges: [NSRange(location: 0, length: 1), NSRange(location: 8, length: 1)],
        openingTransition: false))
  #expect(
    ScreenplayInteraction.lineProjection(source: "[action] Bob sits.", kind: .action)
      == ScreenplayLineProjection(
        hiddenRanges: [NSRange(location: 0, length: 9)], openingTransition: false))
}

@Test func aViewportLocatesTheElementsAndTakesOfAScreenplay() {
  let text = WritingViewportText(
    source: "INT. KITCHEN - DAY\n\nANA\nHello there.\n\nCUT", firstLine: 0)
  let elements = text.elementRanges(in: screenplayStructure())
  #expect(elements.map(\.kind) == [.scene_heading, .character])
  #expect(
    elements.map(\.range) == [NSRange(location: 0, length: 18), NSRange(location: 20, length: 3)])
  #expect(text.variantRanges(in: screenplayStructure()) == [NSRange(location: 24, length: 12)])
  let later = WritingViewportText(source: "ANA\nHello there.", firstLine: 2)
  #expect(later.elementRanges(in: screenplayStructure()).map(\.kind) == [.character])

  var continuing = screenplayStructure()
  continuing.elements.append(
    ScreenplayElement(
      elementId: "e3", kind: .dialogue, startLine: 3, endLine: 6,
      text: "Hello there.", sceneId: "scene-1"))
  let midDialogue = WritingViewportText(source: "Second line.\nThird line.", firstLine: 5)
  let styled = midDialogue.elementRanges(in: continuing)
  #expect(styled.map(\.kind) == [.dialogue])
  #expect(styled.map(\.range) == [NSRange(location: 0, length: 24)])
}

@Test func screenplayReturnSplitsMidLineAndReplacesSelection() throws {
  let file = screenplayFile(paused: false)
  let text = WritingViewportText(source: "Hello world.", firstLine: 0)

  let split = try #require(
    file.screenplayReturn(in: text, selection: NSRange(location: 5, length: 0), kind: .action))
  #expect(split.source == "Hello\n world.")
  #expect(split.cursor == 6)

  let replaced = try #require(
    file.screenplayReturn(in: text, selection: NSRange(location: 5, length: 6), kind: .action))
  #expect(replaced.source == "Hello\n.")
  #expect(replaced.cursor == 6)

  let advanced = try #require(
    file.screenplayReturn(in: text, selection: NSRange(location: 12, length: 0), kind: .action))
  #expect(advanced.source == "Hello world.\n\n")
  #expect(advanced.cursor == 14)
}

@Test func emptyParentheticalAndShotPlaceCursorBeforeClosingPunctuation() throws {
  let file = screenplayFile(paused: false)
  let dialogue = WritingViewportText(source: "Hello.", firstLine: 0)
  let tabbed = try #require(
    file.screenplayAdvance(in: dialogue, cursor: 6, kind: .dialogue, tab: true))
  #expect(tabbed.source == "Hello.\n\n()")
  #expect(tabbed.cursor == 9)
  let typedParen = try #require(
    file.screenplayTyping(
      in: WritingViewportText(source: tabbed.source, firstLine: 0),
      range: NSRange(location: tabbed.cursor, length: 0), replacement: "whispering"))
  #expect(typedParen.source == "Hello.\n\n(whispering)")

  let empty = WritingViewportText(source: "", firstLine: 0)
  for (kind, typed, expected) in [
    (ScreenplayElementKind.parenthetical, "whispering", "(whispering)"),
    (ScreenplayElementKind.shot, "CLOSE ON RING", "CLOSE ON RING:"),
  ] {
    let seeded = try #require(
      file.screenplayLine(in: empty, range: NSRange(location: 0, length: 0), words: nil, as: kind))
    let filled = try #require(
      file.screenplayTyping(
        in: WritingViewportText(source: seeded.source, firstLine: 0),
        range: NSRange(location: seeded.cursor, length: 0), replacement: typed))
    #expect(filled.source == expected)
  }
}

@Test func assumedKindFollowsReturnAndTabBeforeStructureArrivesAndClearsOnNewStructure() throws {
  let file = screenplayFile(paused: false)
  let structure = screenplayStructure()
  var assumed = ScreenplayAssumedKinds()

  // Line 2 is `@ANA` (character). Return makes empty line 4, assumed to be dialogue.
  var text = WritingViewportText(source: "INT. KITCHEN - DAY\n\n@ANA", firstLine: 0)
  let kindBefore = assumed.kind(at: 2, in: structure) ?? .action
  #expect(kindBefore == .character)
  let afterReturn = try #require(
    file.screenplayReturn(
      in: text, selection: NSRange(location: text.source.utf16.count, length: 0),
      kind: kindBefore))
  #expect(afterReturn.source == "INT. KITCHEN - DAY\n\n@ANA\n\n")
  #expect(afterReturn.activeLine == 4)
  #expect(afterReturn.assumedKind == .dialogue)
  assumed.assume(try #require(afterReturn.assumedKind), at: afterReturn.activeLine)
  text = WritingViewportText(source: afterReturn.source, firstLine: 0)

  // Before structure arrives, line 4 is known as dialogue: Tab seeds `()` with caret inside.
  let kindOnEmpty = assumed.kind(at: 4, in: structure) ?? .action
  #expect(kindOnEmpty == .dialogue)
  let afterTab = try #require(
    file.screenplayAdvance(
      in: text, cursor: afterReturn.cursor, kind: kindOnEmpty, tab: true))
  #expect(afterTab.source == "INT. KITCHEN - DAY\n\n@ANA\n\n()")
  #expect(afterTab.cursor == afterTab.source.utf16.count - 1)
  #expect(afterTab.assumedKind == .parenthetical)
  assumed.assume(try #require(afterTab.assumedKind), at: afterTab.activeLine)
  text = WritingViewportText(source: afterTab.source, firstLine: 0)

  // Assumed line 4 is included in elementRanges for immediate parenthetical styling.
  let styled = text.elementRanges(in: structure, assumed: assumed)
  #expect(styled.last?.kind == .parenthetical)
  #expect(styled.last?.range == NSRange(location: 26, length: 2))

  // Return from empty dialogue line 4 starts character (`@`) on line 6.
  var returnAssumed = ScreenplayAssumedKinds()
  returnAssumed.assume(.dialogue, at: 4)
  let emptyDialogue = WritingViewportText(source: afterReturn.source, firstLine: 0)
  let nextChar = try #require(
    file.screenplayReturn(
      in: emptyDialogue,
      selection: NSRange(location: afterReturn.cursor, length: 0),
      kind: returnAssumed.kind(at: 4, in: structure) ?? .action))
  #expect(nextChar.source == "INT. KITCHEN - DAY\n\n@ANA\n\n\n\n@")
  #expect(nextChar.assumedKind == .character)

  // A new structure clears assumed kinds.
  assumed.apply(.pageChanged)
  #expect(assumed.isEmpty)
  #expect(assumed.kind(at: 4, in: structure) == nil)
}

@Test func assumedKindsFollowLocalEditsDropOnUndoAndIgnoreOlderStructure() {
  var assumed = ScreenplayAssumedKinds()
  assumed.assume(.dialogue, at: 4)
  assumed.assume(.character, at: 7)

  // Insert two lines above line 4: both assumed kinds move down by 2.
  assumed.apply(
    .localEdit(
      TextEdit(
        range: .init(
          start: TextPosition(line: 1, column: 0), end: TextPosition(line: 1, column: 0)),
        text: "first\nsecond\n")))
  #expect(assumed.kind(at: 4) == nil)
  #expect(assumed.kind(at: 6) == .dialogue)
  #expect(assumed.kind(at: 9) == .character)

  // Delete lines 7...9 below line 6: line 6 stays, line 9 is taken away.
  assumed.apply(
    .localEdit(
      TextEdit(
        range: .init(
          start: TextPosition(line: 6, column: 5), end: TextPosition(line: 9, column: 4)),
        text: "")))
  #expect(assumed.kind(at: 6) == .dialogue)
  #expect(assumed.kind(at: 9) == nil)

  // An older structure or one while local edits wait keeps assumed kinds.
  assumed.apply(.structure(revision: "4", pageRevision: "5", hasPendingEdits: false))
  #expect(assumed.kind(at: 6) == .dialogue)
  assumed.apply(.structure(revision: "5", pageRevision: "5", hasPendingEdits: true))
  #expect(assumed.kind(at: 6) == .dialogue)

  // Undo (or another client's page change) drops them.
  assumed.apply(.pageChanged)
  #expect(assumed.isEmpty)

  // A structure of the shown revision with nothing local waiting drops them.
  assumed.assume(.parenthetical, at: 2)
  assumed.apply(.structure(revision: "5", pageRevision: "5", hasPendingEdits: false))
  #expect(assumed.isEmpty)
}

@Test func assumedKindsClearAfterLocalAckWithoutViewportReloadAndStayOnRemoteChange() {
  var structure = screenplayStructure()
  var view = screenplayView(structure.document.file)

  // Local edit ack advances view.file.revision while viewport stays at revision "4".
  view.file.revision = "5"
  structure.document.file.revision = "5"

  var assumed = ScreenplayAssumedKinds()
  assumed.assume(.action, at: 2)
  assumed.apply(structure: structure, view: view, hasPendingEdits: true)
  #expect(assumed.kind(at: 2) == .action)

  assumed.apply(structure: structure, view: view, hasPendingEdits: false)
  #expect(assumed.isEmpty)

  // A remote change sets textRevision, so assumed kinds stay until the page reloads.
  assumed.assume(.character, at: 2)
  view.keepTextRevision(before: "6")
  view.file.revision = "6"
  structure.document.file.revision = "6"
  assumed.apply(structure: structure, view: view, hasPendingEdits: false)
  #expect(assumed.kind(at: 2) == .character)
}

@Test func screenplayEditRequestAllowsLocalAckAndRejectsRemoteChangeOrReload() {
  var view = screenplayView(screenplayStructure().document.file)

  #expect(
    ScreenplayInteraction.editRequestMatchesViewport(
      requestFileId: "file-1", requestRevision: "4", requestPageRead: 1, in: view))

  // Local ack advances revision without reloading the page.
  view.file.revision = "5"
  #expect(
    ScreenplayInteraction.editRequestMatchesViewport(
      requestFileId: "file-1", requestRevision: "4", requestPageRead: 1, in: view))

  // Remote change before reload sets textRevision.
  view.keepTextRevision(before: "6")
  view.file.revision = "6"
  #expect(
    !ScreenplayInteraction.editRequestMatchesViewport(
      requestFileId: "file-1", requestRevision: "4", requestPageRead: 1, in: view))

  // Remote reload clears textRevision and advances pageRead.
  view.textRevision = nil
  view.pageRead = 2
  #expect(
    !ScreenplayInteraction.editRequestMatchesViewport(
      requestFileId: "file-1", requestRevision: "4", requestPageRead: 1, in: view))

  // Another file never matches.
  #expect(
    !ScreenplayInteraction.editRequestMatchesViewport(
      requestFileId: "file-2", requestRevision: "6", requestPageRead: 2, in: view))
}

@Test func undeliveredVariantRequestReportsProblem() {
  let delivered = WritingVariantRequestResult(requestId: "req-1", delivered: true)
  #expect(ScreenplayInteraction.variantRequestProblem(delivered) == nil)
  let missed = WritingVariantRequestResult(requestId: "req-2", delivered: false)
  #expect(
    ScreenplayInteraction.variantRequestProblem(missed)
      == "The agent pane is no longer available to request another take.")
}

private func screenplayView(_ file: FileDocument) -> EditorFileView {
  var view = EditorFileView(
    file: file,
    viewport: FileReadResult(
      file: file, source: .buffer, fromLine: 0, toLine: 1,
      lines: [EditorLine(line: 0, text: "INT. KITCHEN - DAY", highlights: [])]))
  view.pageRead = 1
  return view
}

private func screenplayStructure() -> WritingStructureResult {
  let document = WritingDocument(
    file: FileDocument(
      fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1",
      path: "Screenplays/Pilot.fountain", language: .plain_text, revision: "4",
      diskRevision: "4", lineCount: 6, byteCount: "90", dirty: false,
      conflicted: false, watching: true),
    kind: .screenplay, section: .screenplays, sidecarRevision: "2",
    font: .sans, focusMode: false, fullWidth: false)
  return WritingStructureResult(
    document: document, slides: [],
    scenes: [
      ScreenplayScene(
        sceneId: "scene-1", ordinal: 0, heading: "INT. KITCHEN - DAY", line: 0,
        linkedBeatIds: [])
    ],
    elements: [
      ScreenplayElement(
        elementId: "e1", kind: .scene_heading, startLine: 0, endLine: 0,
        text: "INT. KITCHEN - DAY", sceneId: "scene-1"),
      ScreenplayElement(
        elementId: "e2", kind: .character, startLine: 2, endLine: 2,
        text: "ANA", sceneId: "scene-1"),
    ],
    variants: [
      WritingLineVariants(
        lineId: "line-3", line: 3,
        alternates: [
          WritingVariant(variantId: "v1", text: "One", author: author),
          WritingVariant(variantId: "v2", text: "Two", author: author),
          WritingVariant(variantId: "v3", text: "Three", author: author),
        ], selectedIndex: 1)
    ], beats: [], wordCount: 13, truncated: false)
}

private func emptyScreenplayStructure() -> WritingStructureResult {
  let value = screenplayStructure()
  return WritingStructureResult(
    document: value.document, slides: [], scenes: [], elements: [], variants: [], beats: [],
    wordCount: 0, truncated: false)
}

private let author = FileAuthor(
  actor: Actor(role: .human_local, client: "mac", paneId: "agent-1"), name: "aria")

private func apply(_ edit: TextEdit, to source: String) -> String {
  let start = utf16Offset(edit.range.start, in: source)
  let end = utf16Offset(edit.range.end, in: source)
  return (source as NSString).replacingCharacters(
    in: NSRange(location: start, length: end - start), with: edit.text)
}

private func utf16Offset(_ position: TextPosition, in source: String) -> Int {
  let lines = source.components(separatedBy: "\n")
  let line = min(Int(position.line), max(0, lines.count - 1))
  return lines.prefix(line).reduce(0) { $0 + $1.utf16.count + 1 } + Int(position.column)
}
