import Foundation
import SoyehtProtocol

public enum WritingCountKind: Equatable, Sendable {
  case word
  case scene
  case slide
}

public enum WritingDisplayText {
  public static let screenplayElementKinds: [ScreenplayElementKind] = [
    .scene_heading, .action, .character, .parenthetical, .dialogue, .transition, .shot,
  ]

  /// The fonts a text document can use, in the order its font menu lists them.
  public static let fonts: [WritingFont] = [.reading_serif, .classic_serif, .sans]

  public static func count(_ count: Int, kind: WritingCountKind) -> String {
    let names: (singular: String, plural: String)
    switch kind {
    case .word: names = ("word", "words")
    case .scene: names = ("scene", "scenes")
    case .slide: names = ("slide", "slides")
    }
    return "\(count) \(count == 1 ? names.singular : names.plural)"
  }

  /// The name a writing pane's header shows: the last part of the document's path, else the
  /// pane's own name while the pane has no document yet.
  public static func fileName(path: String?, fallback: String) -> String {
    guard let path else { return fallback }
    return WorkspaceFolderPolicy.name(of: path)
  }

  /// What a section's list says when it shows no document: the heading, and under it the line
  /// that tells where documents are kept (not for a search that found nothing).
  public static func emptySection(
    _ section: WritingSection, searching: Bool
  ) -> (heading: String, detail: String?) {
    guard !searching else { return ("No matching documents", nil) }
    return (
      "No documents yet", "Create one here and it stays in the \(section.folderLabel) folder."
    )
  }

  /// The title of the form that makes a document of the section.
  public static func newDocumentTitle(_ section: WritingSection) -> String {
    "New \(section.singularTitle)"
  }

  /// The line under the new-document form's fields.
  public static func newDocumentNote(_ section: WritingSection) -> String {
    "The document is created inside the \(section.folderLabel) folder."
  }

  /// Which lines of the document a pane has, when it does not have all of them.
  public static func part(_ page: FileReadResult?) -> String? {
    guard let page, page.isPart else { return nil }
    return "Lines \(lines(of: page))"
  }

  /// The line under the page of a writing pane: why typing is `paused`, which part of the document
  /// it is, and that the document will not open again.
  public static func footnote(
    _ page: FileReadResult?, of writing: WritingDocumentView?, paused: String?
  ) -> String? {
    let lines = [paused, footnote(page, of: writing)].compactMap { $0 }
    return lines.isEmpty ? nil : lines.joined(separator: " ")
  }

  static func footnote(_ page: FileReadResult?, of writing: WritingDocumentView?) -> String? {
    if let writing, writing.isPastLimits, writing.document.kind != .text {
      let limits = pastLimits(writing.document.kind, isOpen: writing.structure != nil)
      return part(page).map { "\($0). \(limits)" } ?? limits
    }
    return part(page)
  }

  /// What the person is told when an edit names the whole text and the pane has a part of it.
  static func editOfPart(_ page: FileReadResult) -> String {
    "Nothing was changed: only lines \(lines(of: page)) are loaded, not the whole text."
  }

  static let historyOnItsWay =
    "Nothing was changed: the last change is not on screen yet. Try again."

  static func formatOfPart(_ page: FileReadResult) -> String {
    "\(editOfPart(page)) Select fewer lines to format them."
  }

  public static let formatTextChanged = "The text changed, so nothing was formatted."
  static let takeTextChanged = "The text changed, so no take was asked for. Try again."

  static func copyOfPart(_ page: FileReadResult) -> String {
    "Copied lines \(lines(of: page))."
  }

  static func selectionPastPart(_ page: FileReadResult) -> String {
    "The selection stays as it was: only lines \(lines(of: page)) are loaded."
  }

  private static func lines(of page: FileReadResult) -> String {
    let (first, last) = (Int(page.fromLine) + 1, Int(page.toLine))
    return "\(number(first)) to \(number(last)) of \(number(Int(page.file.lineCount)))"
  }

  /// What a pane says in place of a document whose structure is past what the engine reads, or
  /// under one that passed it while it was open.
  public static func pastLimits(_ kind: WritingKind, isOpen: Bool = false) -> String {
    let fate = isOpen ? "to open again" : "to show"
    switch kind {
    case .screenplay:
      let (elements, scenes) = (ProtocolLimits.writingElements, ProtocolLimits.writingScenes)
      return "This screenplay is too long \(fate). "
        + "It can have \(number(elements)) elements and \(number(scenes)) scenes."
    case .presentation:
      return "This presentation is too long \(fate). "
        + "It can have \(number(ProtocolLimits.writingSlides)) slides."
    case .text: return "This document is too long \(fate)."
    }
  }

  private static func number(_ value: Int) -> String {
    value.formatted(.number.locale(Locale(identifier: "en_US")))
  }

  public static func fontName(_ font: WritingFont) -> String {
    switch font {
    case .reading_serif: DesignTokens.Fonts.reading
    case .classic_serif: "Classic serif"
    case .sans: "Sans"
    }
  }

  public static func slideTitle(_ heading: String) -> String {
    heading.isEmpty ? "Untitled slide" : heading
  }

  /// What a slide shows under its title in the rail: its notes, or that it has none.
  public static func slideNotes(_ notes: String) -> String {
    notes.isEmpty ? "No speaker notes" : notes
  }

  /// What the source of a presentation means, in the line under it.
  public static let presentationHint =
    "Title → appears on slide · regular text → your notes · --- → new slide"

  /// What the source of a presentation is written in, at the end of that line.
  public static let presentationFormat = "Markdown"

  public static func sceneTitle(_ heading: String) -> String {
    heading.isEmpty ? "Untitled scene" : heading
  }

  public static func screenplayElementName(_ kind: ScreenplayElementKind) -> String {
    switch kind {
    case .scene_heading: "Scene heading"
    case .action: "Action"
    case .character: "Character"
    case .parenthetical: "Parenthetical"
    case .dialogue: "Dialogue"
    case .transition: "Transition"
    case .shot: "Shot"
    }
  }
}
