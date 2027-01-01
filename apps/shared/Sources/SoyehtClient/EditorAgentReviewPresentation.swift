import Foundation
import SoyehtProtocol

public struct EditorAgentReviewHunk: Identifiable, Sendable {
  public let id: String
  public let line: UInt32
  public let changedLineCount: Int
  public let summary: String
  public let authorName: String

  public init(
    id: String, line: UInt32, changedLineCount: Int, summary: String, authorName: String
  ) {
    self.id = id
    self.line = line
    self.changedLineCount = changedLineCount
    self.summary = summary
    self.authorName = authorName
  }
}

public struct EditorAgentReviewPresentation: Sendable {
  public let revision: String
  public let paneId: String
  public let hunks: [EditorAgentReviewHunk]
  public let lines: Set<UInt32>

  public init(_ event: EditorReviewRequestedEvent, fallbackName: String = "Agent") {
    revision = event.revision
    paneId = event.paneId
    var marked: Set<UInt32> = []
    hunks = event.hunks.map { hunk in
      let changed = hunk.lines.filter { $0.kind != .context }
      let summary =
        changed.first.map {
          String($0.text.trimmingCharacters(in: .whitespacesAndNewlines).prefix(80))
        } ?? "Change"
      let authorName = changed.compactMap { $0.author?.name }.first ?? fallbackName
      let line = Self.collectLines(of: hunk, into: &marked)
      return EditorAgentReviewHunk(
        id: hunk.hunkId,
        line: line,
        changedLineCount: changed.count,
        summary: summary,
        authorName: authorName)
    }
    lines = marked
  }

  public func gutterLines(lineCount: UInt32) -> Set<UInt32> {
    guard lineCount > 0 else { return [] }
    return Set(lines.map { min($0, lineCount - 1) })
  }

  private static func collectLines(of hunk: DiffHunk, into marked: inout Set<UInt32>) -> UInt32 {
    var firstMarked: UInt32?
    var hasRemoved = false
    var hasAdded = false
    var nextNewLine = hunk.newStart
    func mark(_ line: UInt32) {
      marked.insert(line)
      firstMarked = firstMarked ?? line
    }
    func flush() {
      if hasRemoved && !hasAdded { mark(nextNewLine) }
      hasRemoved = false
      hasAdded = false
    }
    for line in hunk.lines {
      switch line.kind {
      case .context:
        flush()
        if let newLine = line.newLine { nextNewLine = newLine == .max ? .max : newLine + 1 }
      case .added:
        hasAdded = true
        if let newLine = line.newLine {
          mark(newLine)
          nextNewLine = newLine == .max ? .max : newLine + 1
        }
      case .removed:
        hasRemoved = true
      }
    }
    flush()
    return firstMarked ?? hunk.newStart
  }
}
