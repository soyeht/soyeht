import Foundation
import SoyehtProtocol

@testable import SoyehtClient

/// The pages an engine answers `pane.view.read` with, for the tests of the rendered view.
enum RenderedViewFixture {
  /// An item at `seq`. A first appearance has `order` equal to `seq`; a later version of an item
  /// names the `order` it first had.
  static func item(
    _ localId: String, seq: UInt64, order: UInt64? = nil, kind: RenderedItemKind = .assistant_text,
    text: String? = nil
  ) -> RenderedItem {
    RenderedItem(
      localId: localId, seq: String(seq), order: String(order ?? seq), kind: kind,
      text: text ?? localId)
  }

  static func call(_ localId: String, seq: UInt64, order: UInt64? = nil, status: ToolStatus)
    -> RenderedItem
  {
    var item = item(localId, seq: seq, order: order, kind: .tool_call, text: nil)
    item.tool = ToolCall(
      toolCallId: localId, title: "Run \(localId)", status: status, locations: [])
    return item
  }

  static func page(
    _ paneId: String = "p", epoch: String = "e1", state: RenderedViewState = .live,
    items: [RenderedItem], lastSeq: UInt64? = nil, hasMore: Bool = false, earlier: Bool = false,
    reset: Bool = false, ignored: UInt32 = 0, reports: Bool = true, started: Bool = true,
    idle: Bool = true
  ) -> PaneViewPage {
    PaneViewPage(
      paneId: paneId, harness: "registry.claude-acp", state: state, items: items,
      epoch: epoch, lastSeq: String(lastSeq ?? items.compactMap { UInt64($0.seq) }.max() ?? 0),
      hasMore: hasMore, earlier: earlier, reset: reset, ignoredRecords: ignored,
      reportsQuestions: reports, started: started, idle: idle)
  }

  static func ids(_ view: RenderedView) -> [String] { view.items.map(\.localId) }

  static func changed(_ paneId: String = "p", state: RenderedViewState = .live, lastSeq: UInt64)
    -> JsonValue
  {
    let event = PaneViewChangedEvent(paneId: paneId, state: state, lastSeq: String(lastSeq))
    return .object([
      "jsonrpc": .string("2.0"), "method": .string(EventName.paneViewChanged.rawValue),
      "params": (try? .encoded(event)) ?? .null,
    ])
  }
}

/// Stands for a view that shows a pane.
@MainActor final class RenderedViewOwner {}

extension RenderedViewReplica {
  /// The page answers the read the view would send now.
  func apply(_ page: PaneViewPage) throws -> RenderedViewStep {
    try apply(page, answering: nextRead(of: page.paneId) ?? PaneViewReadParams(paneId: page.paneId))
  }
}
