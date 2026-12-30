import Foundation
import SoyehtProtocol
import SwiftUI

#if os(macOS)
  import AppKit
#endif

/// One transcript entry in the approved flat interior: a person's or a peer agent's message is
/// a `canvas` card, the agent's reply is plain text, and a tool call is a plain row over a thin
/// `border` line.
///
/// A row is `Equatable` on its message's revision, and a thought's also on whether it is open: the
/// rows of a transcript that did not change skip their body, so a streamed reply redraws one row
/// and not the conversation.
struct AgentTranscriptRow: View, Equatable {
  let message: TranscriptMessage
  let revision: UInt64
  let workspaceId: String
  /// The folder of the pane's workspace, which a tool row's paths are shown relative to.
  let workspaceRoot: String?
  let style: AgentConversationStyle
  /// Read only by a thought's row.
  @Binding var thoughts: AgentRowDisclosure
  /// Whether this row was open when it was made, held as a value: rows are compared without
  /// their bindings, and one that was opened must not be equal to the one on screen.
  private let isOpen: Bool

  init(
    message: TranscriptMessage, revision: UInt64, workspaceId: String, workspaceRoot: String?,
    style: AgentConversationStyle, thoughts: Binding<AgentRowDisclosure>
  ) {
    self.message = message
    self.revision = revision
    self.workspaceId = workspaceId
    self.workspaceRoot = workspaceRoot
    self.style = style
    _thoughts = thoughts
    isOpen = thoughts.wrappedValue.isExpanded(message.localId)
  }

  nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.message.localId == rhs.message.localId && lhs.revision == rhs.revision
      && lhs.workspaceId == rhs.workspaceId && lhs.workspaceRoot == rhs.workspaceRoot
      && lhs.style == rhs.style && lhs.isOpen == rhs.isOpen
  }

  var body: some View {
    Group {
      switch message.kind {
      case .handover:
        Label {
          Text("Conversation continued with \(message.text)")
        } icon: {
          Image(systemName: "arrow.triangle.2.circlepath")
        }
        .font(style.captionFont).foregroundStyle(style.secondary)
        .frame(maxWidth: .infinity, alignment: .leading)
      case .thought:
        DisclosureGroup("Thought", isExpanded: $thoughts[open: message.localId]) {
          AgentMarkdownText(
            text: message.text, streaming: !message.complete, workspaceId: workspaceId,
            style: style, ink: style.secondary
          )
          .padding(.top, PaneInteriorMetrics.compactSpacing)
        }.foregroundStyle(style.secondary)
      case .tool:
        if let tool = message.tool {
          AgentToolRow(
            tool: tool, workspaceId: workspaceId, workspaceRoot: workspaceRoot, style: style)
        }
      case .terminal:
        if let output = message.terminal {
          FilePathText(
            Data(base64Encoded: output.bytes).map { String(decoding: $0, as: UTF8.self) } ?? "",
            workspaceId: workspaceId
          )
          .font(style.monoFont).textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(PaneInteriorMetrics.rowSpacing)
          .paneInteriorFill(style.well, radius: PaneInteriorMetrics.wellRadius)
        }
      case .plan:
        VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
          Label("Plan", systemImage: "list.bullet.clipboard").fontWeight(.semibold)
          ForEach(Array((message.plan ?? []).enumerated()), id: \.offset) { _, entry in
            Label(
              entry.content,
              systemImage: entry.status == .completed ? "checkmark.circle.fill" : "circle")
          }
        }.font(style.captionFont).frame(maxWidth: .infinity, alignment: .leading)
      case .usage:
        EmptyView()
      default:
        if message.role == .user || message.agentMessage != nil {
          addressedMessage
        } else if message.role == .assistant {
          AgentMarkdownText(
            text: message.text, streaming: !message.complete, workspaceId: workspaceId,
            style: style)
        } else {
          FilePathText(message.text, workspaceId: workspaceId)
            .textSelection(.enabled)
            .foregroundStyle(style.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
      }
    }.font(style.bodyFont)
  }

  /// A message someone sent to this agent: the person ("YOU") or a peer agent by name.
  private var addressedMessage: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      Text(message.agentMessage?.displayName ?? "You")
        .font(style.captionFont.weight(.semibold)).textCase(.uppercase)
        .foregroundStyle(message.agentMessage == nil ? style.secondary : style.accent)
      FilePathText(message.text, workspaceId: workspaceId)
        .textSelection(.enabled)
      if let attachments = message.attachments, !attachments.isEmpty {
        AgentAttachmentChips(
          items: attachments.enumerated().map {
            AgentAttachmentPresentation(attachment: $0.element, index: $0.offset)
          }, style: style)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(.horizontal, PaneInteriorMetrics.cardPadding)
    .padding(.vertical, PaneInteriorMetrics.cardVerticalPadding)
    .paneInteriorFill(style.canvas)
  }
}

/// A tool call as a plain row: kind, title and paths in mono, status at the trailing edge. A path
/// shows once, relative to the workspace (`ToolRowText`).
private struct AgentToolRow: View {
  let tool: ToolCall
  let workspaceId: String
  let workspaceRoot: String?
  let style: AgentConversationStyle

  var body: some View {
    let text = ToolRowText(tool: tool, root: workspaceRoot)
    HStack(alignment: .firstTextBaseline, spacing: PaneInteriorMetrics.rowSpacing) {
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
        HStack(alignment: .firstTextBaseline, spacing: PaneInteriorMetrics.rowSpacing) {
          if let kind = tool.kind, !kind.isEmpty {
            Text(kind.capitalized).font(style.monoFont.weight(.bold)).foregroundStyle(style.ink)
          }
          Text(text.title).font(style.monoFont).foregroundStyle(style.secondary)
            .lineLimit(2)
        }
        ForEach(Array(text.locations.enumerated()), id: \.offset) { _, location in
          FilePathText(location, workspaceId: workspaceId)
            .font(style.monoSmallFont).foregroundStyle(style.secondary).textSelection(.enabled)
        }
      }
      Spacer(minLength: PaneInteriorMetrics.compactSpacing)
      Text(tool.status.rowWord).font(style.monoSmallFont).foregroundStyle(statusColor)
    }
    .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
    .paneInteriorSeparator(style.border)
    .accessibilityElement(children: .combine)
  }

  private var statusColor: Color {
    switch tool.status {
    case .pending: style.secondary
    case .in_progress: style.accent
    case .completed: style.success
    case .failed: style.danger
    case .cancelled, .unknown: style.secondary
    }
  }
}

/// The permission card: the request in a flat `canvas` card with Allow as the primary pill,
/// other approvals as secondary pills and rejections in `danger` text.
struct AgentPermissionCard: View {
  let client: EngineClient
  let request: PermissionRequest
  let style: AgentConversationStyle
  var isVisible = true

  var body: some View {
    PermissionOptionsCard(
      requestId: request.requestId, connected: client.connected, isVisible: isVisible,
      title: request.title, options: request.options, style: style,
      choose: { optionId, release in
        client.answerPermission(request, optionId: optionId, onFailure: release)
      },
      asked: {
        if !request.detail.isEmpty {
          Text(request.detail).font(style.bodyFont).foregroundStyle(style.secondary)
            .textSelection(.enabled)
        }
        if let presentation = request.presentation {
          PermissionPresentationView(presentation: presentation, style: style)
        }
      })
  }
}

/// The card of a request that waits for the person: its title, what it asks (`asked`) and one pill
/// per option. An agent's permission request and a terminal harness's question share it.
struct PermissionOptionsCard<Asked: View>: View {
  let requestId: String
  var connected = true
  var isVisible = true
  let title: String
  let options: [PermissionOption]
  let style: AgentConversationStyle
  let choose: (String, @escaping @MainActor () -> Void) -> Void
  @ViewBuilder let asked: Asked

  var body: some View {
    ArmedApproval(requestId: requestId, connected: connected, isVisible: isVisible) { armed in
      let pick: (String) -> Void = { optionId in
        armed.send { choose(optionId, armed.release) }
      }
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.rowSpacing) {
        Text(title).font(style.headingFont).foregroundStyle(style.ink)
        asked
        LeadingFlow(spacing: PaneInteriorMetrics.compactSpacing) {
          ForEach(options, id: \.optionId) { option in
            Button(option.name) { pick(option.optionId) }
              .buttonStyle(
                PanePillButtonStyle(Self.role(option.kind), style: style).wrapping(true))
          }
        }
      }
      .padding(PaneInteriorMetrics.cardPadding)
      .frame(maxWidth: .infinity, alignment: .leading)
      .paneInteriorFill(style.canvas)
    }
  }

  static func role(_ kind: PermissionOptionKind) -> PanePillButtonStyle.Role {
    switch kind {
    case .allow_once: .primary
    case .allow_always, .unknown: .secondary
    case .reject_once, .reject_always: .destructive
    }
  }
}

struct AgentElicitationCard: View {
  let client: EngineClient
  let request: ElicitationRequest
  let style: AgentConversationStyle
  var isVisible = true

  private var fields: [AgentElicitationFields.Field] {
    AgentElicitationFields.fields(schema: request.schema)
  }

  var body: some View {
    ArmedApproval(
      requestId: request.requestId, connected: client.connected, isVisible: isVisible
    ) { armed in
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.rowSpacing) {
        Label(request.title, systemImage: "list.clipboard").font(style.headingFont)
        ForEach(fields, id: \.key) { field in
          let value = Binding(
            get: {
              client.drafts.elicitationValues(for: request.paneId, requestId: request.requestId)[
                field.key, default: ""]
            },
            set: {
              client.drafts.setElicitationValue(
                $0, for: request.paneId, requestId: request.requestId, key: field.key)
            })
          TextField(field.title, text: value)
            .keepsHostPathsOut(of: value, for: client)
            .textFieldStyle(.plain).font(style.bodyFont)
            .padding(.horizontal, PaneInteriorMetrics.rowSpacing)
            .padding(.vertical, PaneInteriorMetrics.rowVerticalPadding)
            .paneInteriorFill(style.well, radius: PaneInteriorMetrics.wellRadius)
        }
        HStack {
          Button(AgentElicitationFields.cancelTitle, role: .cancel) {
            armed.send {
              client.answerElicitation(
                request, fields: nil, cancel: true, onFailure: armed.release)
            }
          }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          Spacer()
          Button(AgentElicitationFields.submitTitle) {
            armed.send {
              let values = client.drafts.elicitationValues(
                for: request.paneId, requestId: request.requestId)
              client.answerElicitation(
                request, fields: .object(values.mapValues(JsonValue.string)), cancel: false,
                onFailure: armed.release)
            }
          }
          .buttonStyle(PanePillButtonStyle(.primary, style: style)).disabled(fields.isEmpty)
        }
      }
      .padding(PaneInteriorMetrics.cardPadding)
      .paneInteriorFill(style.canvas)
    }
  }
}

struct AgentWebElementAttachmentCard: View {
  let draft: AgentWebAttachmentDraft
  let style: AgentConversationStyle
  let remove: () -> Void

  private var element: WebPickedElement { draft.package.elements[0] }

  var body: some View {
    VStack(alignment: .leading, spacing: PaneInteriorMetrics.rowSpacing) {
      HStack(spacing: PaneInteriorMetrics.compactSpacing) {
        Image(systemName: "cursorarrow.click.2").foregroundStyle(style.accent)
        Text("Page element attached to this request").font(style.captionFont.weight(.bold))
        Spacer()
        Button(action: remove) { Image(systemName: "xmark").foregroundStyle(style.muted) }
          .buttonStyle(.plain).accessibilityLabel("Remove selected page elements")
      }
      field("page", draft.package.url)
      field("selector", element.selector)
      if let component = element.component {
        field("source", source(component), color: style.success)
      }
      field("html", element.outerHtml)
      field("styles", styleSummary(element.styles))
      field(
        "accessibility",
        "role \(element.accessibility.role) · name \(element.accessibility.name) · "
          + element.accessibility.state)
      field(
        "position",
        "x \(element.viewportRect.x) · y \(element.viewportRect.y) · viewport "
          + "\(element.viewportRect.width)×\(element.viewportRect.height)")
      imagePreview
      if draft.package.elements.count > 1 {
        Text("\(draft.package.elements.count) elements selected")
          .font(style.captionFont).foregroundStyle(style.secondary)
      }
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .paneInteriorFill(style.canvas)
  }

  private func field(_ label: String, _ value: String, color: Color? = nil) -> some View {
    HStack(alignment: .top, spacing: PaneInteriorMetrics.rowSpacing) {
      Text(label).font(style.captionFont).foregroundStyle(style.secondary)
        .frame(width: AgentAttachmentMetrics.labelWidth, alignment: .leading)
      Text(value).font(style.monoSmallFont).foregroundStyle(color ?? style.ink).lineLimit(2)
        .textSelection(.enabled)
    }
  }

  @ViewBuilder private var imagePreview: some View {
    #if os(macOS)
      if let first = draft.images.first, let image = NSImage(data: first.bytes) {
        Image(nsImage: image).resizable().scaledToFit()
          .frame(maxWidth: .infinity, maxHeight: AgentAttachmentMetrics.previewHeight)
          .paneInteriorFill(style.well, radius: PaneInteriorMetrics.wellRadius)
      }
    #else
      EmptyView()
    #endif
  }

  private func source(_ component: WebComponentSource) -> String {
    let location =
      component.sourceFile.map { file in
        " · \(file)\(component.line.map { ":\($0)" } ?? "")"
      } ?? ""
    return "\(component.component) · \(component.framework)\(location)"
  }

  private func styleSummary(_ value: WebComputedStyles) -> String {
    "\(value.color) on \(value.background) · \(value.font) · radius \(value.borderRadius)"
  }
}

private enum AgentAttachmentMetrics {
  static let labelWidth: CGFloat = 72
  static let previewHeight: CGFloat = 96
}

/// Places views left to right on as many lines as they need, starting a new line when the next
/// view does not fit. A view wider than the line takes a line of its own and wraps within it.
private struct LeadingFlow: Layout {
  let spacing: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    layout(subviews, maxWidth: proposal.width ?? .infinity).size
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    let placed = layout(subviews, maxWidth: bounds.width)
    for (view, frame) in zip(subviews, placed.frames) {
      view.place(
        at: CGPoint(x: bounds.minX + frame.minX, y: bounds.minY + frame.minY),
        anchor: .topLeading, proposal: ProposedViewSize(frame.size))
    }
  }

  private func layout(_ subviews: Subviews, maxWidth: CGFloat) -> (size: CGSize, frames: [CGRect]) {
    var frames: [CGRect] = []
    var used = CGRect.zero
    var next = CGPoint.zero
    for view in subviews {
      let ideal = view.sizeThatFits(.unspecified)
      let size =
        ideal.width > maxWidth
        ? view.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil)) : ideal
      if next.x > 0, next.x + size.width > maxWidth {
        next = CGPoint(x: 0, y: used.maxY + spacing)
      }
      frames.append(CGRect(origin: next, size: size))
      used = used.union(CGRect(origin: next, size: size))
      next.x += size.width + spacing
    }
    return (used.size, frames)
  }
}
