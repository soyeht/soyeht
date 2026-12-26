import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func writingCountsUseOneSingularAndPluralSource() {
  #expect(WritingDisplayText.count(0, kind: .word) == "0 words")
  #expect(WritingDisplayText.count(1, kind: .word) == "1 word")
  #expect(WritingDisplayText.count(2, kind: .scene) == "2 scenes")
  #expect(WritingDisplayText.count(1, kind: .slide) == "1 slide")
}

@Test func writingNamesStaySharedAcrossMacAndPhone() {
  #expect(WritingDisplayText.fontName(.reading_serif) == "Newsreader")
  #expect(WritingDisplayText.fontName(.classic_serif) == "Classic serif")
  #expect(WritingDisplayText.fontName(.sans) == "Sans")
  #expect(WritingDisplayText.slideTitle("") == "Untitled slide")
  #expect(WritingDisplayText.slideTitle("Opening") == "Opening")
  #expect(WritingDisplayText.sceneTitle("") == "Untitled scene")
  #expect(WritingDisplayText.sceneTitle("INT. OFFICE — DAY") == "INT. OFFICE — DAY")
  #expect(
    WritingDisplayText.screenplayElementKinds == [
      .scene_heading, .action, .character, .parenthetical, .dialogue, .transition, .shot,
    ])
  #expect(WritingDisplayText.screenplayElementName(.scene_heading) == "Scene heading")
  #expect(WritingDisplayText.screenplayElementName(.dialogue) == "Dialogue")
}

@Test func theFontMenuListsEveryFontOnceInItsOrder() {
  #expect(WritingDisplayText.fonts == [.reading_serif, .classic_serif, .sans])
  #expect(Set(WritingDisplayText.fonts.map(WritingDisplayText.fontName)).count == 3)
}

@Test func pastLimitsFootnoteShowsWithoutStructureForPresentations() {
  let file = FileDocument(
    fileId: "file-1", paneId: "pane-1", workspaceId: "workspace-1",
    path: "Presentations/Deck.md", language: .markdown, revision: "1", diskRevision: "1",
    lineCount: 10, byteCount: "100", dirty: false, conflicted: false, watching: true)
  for (kind, expected) in [
    (WritingKind.presentation, WritingDisplayText.pastLimits(.presentation, isOpen: false)),
    (WritingKind.text, nil),
  ] as [(WritingKind, String?)] {
    let document = WritingDocument(
      file: file, kind: kind, section: kind == .text ? .texts : .presentations,
      sidecarRevision: "0", font: .reading_serif, focusMode: false, fullWidth: false)
    var view = WritingDocumentView(document: document, structure: nil)
    view.isPastLimits = true
    #expect(WritingDisplayText.footnote(nil, of: view) == expected)
  }
}
