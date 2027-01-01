import Foundation
import SoyehtProtocol
import SwiftUI

#if os(macOS)
  import AppKit
#endif

extension AgentMessageSource {
  /// Who sent a peer message, by name; the pane identifier only routes replies.
  var displayName: String {
    name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? harness : name
  }
}

/// What the rows of a transcript read of the pane. The view that lists them takes it once, so a
/// row closure holds no read of its own.
struct TranscriptSnapshot {
  let view: AgentPaneView
  let workspaceId: String
  /// The folder of the pane's workspace, which a tool row's paths are shown relative to.
  let workspaceRoot: String?

  /// What a row shows of the transcript: its messages and how far each was written. Two entries
  /// with the same key draw the same.
  func key(_ entry: AgentTranscriptEntry) -> [TranscriptRowKey] {
    switch entry {
    case .message(let message):
      [TranscriptRowKey(localId: message.localId, revision: view.revision(of: message.localId))]
    case .subagent(let group):
      [TranscriptRowKey(localId: entry.id, revision: 0)]
        + (group.run.map { [TranscriptRowKey(localId: $0.subagentId, revision: revision(of: $0))] }
          ?? [])
        + group.entries.flatMap(key)
    }
  }

  /// A subagent's row is drawn from its run, which a message carries: its revision is that message's.
  private func revision(of run: SubagentRun) -> UInt64 {
    view.messages.first { $0.subagent?.subagentId == run.subagentId }
      .map { view.revision(of: $0.localId) } ?? 0
  }
}

struct TranscriptRowKey: Equatable {
  let localId: String
  let revision: UInt64
}

/// The rows of a transcript that are settled, all but the newest. Equal while none of them
/// changed, so SwiftUI does not evaluate them again for a chunk that streams into the newest one.
struct AgentSettledRows: View, Equatable {
  let entries: [AgentTranscriptEntry]
  let workspaceId: String
  let workspaceRoot: String?
  let style: AgentConversationStyle
  let row: (AgentTranscriptEntry) -> AnyView
  private let keys: [[TranscriptRowKey]]
  /// The rows the person opened: a row that is opened or closed is drawn again.
  private let open: [AgentRowDisclosure]

  init(
    entries: [AgentTranscriptEntry], snapshot: TranscriptSnapshot, style: AgentConversationStyle,
    open: [AgentRowDisclosure], row: @escaping (AgentTranscriptEntry) -> AnyView
  ) {
    self.entries = entries
    workspaceId = snapshot.workspaceId
    workspaceRoot = snapshot.workspaceRoot
    self.style = style
    self.row = row
    self.open = open
    keys = entries.map(snapshot.key)
  }

  nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.style == rhs.style && lhs.workspaceId == rhs.workspaceId
      && lhs.workspaceRoot == rhs.workspaceRoot && lhs.keys == rhs.keys && lhs.open == rhs.open
  }

  var body: some View {
    ForEach(entries) { entry in row(entry).id(entry.id) }
  }
}

struct AgentSilencePresentation: Sendable {
  let elapsedSeconds: Int?
  private let paneState: PaneState?

  init(silentSince: String?, paneState: PaneState? = nil, now: Date = Date()) {
    self.paneState = paneState
    let interval = silentSince.flatMap(UsageTimestamp.date(from:))
      .map { now.timeIntervalSince($0) }
    elapsedSeconds = interval.flatMap { value in
      value.isFinite && value >= 0 ? Int(value) : nil
    }
  }

  var escalated: Bool {
    paneState == .no_signal
      || elapsedSeconds.map { $0 >= ProtocolLimits.noSignalSec } == true
  }

  var elapsed: String? { elapsedSeconds.map(AgentElapsedText.text(seconds:)) }

  var title: String {
    switch (escalated, elapsed) {
    case (true, let elapsed?): "No output from the agent for \(elapsed)"
    case (true, nil): "The agent has produced no output"
    case (false, let elapsed?): "Waiting for the first agent output · \(elapsed)"
    case (false, nil): "Waiting for the first agent output"
    }
  }

  var detail: String {
    if elapsedSeconds == nil {
      return
        "The turn is active. Elapsed time is unavailable. You can keep waiting or cancel this turn."
    }
    return escalated
      ? "The turn is still active. You can keep waiting or cancel this turn."
      : "The turn is active. Nothing from the agent has arrived yet."
  }

  static let cancelTurnTitle = "Cancel turn"
}

enum AgentElapsedText {
  static func text(seconds elapsed: Int) -> String {
    let hours = elapsed / 3_600
    let minutes = (elapsed % 3_600) / 60
    let seconds = elapsed % 60
    if hours > 0 { return "\(hours)h \(minutes)m" }
    return "\(minutes)m \(seconds)s"
  }
}

extension AgentConversationView where HarnessControl == EmptyView {
  public init(
    client: EngineClient, paneId: String, isVisible: Bool = true,
    showsConfiguration: Bool = true,
    style: AgentConversationStyle = .standard,
    onExplicitRemoteAction: @escaping () -> Void = {}
  ) {
    self.init(
      client: client, paneId: paneId, isVisible: isVisible,
      showsConfiguration: showsConfiguration, style: style,
      onExplicitRemoteAction: onExplicitRemoteAction, harnessControl: { EmptyView() })
  }
}

/// `HarnessControl` is the composer's harness chip after "+": each host wraps
/// `AgentHarnessChipLabel` in its own harness switch (a popover on the Mac, a menu on the
/// iPhone and iPad).
@MainActor public struct AgentConversationView<HarnessControl: View>: View {
  @Bindable private var client: EngineClient
  private let paneId: String
  private let isVisible: Bool
  private let showsConfiguration: Bool
  private let style: AgentConversationStyle
  private let onExplicitRemoteAction: () -> Void
  private let hidesComposerOfRecord: Bool
  private let harnessControl: HarnessControl
  @State private var follow = AgentConversationFollow()
  @State private var bottomVisibleId: String?
  /// Whether the transcript follows its newest line (`AgentTranscriptPin`).
  @State private var pin: AgentTranscriptPin
  /// Counts what this view sent: each takes the transcript to its end.
  @State private var sends = 0
  @State private var layout = AgentTranscriptLayout()
  @State private var subagents = AgentRowDisclosure()
  @State private var thoughts = AgentRowDisclosure()
  @FocusState private var promptFocused: Bool
  #if os(macOS)
    @State private var returning = ComposerReturn()
    @Environment(\.paneKeyboard) private var keyboard
    /// `keyboard.takes` as last drawn, which a task that is on its way can ask.
    @State private var takesKeyboard = false
  #endif

  public init(
    client: EngineClient, paneId: String, isVisible: Bool = true,
    showsConfiguration: Bool = true,
    style: AgentConversationStyle = .standard,
    onExplicitRemoteAction: @escaping () -> Void = {},
    hidesComposerOfRecord: Bool = false,
    @ViewBuilder harnessControl: () -> HarnessControl
  ) {
    self.client = client
    self.paneId = paneId
    self.isVisible = isVisible
    self.showsConfiguration = showsConfiguration
    self.style = style
    self.onExplicitRemoteAction = onExplicitRemoteAction
    self.hidesComposerOfRecord = hidesComposerOfRecord
    self.harnessControl = harnessControl()
    _pin = State(
      initialValue: client.agentPanes.model(paneId)?.openingPin ?? AgentTranscriptPin())
  }

  private var pane: Pane? { client.pane(paneId) }
  /// The folder of the pane's workspace.
  private var workspaceRoot: String? {
    client.workspaceFolder(ofPane: paneId)
  }
  /// What is typed and not sent; it outlives this view (see `AgentPromptDrafts`).
  private var prompt: String {
    get { client.drafts.text(for: paneId) }
    nonmutating set { client.drafts.set(newValue, for: paneId) }
  }
  /// The files attached and not sent; they outlive this view with the typed text.
  private var attachments: AgentComposerAttachments {
    client.composerAttachments(for: paneId)
  }
  private var promptBinding: Binding<String> { Binding(get: { prompt }, set: { prompt = $0 }) }
  private var view: AgentPaneView { client.agentPanes[paneId] ?? AgentPaneView() }
  /// The transcript grouped once per change of the pane, not once per evaluation of this view.
  private var groupedEntries: [AgentTranscriptEntry] {
    client.agentPanes.model(paneId)?.entries ?? []
  }
  private var signIn: AgentSignInState {
    AgentSignInState(
      agent: pane?.agent, authMethods: view.authMethods, failure: view.signInFailure)
  }
  private var inset: CGFloat {
    style.canonicalLayout ? PaneInteriorMetrics.cardPadding : PaneInteriorMetrics.phoneInset
  }

  public var body: some View {
    AgentConversationLayout(
      messageRoom: view.messages.isEmpty ? 0 : PaneInteriorMetrics.newestMessageRoom,
      asksForAnswer: asksForAnswer, noticeStays: !composerStops
    ) {
      transcript
      silence
      attention
      composer
      if showsConfiguration,
        let options = pane?.agent?.options.filter({ !AgentComposerControls.isComposerOption($0) }),
        !options.isEmpty
      {
        configuration(options)
      }
    }
    .background(style.face).foregroundStyle(style.ink)
    .overlayScrollersWithin()
    #if os(macOS)
      .environment(
        \.composerFocusReturn,
        ComposerFocusReturn {
          let selected = client.selectedPaneId
          if PopoverFocusReturn.reachesComposer(of: paneId, selectedPane: selected) {
            focusComposer()
          }
        })
    #endif
    .modifier(AgentAttachmentDropTarget(attachments: attachments, style: style))
    .task(id: prompt.isEmpty) {
      guard !prompt.isEmpty else { return }
      while !Task.isCancelled && !prompt.isEmpty {
        client.setDraft(paneId, active: true)
        do { try await Task.sleep(for: .milliseconds(ClientPolicy.draftBeatMs)) } catch { return }
      }
    }
    .modifier(PaneShownReport(client: client, paneId: paneId, isVisible: isVisible))
    #if os(macOS)
      .background(ComposerPlace(state: keyboard))
      .onChange(of: keyboard.takes, initial: true) { _, takes in
        takesKeyboard = takes
        if takes { restoreKeyboard() }
      }
      .onChange(of: client.selectedPaneId == paneId && isVisible, initial: true) { _, selected in
        if InitialComposerFocus.shared.claim(selectedAndShown: selected) {
          Task { @MainActor in focusComposer() }
        }
      }
      .onChange(of: promptFocused) { _, focused in promptFocusChanged(focused) }
    #endif
    .onDisappear {
      #if os(macOS)
        client.drafts.caret(for: paneId).reset()
        takesKeyboard = false
      #endif
      if !prompt.isEmpty { client.setDraft(paneId, active: false) }
    }
  }

  /// Whether a row that waits asks the person for an answer, which comes before what is only read.
  private var asksForAnswer: Bool {
    signIn != .hidden || view.permission != nil || view.elicitation != nil
  }

  /// Whether a row waits that the person only reads: what is to be sent, or a switch of harness.
  private var hasRowsToRead: Bool {
    AgentQueuePresentation.isShown(items: view.queue) || client.agentWebDrafts[paneId] != nil
      || client.harnessSwitchStatus(paneId) != nil
  }

  /// Whether the composer shows its stop control (`AgentComposerControls.action`).
  private var composerStops: Bool { pane?.state.isTurnRunning == true && !hidesComposer }

  /// The notice that the agent is silent, as tall as the layout gives it: whole, one row or gone.
  private var silence: some View {
    AgentPaneSlotLayout {
      ZStack {
        if let silentSince = pane?.agent?.silentSince {
          noOutput(since: silentSince, state: pane?.state)
        }
      }
    }
    .clipped()
  }

  /// What waits for the person, between the transcript and the composer.
  /// These rows are as tall as they are, and a short pane cannot hold them and the composer:
  /// they scroll in the room the composer leaves (`AgentConversationLayout`), and never push the
  /// composer out of the pane.
  @ViewBuilder private var attention: some View {
    if asksForAnswer || hasRowsToRead {
      ScrollView {
        VStack(spacing: 0) {
          // What the person only reads comes first, and what asks for an answer last: the rows
          // are scrolled to their end in a short pane, so the request's buttons are what shows.
          if AgentQueuePresentation.isShown(items: view.queue) { queue }
          if let draft = client.agentWebDrafts[paneId] {
            AgentWebElementAttachmentCard(
              draft: draft, style: style,
              remove: { client.discardWebAttachmentDraft(paneId) }
            )
            .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
          }
          if let status = client.harnessSwitchStatus(paneId) {
            AgentHarnessSwitchCard(status: status, style: style) {
              client.dismissHarnessSwitchFailure(paneId)
            }
            .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
          }
          if signIn != .hidden {
            AgentSignInCard(
              client: client, paneId: paneId, state: signIn, style: style, inset: inset)
          }
          if let permission = view.permission {
            AgentPermissionCard(
              client: client, request: permission, style: style, isVisible: isVisible
            )
            .id(permission.requestId)
            .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
          }
          if let elicitation = view.elicitation {
            AgentElicitationCard(
              client: client, request: elicitation, style: style, isVisible: isVisible
            )
            .id(elicitation.requestId)
            .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
          }
        }
      }
      // Short, the rows show their end: a request's buttons are under its text.
      .defaultScrollAnchor(.bottom)
    } else {
      Color.clear.frame(height: 0)
    }
  }

  private var transcript: some View {
    let entries = groupedEntries
    let rows = layoutRows
    let place = view.scroll.opening(rowIds: rows.ids)
    return ScrollViewReader { proxy in
      ScrollView {
        // Read here, once, and handed to the rows: a read inside the row closure makes every
        // row follow the pane, so each streamed chunk would invalidate each row of the transcript.
        let snapshot = TranscriptSnapshot(
          view: view, workspaceId: pane?.workspaceId ?? "", workspaceRoot: workspaceRoot)
        AgentTranscriptStack(layout: layout, rows: rows, place: place) {
          if view.hasOlderMessages {
            Button(AgentTranscriptLabels.loadEarlier) { client.loadOlderAgentMessages(paneId) }
              .buttonStyle(PanePillButtonStyle(.secondary, style: style))
          }
          if let notice = view.notice {
            Label(notice, systemImage: "exclamationmark.triangle")
              .font(style.captionFont).foregroundStyle(style.warning)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
        } row: { laid in
          // The newest row apart from the others: it alone is drawn again for each chunk.
          let newest = laid.upperBound == entries.count ? entries[laid].suffix(1) : []
          settledRows(entries[laid].dropLast(newest.count), in: snapshot)
          ForEach(newest) { placedEntry($0, in: snapshot) }
        } footer: {
          AgentSubagentWaitingStatus(entries: entries, style: style)
        }
        .padding(.horizontal, inset)
      }
      .liesAtBottom(opensAtEnd: place == .bottom)
      .startsAtEnd(place == .bottom)
      .onChange(of: style.bodyFont) { _, _ in layout.forgetMeasures() }
      .scrollPosition(id: $bottomVisibleId, anchor: .bottom)
      .onChange(of: bottomVisibleId) { _, _ in recordPlace() }
      .onChange(of: pin.isPinned) { _, _ in recordPlace() }
      .task { await restoreScroll(proxy) }
      .onDisappear { view.scroll.isRestoring = true }
      .keepsAtBottom(
        proxy, pin: $pin,
        content: TranscriptContent(
          revision: view.latestRevision, rows: view.messages.count, open: [subagents, thoughts]),
        laying: (layout, rows), composerHasKeyboard: promptFocused,
        onPersonScroll: cancelRestoration
      )
      // VoiceOver's and a switch's scroll, which no input of the pointer or keyboard tells.
      .accessibilityScrollAction { page(toward: $0, proxy) }
      .onChange(of: sends) { _, _ in
        // The person's message may reach the transcript together with the reply's first rows.
        pin.repin()
        cancelRestoration()
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
      }
      .onChange(of: newestRow) { old, new in
        // What the person sent is shown even from higher up; what the agent adds only to
        // someone who is following it.
        if old.id != new.id, view.messages.last?.role == .user { pin.repin() }
        guard follow.messagesChanged(isVisible: isVisible, staysAtBottom: pin.isPinned) else {
          return
        }
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
      }
      .onChange(of: view.harnessSwitch?.phase) { _, phase in
        // The conversation was handed to another harness and its rows are replaced: the person
        // reads it from its end, wherever the old one was left.
        guard phase == .restarted else { return }
        pin.repin()
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
      }
      .task(id: revealKey) {
        let key = revealKey
        guard follow.scrollsOnReveal(key) else { return }
        await Task.yield()
        guard !Task.isCancelled else { return }
        pin.repin()
        proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
        follow.revealed()
      }
    }
  }

  /// Rows before the newest, drawn by a view that is the same while none of them changed, so a
  /// streamed chunk evaluates the newest row and not the whole transcript.
  private func settledRows(
    _ entries: ArraySlice<AgentTranscriptEntry>, in snapshot: TranscriptSnapshot
  ) -> AgentSettledRows {
    AgentSettledRows(
      entries: Array(entries), snapshot: snapshot, style: style, open: [subagents, thoughts],
      row: { placedEntry($0, in: snapshot) })
  }

  private func placedEntry(_ entry: AgentTranscriptEntry, in snapshot: TranscriptSnapshot)
    -> AnyView
  {
    AnyView(transcriptEntry(entry, in: snapshot).reportsPlace(entry.id, to: layout))
  }

  private var layoutRows: AgentTranscriptRows {
    let entries = groupedEntries
    return AgentTranscriptRows(
      ids: entries.map(\.id), lines: { AgentTranscriptScroll.lines(entries[$0]) })
  }

  private func page(toward edge: Edge, _ proxy: ScrollViewProxy) {
    guard edge == .top || edge == .bottom else { return }
    cancelRestoration()
    switch AgentTranscriptScroll.page(groupedEntries, from: bottomVisibleId, up: edge == .top) {
    case .bottom:
      pin.repin()
      proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
    case .row(let id):
      pin.release()
      layout.head(for: id, of: layoutRows)
      proxy.scrollTo(id, anchor: .bottom)
      layout.arrive(layoutRows, isPinned: pin.isPinned)
    }
  }

  /// A pinned transcript is left at its end, whatever row the viewport reports there.
  private func recordPlace() {
    guard !view.scroll.isRestoring else { return }
    if #available(macOS 15, iOS 18, *), pin.isPinned {
      view.scroll.record(bottomVisibleId: AgentConversationFollow.bottomAnchor)
    } else {
      view.scroll.record(bottomVisibleId: bottomVisibleId)
    }
  }

  /// The person scrolled or sent a message before the view was back in its place: theirs stays.
  private func cancelRestoration() {
    guard view.scroll.isRestoring else { return }
    view.scroll.isRestoring = false
    recordPlace()
  }

  /// The view is new each time its workspace is shown: go back to where the person left it. On the
  /// Mac the layout puts that row in place in its first pass, and the jumps answer what arrives
  /// meanwhile, a newer page say. A lazy stack estimates the heights of rows not laid out yet, so
  /// one jump only gets near a row; the next ones, once rows have been laid out, land closer.
  private func restoreScroll(_ proxy: ScrollViewProxy) async {
    view.scroll.isRestoring = true
    view.scroll.forgetRowThatIsGone(rowIds: groupedEntries.map(\.id))
    pin = .opened(on: view.scroll, rowIds: groupedEntries.map(\.id))
    for _ in 0..<AgentTranscriptScroll.restorePasses {
      // Sleep throws only when the view goes away, which ends the restore.
      do { try await Task.sleep(for: .milliseconds(AgentTranscriptScroll.restorePassMs)) } catch {
        return
      }
      guard view.scroll.isRestoring else { return }
      let rows = groupedEntries.map(\.id)
      view.scroll.forgetRowThatIsGone(rowIds: rows)
      switch view.scroll.restoration(rowIds: rows) {
      case .bottom:
        pin.repin()
        // At once: a scroll by SwiftUI comes later, when the person may have scrolled away.
        if !layout.scroller.moveToEnd() {
          proxy.scrollTo(AgentConversationFollow.bottomAnchor, anchor: .bottom)
        }
      case .row(let id):
        layout.head(for: id, of: layoutRows)
        proxy.scrollTo(id, anchor: .bottom)
      }
    }
    // The view can go away as the last pause ends, which then does not throw. The next view is to
    // find it restoring.
    guard !Task.isCancelled, view.scroll.isRestoring else { return }
    layout.arrive(layoutRows, isPinned: pin.isPinned)
    view.scroll.isRestoring = false
  }

  /// Type-erased so subagent rows can hold nested subagent rows. It reads no observable state:
  /// what a row needs of the pane is in `snapshot`.
  private func transcriptEntry(_ entry: AgentTranscriptEntry, in snapshot: TranscriptSnapshot)
    -> AnyView
  {
    switch entry {
    case .message(let message):
      AnyView(
        AgentTranscriptRow(
          message: message, revision: snapshot.view.revision(of: message.localId),
          workspaceId: snapshot.workspaceId, workspaceRoot: snapshot.workspaceRoot, style: style,
          thoughts: $thoughts
        ).equatable())
    case .subagent(let group):
      AnyView(
        AgentSubagentRow(
          group: group, style: style, disclosure: $subagents,
          entry: { transcriptEntry($0, in: snapshot) }))
    }
  }

  private var newestRow: AgentTranscriptNewest {
    AgentTranscriptNewest(count: view.messages.count, id: view.messages.last?.localId)
  }

  private var revealKey: AgentConversationFollow.RevealKey {
    AgentConversationFollow.RevealKey(
      isVisible: isVisible, permissionId: view.permission?.requestId,
      elicitationId: view.elicitation?.requestId)
  }

  private var queue: some View {
    let presentation = AgentQueuePresentation(items: view.queue, paused: view.queuePaused)
    return VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
      HStack {
        Label(
          presentation.summary,
          systemImage: view.queuePaused
            ? "pause.circle" : "text.line.last.and.arrowtriangle.forward")
        Spacer()
        if view.queuePaused {
          Button(AgentQueuePresentation.resumeTitle) { client.resumeAgentQueue(paneId) }
            .buttonStyle(PanePillButtonStyle(.primary, style: style))
        }
      }.font(style.captionFont.weight(.semibold))
      ForEach(presentation.rows, id: \.promptId) { row in
        HStack(spacing: PaneInteriorMetrics.compactSpacing) {
          VStack(alignment: .leading, spacing: 2) {
            if let sender = row.sender {
              Text(sender).font(style.captionFont.weight(.semibold))
            }
            Text(row.text).font(style.captionFont).lineLimit(2)
            if let count = row.attachmentCount {
              Label("\(count)", systemImage: "paperclip").font(style.captionFont)
            }
          }
          Spacer()
          unavailableSteer
          Button(role: .destructive) {
            #if os(macOS)
              guard PopoverPress.mayEnd(NSApp.currentEvent) else { return }
            #endif
            client.removeQueuedPrompt(paneId, promptId: row.promptId)
          } label: {
            Image(systemName: "xmark").foregroundStyle(style.secondary)
          }
          .buttonStyle(.plain).accessibilityLabel(AgentQueuePresentation.removeTitle)
        }
      }
    }
    .padding(PaneInteriorMetrics.cardPadding)
    .paneInteriorFill(style.canvas)
    .padding(.horizontal, inset).padding(.bottom, PaneInteriorMetrics.rowSpacing)
  }

  private func noOutput(since: String, state: PaneState?) -> some View {
    TimelineView(.periodic(from: .now, by: 1)) { timeline in
      let presentation = AgentSilencePresentation(
        silentSince: since, paneState: state, now: timeline.date)
      let title = Label(
        presentation.title,
        systemImage: presentation.escalated ? "clock.badge.exclamationmark" : "clock"
      )
      .font(style.headingFont)
      .foregroundStyle(presentation.escalated ? style.warning : style.secondary)
      let cancel = Button(AgentSilencePresentation.cancelTurnTitle, role: .destructive) {
        client.cancelAgent(paneId)
      }
      .buttonStyle(PanePillButtonStyle(.destructive, style: style))
      ViewThatFits(in: .vertical) {
        VStack(alignment: .leading, spacing: PaneInteriorMetrics.compactSpacing) {
          title
          Text(presentation.detail)
            .font(style.captionFont).foregroundStyle(style.secondary)
          HStack {
            Spacer()
            cancel
          }
        }
        .padding(PaneInteriorMetrics.cardPadding)
        .paneInteriorFill(style.canvas)
        // The one-row form of a pane too short for the card and the newest message.
        HStack(spacing: PaneInteriorMetrics.compactSpacing) {
          title.lineLimit(1).truncationMode(.tail)
          Spacer(minLength: 0)
          cancel.fixedSize()
        }
        .padding(.horizontal, PaneInteriorMetrics.cardPadding)
      }
      .padding(.horizontal, inset)
      .padding(.bottom, PaneInteriorMetrics.rowSpacing)
      .accessibilityIdentifier("agent-no-output")
    }
  }

  @ViewBuilder private var unavailableSteer: some View {
    let button = Button(AgentQueuePresentation.sendNowTitle) {}.buttonStyle(.borderless)
      .disabled(!AgentQueuePresentation.sendNowAvailable)
      .accessibilityHint(AgentQueuePresentation.sendNowHint)
    #if os(macOS)
      button.help(AgentQueuePresentation.sendNowHint)
    #else
      button
    #endif
  }

  private var hidesComposer: Bool {
    hidesComposerOfRecord && pane.map(MoveRecord.isOf) == true
  }

  /// The composer, which a record does not have where the host says so: its session moved to
  /// another computer, and the engine refuses what is typed (contract 26, section 5.5). The empty
  /// row keeps its place for the layout, which counts its rows. A host that does not draw the
  /// record keeps the composer.
  @ViewBuilder private var composer: some View {
    if hidesComposer {
      Color.clear.frame(height: 0)
    } else {
      AgentComposer(
        client: client, paneId: paneId, style: style, prompt: promptBinding,
        attachments: attachments, focus: $promptFocused, harnessControl: harnessControl,
        connected: client.connected, submit: submit
      )
      .padding(.horizontal, inset).padding(.vertical, PaneInteriorMetrics.cardVerticalPadding)
    }
  }

  private func configuration(_ options: [ConfigOption]) -> some View {
    HStack(spacing: PaneInteriorMetrics.compactSpacing) {
      ForEach(options, id: \.id) { option in
        if option.type == .select {
          Menu {
            ForEach(option.options, id: \.value) { choice in
              Button(choice.name) {
                client.setAgentConfig(paneId, configId: option.id, value: .v0(choice.value))
              }
            }
          } label: {
            Label(configValue(option.currentValue), systemImage: configIcon(option))
          }
          .disabled(pane?.agent?.operation != nil)
        } else if case .v1(let enabled) = option.currentValue {
          Button {
            client.setAgentConfig(paneId, configId: option.id, value: .v1(!enabled))
          } label: {
            Label(option.name, systemImage: enabled ? "bolt.fill" : "bolt")
          }
          .disabled(pane?.agent?.operation != nil)
        }
      }
      Spacer()
      if pane?.agent?.operation != nil { ProgressView().controlSize(.small) }
    }.font(style.captionFont).tint(style.ink).padding(.horizontal, inset)
      .padding(.bottom, PaneInteriorMetrics.cardVerticalPadding)
  }

  #if os(macOS)
    /// A composer that had the keyboard when its tab was closed, or when a pane beside it was
    /// selected, has it back when its pane is selected and shown again, with nothing over the
    /// panes. The cursor is where it was, or after the draft when the field is drawn anew. Only on
    /// the Mac: a phone or a tablet raises its software keyboard when a field takes focus, which
    /// the person asks for by tapping.
    private func restoreKeyboard() {
      Task { @MainActor in
        // The pane can have been left again or covered before this runs; the note then stays for
        // the next time. So does that of a composer that kept the keyboard under an overlay.
        guard client.selectedPaneId == paneId, takesKeyboard, client.drafts.hadFocus(paneId)
        else { return }
        focusComposer()
      }
    }

    private func focusComposer() {
      let caret = client.drafts.caret(for: paneId)
      guard !promptFocused, !caret.hasKeyboard else { return }
      caret.keep(in: prompt)
      let asked = returning.ask()
      promptFocused = true
      Task { @MainActor in
        // The cursor is placed when the field takes the keyboard. The note and the place stay for
        // the next time if it never does.
        do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
        returning.waited(for: asked)
      }
    }

    /// The field has the keyboard, or has it no more. It gets it a moment after it was asked to, and
    /// only then is the note answered and the cursor placed.
    private func promptFocusChanged(_ focused: Bool) {
      let caret = client.drafts.caret(for: paneId)
      let returned =
        focused
        && returning.took(
          wholeDraftSelected: caret.selectsAll, hasPlacedCursor: caret.hasPlacedCursor)
      let late = client.drafts.focusChanged(
        focused, returned: returned, for: paneId, selected: client.selectedPaneId == paneId)
      if let late {
        client.paneKeyboards.composerLeft(took: late == .took, selected: client.selectedPaneId)
      }
      guard late != .took else { return }
      // The person left and came back before this was told: the composer is still to have it.
      guard focused else { return restoreKeyboard() }
      let place = caret.takeKept() ?? .max
      // A field that takes the keyboard selects what is typed, and the next key would replace it.
      if returned { caret.giveBack(min(place, prompt.count), in: prompt) }
    }
  #endif

  private func submit() {
    let catalog = client.slashCatalog(paneId: paneId)
    let sent = client.drafts.submit(
      paneId, to: client, expanding: catalog.prompt(for:), beforeSend: onExplicitRemoteAction)
    if sent {
      sends += 1
      promptFocused = true
    }
  }

  private func configValue(_ value: ConfigValue) -> String {
    switch value {
    case .v0(let text): text
    case .v1(let enabled): enabled ? "On" : "Off"
    }
  }

  private func configIcon(_ option: ConfigOption) -> String {
    if option.isModel { return "cpu" }
    return option.isEffort ? "brain" : "slider.horizontal.3"
  }
}
