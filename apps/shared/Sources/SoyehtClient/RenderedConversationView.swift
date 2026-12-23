import Foundation
import SoyehtProtocol
import SwiftUI

/// The conversation of a terminal pane on a phone or an iPad (contract 28): the harness's own record
/// drawn with the rows and the Markdown of the agent conversation, the question it waits on with its
/// answers, and a line that types into the terminal. The view that shows it asks the client to read
/// the pane (`showRenderedView`) and offers the raw terminal (`openTerminal`).
@MainActor public struct RenderedConversationView: View {
  @Bindable private var client: EngineClient
  private let paneId: String
  private let style: AgentConversationStyle
  private let openTerminal: () -> Void
  @State private var pin = AgentTranscriptPin()
  @State private var caret = AgentComposerCaret()
  @State private var dictation = DictationController(makeSession: {
    DictationEngineStore.shared.session()
  })
  @FocusState private var focused: Bool
  /// Why the last tap typed nothing; it goes when the draft changes.
  @State private var refused: RenderedInputBlock?

  public init(
    client: EngineClient, paneId: String, style: AgentConversationStyle = .standard,
    openTerminal: @escaping () -> Void
  ) {
    self.client = client
    self.paneId = paneId
    self.style = style
    self.openTerminal = openTerminal
  }

  private var pane: Pane? { client.pane(paneId) }
  private var view: RenderedView { client.renderedViews.view(of: paneId) }
  private var workspaceRoot: String? {
    pane.flatMap { pane in client.workspaces.first { $0.workspaceId == pane.workspaceId }?.path }
  }
  private var draft: String { AgentPromptDrafts.shared.text(for: paneId) }
  private var draftBinding: Binding<String> {
    Binding(get: { draft }, set: { AgentPromptDrafts.shared.set($0, for: paneId) })
  }
  private var inset: CGFloat { PaneInteriorMetrics.phoneInset }

  public var body: some View {
    let view = view
    let question = view.waitingQuestion
    AgentConversationLayout {
      transcript(view, waiting: question)
      attention(question)
      composer
    }
    .background(style.face).foregroundStyle(style.ink)
    .onAppear { dictation.onTranscript = insert }
    .onDisappear { dictation.cancel() }
  }

  private func transcript(_ view: RenderedView, waiting: RenderedQuestion?) -> some View {
    let rows = view.rows
    return ScrollViewReader { proxy in
      ScrollView {
        LazyVStack(spacing: PaneInteriorMetrics.stackSpacing) {
          if view.earlier { note("Earlier messages are on the computer.") }
          if view.mayBeIncomplete { note("Some of this conversation may be missing.") }
          if rows.isEmpty && waiting == nil {
            note(view.emptyNotice)
            Button("Show terminal", action: openTerminal)
              .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          }
          ForEach(rows) { row($0) }
          Color.clear.frame(height: PaneInteriorMetrics.cardVerticalPadding)
            .id(AgentConversationFollow.bottomAnchor)
        }
        .padding(.horizontal, inset)
        .padding(.top, PaneInteriorMetrics.cardVerticalPadding)
      }
      .defaultScrollAnchor(.bottom)
      .keepsAtBottom(proxy, pin: $pin)
      .onChange(of: AgentTranscriptNewest(count: rows.count, id: rows.last?.id)) { _, _ in
        guard pin.isPinned else { return }
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
      }
    }
  }

  @ViewBuilder private func row(_ row: RenderedRow) -> some View {
    switch row {
    case .message(let message, let revision, let truncated):
      VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
        AgentTranscriptRow(
          message: message, revision: revision, workspaceId: pane?.workspaceId ?? "",
          workspaceRoot: workspaceRoot, style: style
        ).equatable()
        if truncated { note("Cut short here. The terminal has all of it.") }
      }
    case .question(let question):
      // The question that waits is drawn over the composer, where it is answered.
      if !question.waiting { note("Asked: \(question.line)") }
    case .turnEnd(_, let text):
      note(text)
    }
  }

  private func note(_ text: String) -> some View {
    Text(text).font(style.captionFont).foregroundStyle(style.secondary)
      .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func attention(_ question: RenderedQuestion?) -> some View {
    if let question {
      ScrollView {
        RenderedQuestionCard(
          question: question,
          answer: client.renderedViews.answer(to: question.itemId, of: paneId), style: style,
          choose: { optionId in
            client.answerRenderedQuestion(paneId, itemId: question.itemId, optionId: optionId)
          }, openTerminal: openTerminal
        )
        .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
      }
      .defaultScrollAnchor(.bottom)
    } else {
      Color.clear.frame(height: 0)
    }
  }

  private var composer: some View {
    let message = client.renderedViews.message(of: paneId)
    let state = RenderedComposerState(
      keys: client.renderedInputBlock(paneId),
      message: client.renderedMessageBlock(paneId, message: draft),
      sending: message?.state == .sending,
      draftIsEmpty: draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      turnRunning: pane?.state.isTurnRunning == true)
    return VStack(alignment: .leading, spacing: PaneInteriorMetrics.tightSpacing) {
      if let message { delivery(message.state) }
      if let block = refused ?? state.notice { blocked(block) }
      HStack(alignment: .bottom, spacing: AgentComposerMetrics.controlSpacing) {
        caret.textField(text: draftBinding)
          .overlay(alignment: .topLeading) {
            if draft.isEmpty {
              Text("Message").foregroundStyle(style.secondary).lineLimit(1)
                .allowsHitTesting(false).accessibilityHidden(true)
            }
          }
          .accessibilityLabel("Message")
          .keepsHostPathsOut(of: draftBinding, for: client)
          .accessibilityIdentifier("rendered-composer")
          .lineLimit(1...6).textFieldStyle(.plain).font(style.bodyFont).focused($focused)
          .frame(minHeight: AgentComposerMetrics.controlHeight)
        AgentDictationButton(dictation: dictation, style: style)
        sendButton(state.stops ? .stop(enabled: true) : .send(enabled: state.enabled))
      }
      .padding(.horizontal, PaneInteriorMetrics.cardPadding)
      .padding(.vertical, PaneInteriorMetrics.cardVerticalPadding)
      .paneInteriorFill(style.canvas, radius: PaneInteriorMetrics.composerRadius)
    }
    .padding(.horizontal, inset).padding(.vertical, PaneInteriorMetrics.cardVerticalPadding)
    .onChange(of: draft) { _, draft in
      refused = nil
      client.renderedDraftChanged(draft, in: paneId)
    }
  }

  @ViewBuilder private func delivery(_ state: RenderedDelivery) -> some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      note(state.sentence)
      if state == .waiting {
        Button("Don't send") { client.dropRenderedMessage(paneId) }
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
      } else if state.terminalHelps {
        Button("Type in the terminal", action: openTerminal)
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
      }
    }
  }

  private func blocked(_ block: RenderedInputBlock) -> some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      note(block.sentence)
      if block.terminalHelps {
        Button("Type in the terminal", action: openTerminal)
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
      }
    }
  }

  /// Return adds a line, so Command-Return sends from a hardware keyboard, as in the agent composer.
  @ViewBuilder private func sendButton(_ action: AgentComposerAction) -> some View {
    let button = AgentComposerActionButton(
      action: action, style: style, send: submit,
      stop: {
        if !client.interruptRenderedTurn(paneId) { refused = client.renderedInputBlock(paneId) }
      })
    #if os(iOS)
      button.keyboardShortcut(.return, modifiers: .command)
    #else
      button
    #endif
  }

  private func sayWhy() { refused = client.renderedMessageBlock(paneId, message: draft) }

  private func submit() {
    guard client.sendRenderedMessage(draft, to: paneId) else {
      sayWhy()
      return
    }
    pin.repin()
    focused = true
  }

  private func insert(_ transcript: String) {
    let result = DictationInsertion.insert(transcript, into: draft, at: caret.offset(in: draft))
    AgentPromptDrafts.shared.set(result.text, for: paneId)
    caret.place(at: result.cursor, in: result.text)
    focused = true
  }
}

extension RenderedInputBlock {
  fileprivate var sentence: String {
    switch self {
    case .disconnected: "Not connected to the computer."
    case .ended: "The program has ended."
    case .question: "Answer the question first."
    case .notLive: "This conversation is not live: a dialog could be waiting on the terminal."
    case .reading: "Still reading the conversation. Send again."
    case .unreportedHarness: "A dialog of this program would not show here."
    case .tooLong: "Too long to type from here in one piece."
    case .olderEngine: "This computer's Soyeht is older and takes no message from here."
    case .notStarted: "The program was not seen at its prompt yet."
    }
  }

  /// The terminal face takes what this one refuses.
  fileprivate var terminalHelps: Bool {
    switch self {
    case .disconnected, .ended, .reading: false
    case .question, .notLive, .unreportedHarness, .tooLong, .olderEngine, .notStarted: true
    }
  }
}

extension RenderedDelivery {
  fileprivate var sentence: String {
    switch self {
    case .sending: "Sending…"
    case .waiting: "The program is busy. This is sent when it is ready."
    case .refused(.terminalOnly): "The computer cannot type into what the program shows now."
    case .refused(.unread): "The computer could not read the program's screen. Send again."
    case .refused(.stale): "The conversation changed. Read it, then send again."
    case .refused(.invalid): "This message cannot be typed from here."
    case .refused(.notTyped): "Nothing was typed. Send again."
    case .refused(.noEnter):
      "Not sent. The text may be in the terminal's input line: look there first."
    case .refused(.unknown):
      "It may not have arrived. Look at the conversation before sending again."
    }
  }

  fileprivate var terminalHelps: Bool {
    switch self {
    case .sending, .waiting, .refused(.unread), .refused(.stale), .refused(.notTyped): false
    case .refused(.terminalOnly), .refused(.invalid), .refused(.noEnter), .refused(.unknown): true
    }
  }
}

/// A harness's question with its answers, in the card of the agent conversation's requests.
struct RenderedQuestionCard: View {
  let question: RenderedQuestion
  let answer: RenderedAnswer?
  let style: AgentConversationStyle
  let choose: (String) -> Void
  let openTerminal: () -> Void

  private var offered: [PermissionOption] {
    switch answer {
    case nil, .failed: question.options
    case .sending, .answered, .over: []
    }
  }

  private var status: String? {
    switch answer {
    case .sending: "Sending your answer…"
    case .answered: "Answer sent."
    case .over: "This question is no longer waiting."
    case .failed: "The answer was not sent. Try again, or answer in the terminal."
    case nil where question.truncated:
      "This is not shown whole here. Read it and answer in the terminal."
    case nil where question.options.isEmpty: "Answer this one in the terminal."
    case nil: nil
    }
  }

  var body: some View {
    PermissionOptionsCard(
      title: question.tool.isEmpty ? "Waiting for your answer" : "\(question.tool) asks",
      options: offered, style: style, choose: choose
    ) {
      if !question.line.isEmpty {
        Text(question.line).font(style.monoFont).foregroundStyle(style.ink)
          .textSelection(.enabled)
      }
      if let status {
        Text(status).font(style.captionFont).foregroundStyle(style.secondary)
      }
      if question.options.isEmpty || answer == .failed {
        Button("Show terminal", action: openTerminal)
          .buttonStyle(PanePillButtonStyle(.secondary, style: style))
      }
    }
  }
}
