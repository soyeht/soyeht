import Foundation

/// The parse of every reply a transcript shows, kept by text. A transcript re-evaluates its rows
/// each time any message changes, and a reply that has not changed must not be parsed again.
final class MarkdownReplyCache: @unchecked Sendable {
  typealias Parse = @Sendable (_ text: String, _ streaming: Bool) -> [MarkdownBlock]

  private final class Parsed {
    let blocks: [MarkdownBlock]
    init(_ blocks: [MarkdownBlock]) { self.blocks = blocks }
  }

  /// The cache the views draw from.
  static let shared = MarkdownReplyCache { MarkdownReply.parse($0, streaming: $1) }

  private let parse: Parse
  // An `NSCache` may be used from any thread.
  private let finished = NSCache<NSString, Parsed>()
  /// A small separate cache for replies still arriving, so streaming chunks neither evict
  /// finished replies nor retain hundreds of partial snapshots.
  private let arriving = NSCache<NSString, Parsed>()

  init(parse: @escaping Parse) {
    self.parse = parse
    finished.countLimit = 512
    arriving.countLimit = 16
  }

  func blocks(for text: String, streaming: Bool) -> [MarkdownBlock] {
    let store = streaming ? arriving : finished
    let key = text as NSString
    if let known = store.object(forKey: key) { return known.blocks }
    let parsed = parse(text, streaming)
    store.setObject(Parsed(parsed), forKey: key)
    return parsed
  }
}
