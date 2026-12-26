import Foundation
import SoyehtProtocol

/// Which documents of a section a search box keeps, so every client lists the same ones.
public enum WritingSectionSearch {
  /// The entries whose title or path contains the trimmed `query`, ignoring case; all of them
  /// for a blank query.
  public static func filter(
    _ entries: [WritingSectionEntry], query: String
  ) -> [WritingSectionEntry] {
    let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !needle.isEmpty else { return entries }
    return entries.filter {
      $0.title.localizedCaseInsensitiveContains(needle)
        || $0.path.localizedCaseInsensitiveContains(needle)
    }
  }
}

/// The loaded page state of one workspace's writing section list: drops answers for another
/// workspace or superseded requests, and clears entries when the workspace or section changes.
public struct WritingSectionListState: Sendable {
  public struct Request: Equatable, Sendable {
    public let workspaceId: String
    public let section: WritingSection
    let generation: UInt64
    let append: Bool
  }

  private var workspaceId: String?
  private var section: WritingSection?
  private var entries: [WritingSectionEntry] = []
  private var nextCursor: String?
  private var loading = false
  private var failure: String?
  private var generation: UInt64 = 0

  public init() {}

  public func entries(for workspaceId: String, section: WritingSection) -> [WritingSectionEntry] {
    matches(workspaceId: workspaceId, section: section) ? entries : []
  }

  public func nextCursor(for workspaceId: String, section: WritingSection) -> String? {
    matches(workspaceId: workspaceId, section: section) ? nextCursor : nil
  }

  public func isLoading(for workspaceId: String, section: WritingSection) -> Bool {
    matches(workspaceId: workspaceId, section: section) ? loading : true
  }

  public func failure(for workspaceId: String, section: WritingSection) -> String? {
    matches(workspaceId: workspaceId, section: section) ? failure : nil
  }

  public mutating func startReload(
    workspaceId: String, section: WritingSection
  ) -> Request {
    if !matches(workspaceId: workspaceId, section: section) {
      self.workspaceId = workspaceId
      self.section = section
      entries = []
      nextCursor = nil
    }
    generation &+= 1
    loading = true
    failure = nil
    return Request(
      workspaceId: workspaceId, section: section, generation: generation, append: false)
  }

  public mutating func startLoadMore(
    workspaceId: String, section: WritingSection
  ) -> (request: Request, cursor: String)? {
    guard matches(workspaceId: workspaceId, section: section), !loading, let cursor = nextCursor
    else { return nil }
    generation &+= 1
    loading = true
    return (
      Request(workspaceId: workspaceId, section: section, generation: generation, append: true),
      cursor
    )
  }

  @discardableResult
  public mutating func finish(
    _ request: Request, with result: WritingSectionListResult
  ) -> Bool {
    guard isCurrent(request) else { return false }
    loading = false
    let accepted = result.entries.filter {
      $0.section == request.section && $0.kind == request.section.writingKind
    }
    if request.append {
      entries.append(
        contentsOf: accepted.filter { candidate in
          !entries.contains(where: { $0.path == candidate.path })
        })
    } else {
      entries = accepted
    }
    nextCursor = result.nextCursor
    return true
  }

  /// Whether the window must report the failure: the list shows the reason itself only when it has
  /// no entries, and a failure of a passed request is nobody's.
  public mutating func fail(_ request: Request, reason: String) -> Bool {
    guard isCurrent(request) else { return false }
    loading = false
    if request.append {
      return true
    }
    failure = reason
    return !entries.isEmpty
  }

  public mutating func cancel(_ request: Request) {
    guard isCurrent(request) else { return }
    loading = false
  }

  private func matches(workspaceId: String, section: WritingSection) -> Bool {
    self.workspaceId == workspaceId && self.section == section
  }

  private func isCurrent(_ request: Request) -> Bool {
    request.generation == generation
      && matches(workspaceId: request.workspaceId, section: request.section)
  }
}
