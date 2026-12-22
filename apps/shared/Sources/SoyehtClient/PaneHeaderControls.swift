import SoyehtProtocol

/// An icon action in a pane header. The title is the tooltip, the accessibility label and the
/// label in the compact actions menu, so every header icon is named the same way everywhere.
public enum PaneHeaderAction: String, CaseIterable, Sendable {
  case loop
  case newConversation
  case tasks
  case splitColumns
  case splitRows
  case close

  public var title: String {
    switch self {
    case .loop: "Loop and lead controls"
    case .newConversation: PaneResetPolicy.action
    case .tasks: "Open workspace tasks"
    case .splitColumns: "Split pane into columns"
    case .splitRows: "Split pane into rows"
    case .close: "Close this pane"
    }
  }

  /// Loop delivers a prompt on a schedule, so its icon is a timer: arrows would read as
  /// "switch", which is the harness control's job.
  public var systemImage: String {
    switch self {
    case .loop: "timer"
    case .newConversation: "square.and.pencil"
    case .tasks: "line.3.horizontal.decrease"
    case .splitColumns: "rectangle.split.2x1"
    case .splitRows: "rectangle.split.1x2"
    case .close: "xmark"
    }
  }

  public func accessibilityIdentifier(paneId: String) -> String {
    switch self {
    case .loop: "pane-loop-\(paneId)"
    case .newConversation: "pane-new-conversation-\(paneId)"
    case .tasks: "pane-tasks-\(paneId)"
    case .splitColumns: "split-pane-columns-\(paneId)"
    case .splitRows: "split-pane-rows-\(paneId)"
    case .close: "close-pane-\(paneId)"
    }
  }
}

/// The icon actions a pane header exposes, in order. An agent pane's harness switch lives in
/// its composer ("Claude ▾"), not in the header.
///
/// The header draws three controls (the approved redesign): split, a "…" menu and close. The menu
/// holds what is not split or close, so the header stays quiet and every action stays one click
/// away. An avatar pane's menu also starts its conversation over (`PaneResetPolicy`). `actions` is
/// all of them in one list, for the menu a narrow header folds everything into.
public struct PaneHeaderControls: Equatable, Sendable {
  public let actions: [PaneHeaderAction]

  public init(mode: PaneMode, isAvatar: Bool = false) {
    let conversation: [PaneHeaderAction] =
      (mode == .agent ? [.loop] : [])
      + (PaneResetPolicy.isOffered(mode: mode, isAvatar: isAvatar) ? [.newConversation] : [])
    actions = conversation + [.tasks, .splitColumns, .splitRows, .close]
    overflow = conversation + [.splitRows, .tasks]
  }

  /// The controls a wide header draws in the row: the split, the "…" menu and close.
  public static let inlineControlCount = 3

  /// The action drawn as an icon at the row's start: the split into columns.
  public static let split: PaneHeaderAction = .splitColumns

  /// The actions behind the "…" menu of a wide header, in the order it lists them: the loop
  /// (agent panes), the other split ("arrange") and the workspace's tasks ("list").
  public let overflow: [PaneHeaderAction]
}
