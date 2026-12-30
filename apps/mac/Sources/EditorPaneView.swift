import SoyehtClient
import SoyehtProtocol
import SwiftUI

struct EditorPaneView: View {
  @Bindable var client: EngineClient
  @Environment(EditorInputPreferences.self) private var inputPreferences
  let pane: Pane
  let headerDrag: PaneHeaderDragConfiguration?
  /// False when the layout gives the editor only its compact floor: the code keeps the width.
  let projectPanelFits: Bool
  /// Only the editor on screen answers Cmd+Shift+E.
  let isVisible: Bool
  @State private var selectedPosition: TextPosition?
  @State private var showHistory = false
  @State private var showConflict = false
  @State private var references: [FileLocation] = []
  @State private var showReferences = false
  @State private var languageStatus: LspServerStatus?
  @State private var showDiff = false
  @State private var vimMode = EditorVimMode.normal
  @State private var vimCommandLine: String?
  @State private var navigationTask = LatestTask()

  private var view: EditorFileView? {
    client.editorFiles.values.first { $0.file.paneId == pane.paneId }
  }

  private var showsProjectPanel: Bool {
    inputPreferences.projectPanel(for: pane.workspaceId).isShown(fits: projectPanelFits)
  }

  /// Hides a visible panel, else keeps it open for this workspace; the layout then stacks or
  /// tabs the panes to make room (`PaneLayoutFit`).
  private func toggleProjectPanel() {
    inputPreferences.setProjectPanel(.toggled(from: showsProjectPanel), for: pane.workspaceId)
  }

  private var currentDiff: FileDiffResult? { view?.readyDiff }

  private func fileNotices(_ notices: [FileNotice], of view: EditorFileView) -> some View {
    FileNoticeBanners(notices, paneId: pane.paneId, style: .mac) {
      switch $0 {
      case .compareVersions: showConflict = true
      case .keepDraft, .useDisk, .saveAgain: client.performFileNotice($0, of: view.file)
      }
    }
  }

  var body: some View {
    VStack(spacing: PaneLayoutContentMetrics.paneStackSpacing) {
      EditorPaneHeader(
        file: view?.file, branch: branch,
        projectPanelShown: showsProjectPanel, toggleProjectPanel: toggleProjectPanel,
        showHistory: { showHistory = true },
        showConflict: { showConflict = true }, showDiff: { showDiff = true },
        diffReady: currentDiff != nil, diffProblem: view?.diffProblem,
        state: FileState(view), headerDrag: headerDrag)
      if let view {
        // The order: a conflict, what paused typing, then a save that failed.
        let notices = view.notices(
          offering: FileNoticeAction.editorPane, canChoose: client.offersConflictChoice)
        fileNotices(notices.filter { $0.kind == .conflict }, of: view)
        if let refusal = view.refusal, let text = client.editorPauseText(view) {
          EditorBanner(
            text: text,
            actionTitle: refusal.offersDiscard ? ClientPolicy.editorEditsDiscard : "",
            actionHelp: "\(ClientPolicy.editorEditsDiscard) (⇧⌘⌫)",
            retry: refusal.offersRetry
              ? { client.retryRefusedEditorEdits(view.file.fileId) } : nil,
            action: { client.askToDiscardRefusedEdits(in: view.file.fileId) })
        }
        fileNotices(notices.filter { $0.kind != .conflict }, of: view)
        EditorPaneBody(
          client: client, view: view, showsProjectPanel: showsProjectPanel,
          selectedPosition: $selectedPosition, navigationTarget: client.editorNavigationTarget,
          languageStatus: languageStatus, diff: currentDiff.map(EditorDiffPresentation.init),
          vimEnabled: inputPreferences.vimEnabled, vimMode: $vimMode,
          vimCommandLine: $vimCommandLine,
          definition: openDefinition, findReferences: findReferences,
          load: client.editorPaneLoad(pane.paneId), retry: loadPage
        )
      } else {
        EditorLoadStateView(load: client.editorPaneLoad(pane.paneId), retry: loadPage)
      }
    }
    .padding(PaneLayoutContentMetrics.paneCardInset)
    .paneShell()
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .accessibilityIdentifier("editor-pane")
    .editorDiscardSheet(client: client, view: view)
    .appSheet(isPresented: $showHistory) {
      if let file = view?.file { EditorHistorySheet(client: client, file: file) }
    }
    .appSheet(isPresented: $showConflict) {
      if let file = view?.file, file.conflicted {
        EditorConflictSheet(client: client, file: file)
      }
    }
    // A choice made on another device ends the question this sheet asks.
    .onChange(of: view?.file.conflicted) { _, conflicted in
      if conflicted != true { showConflict = false }
    }
    .appSheet(isPresented: $showReferences) {
      EditorReferencesSheet(client: client, items: references, isPresented: $showReferences)
    }
    .appSheet(isPresented: $showDiff) {
      if let file = view?.file, let diff = currentDiff {
        EditorDiffSheet(file: file, result: diff, isPresented: $showDiff)
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: .toggleSoyehtProjectPanel)) { _ in
      if isVisible { toggleProjectPanel() }
    }
    .onChange(of: isVisible) { _, visible in
      if !visible { navigationTask.cancel() }
    }
    .onDisappear { navigationTask.cancel() }
    .task(id: languageStatusKey) { await pollLanguageStatus() }
    .task(id: diffKey) {
      if let fileId = view?.file.fileId { await client.loadEditorDiff(fileId: fileId) }
    }
    .task(id: viewportLoadKey) { await client.loadEditorPane(pane.paneId, refreshing: false) }
  }

  private var branch: String? {
    client.tasks.first {
      $0.workspaceId == pane.workspaceId && $0.worktree?.path == pane.cwd
    }?.worktree?.branch
  }

  private var languageStatusKey: String {
    guard isVisible, let file = view?.file else { return "none:\(client.connectionRevision)" }
    return "\(file.workspaceId):\(file.language.rawValue):\(client.connectionRevision)"
  }

  private var diffKey: String {
    guard let file = view?.file else { return "none:\(client.connectionRevision)" }
    return "\(file.fileId):\(file.revision):\(view?.viewport != nil):\(client.connectionRevision)"
  }

  private var viewportLoadKey: String {
    let held = view.map { "\($0.file.fileId):\($0.viewport == nil)" } ?? "none"
    return "\(pane.paneId):\(held):\(client.connectionRevision)"
  }

  /// Reads the first page, also for a pane whose file this client does not hold yet. A failure
  /// is the pane's state (`EditorPaneLoad`), shown with a retry, never a spinner that stays.
  private func loadPage() {
    Task { await client.loadEditorPane(pane.paneId, refreshing: false) }
  }

  /// Only a pane that is shown asks: a hidden one stays mounted.
  private func pollLanguageStatus() async {
    guard isVisible, let file = view?.file else { return }
    while !Task.isCancelled {
      let status: LspServerStatus?
      do {
        let result = try await client.languageServerStatus(
          workspaceId: file.workspaceId, language: file.language)
        status = result.servers.first { $0.language == file.language }
      } catch {
        status = nil
      }
      guard !Task.isCancelled else { return }
      languageStatus = status
      do { try await Task.sleep(for: .seconds(2)) } catch { return }
    }
  }

  private func openDefinition(_ position: TextPosition) {
    guard let file = view?.file else { return }
    navigationTask.run(
      {
        try await client.editorDefinition(
          fileId: file.fileId, revision: file.revision, position: position
        ).location
      },
      then: { location in
        guard let location else {
          client.problem = "No definition was found at this position."
          return
        }
        // Opening may hide this pane, which cancels `navigationTask`: it runs on its own.
        Task {
          do {
            _ = try await client.openEditorLocation(location)
          } catch { client.problem = error.localizedDescription }
        }
      },
      onFailure: { client.problem = $0.localizedDescription })
  }

  private func findReferences(_ position: TextPosition) {
    guard let file = view?.file else { return }
    navigationTask.run(
      {
        try await client.editorReferences(
          fileId: file.fileId, revision: file.revision, position: position
        ).items
      },
      then: { items in
        references = items
        showReferences = true
      },
      onFailure: { client.problem = $0.localizedDescription })
  }
}

private struct EditorPaneHeader: View {
  let file: SoyehtProtocol.FileDocument?
  let branch: String?
  let projectPanelShown: Bool
  let toggleProjectPanel: () -> Void
  let showHistory: () -> Void
  let showConflict: () -> Void
  let showDiff: () -> Void
  let diffReady: Bool
  let diffProblem: String?
  let state: FileState
  let headerDrag: PaneHeaderDragConfiguration?

  var body: some View {
    HStack(spacing: MacTheme.Space.x7) {
      Button(action: toggleProjectPanel) {
        Image(systemName: "sidebar.left").font(
          .system(size: MacTheme.TypeScale.control, weight: .medium))
      }
      .buttonStyle(.plain)
      .foregroundStyle(projectPanelShown ? MacTheme.accent : MacTheme.secondary)
      .help(projectPanelShown ? "Hide Project Panel (⇧⌘E)" : "Show Project Panel (⇧⌘E)")
      .accessibilityLabel(projectPanelShown ? "Hide project panel" : "Show project panel")
      .accessibilityIdentifier("editor-project-panel-toggle")
      Image(systemName: "doc.text")
        .font(.system(size: MacTheme.TypeScale.control, weight: .medium))
        .foregroundStyle(MacTheme.ink)
      Text(pathLabel)
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
        .foregroundStyle(MacTheme.ink).lineLimit(1).truncationMode(.head)
      Spacer(minLength: MacTheme.Space.x8)
      if let branch {
        Image(systemName: "arrow.triangle.branch")
          .font(.system(size: MacTheme.TypeScale.small, weight: .medium)).foregroundStyle(
            MacTheme.muted)
        Text(branch).font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.muted)
      }
      Button(action: showHistory) {
        Image(systemName: "clock.arrow.circlepath")
          .font(.system(size: MacTheme.TypeScale.small, weight: .medium))
      }
      .buttonStyle(.plain).foregroundStyle(MacTheme.secondary).help("File history")
      Button(action: showDiff) {
        Image(systemName: "rectangle.split.2x1")
          .font(.system(size: MacTheme.TypeScale.small, weight: .medium))
      }
      .buttonStyle(.plain)
      .foregroundStyle(diffProblem == nil ? MacTheme.secondary : MacTheme.danger)
      .disabled(!diffReady)
      .help(diffProblem ?? "Compare the current buffer with HEAD")
      if state == .conflict {
        Button(action: showConflict) {
          Text(state.word).font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        }
        .buttonStyle(.plain).foregroundStyle(state.tone.color)
        .help(ClientPolicy.editorConflictCompare)
      } else {
        Text(state.word).font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(state.tone.color)
      }
    }
    .padding(.horizontal, MacTheme.Space.x12)
    .frame(height: PaneLayoutContentMetrics.editorHeaderHeight)
    .contentShape(Rectangle())
    .paneInteriorSeparator(MacTheme.border)
    .paneHeaderDrag(headerDrag)
  }

  private var pathLabel: String {
    guard let file else { return "Editor" }
    return file.path.split(separator: "/").joined(separator: " › ")
  }
}

private struct EditorPaneBody: View {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let showsProjectPanel: Bool
  @Binding var selectedPosition: TextPosition?
  let navigationTarget: EditorNavigationTarget?
  let languageStatus: LspServerStatus?
  let diff: EditorDiffPresentation?
  let vimEnabled: Bool
  @Binding var vimMode: EditorVimMode
  @Binding var vimCommandLine: String?
  let definition: (TextPosition) -> Void
  let findReferences: (TextPosition) -> Void
  let load: EditorPaneLoad
  let retry: () -> Void

  var body: some View {
    HStack(spacing: 0) {
      if showsProjectPanel {
        EditorProjectPanel(
          client: client, workspaceId: view.file.workspaceId, activePath: view.file.path
        ).id(view.file.workspaceId)
      }
      VStack(spacing: 0) {
        EditorTabBar(client: client, selected: view.file)
        if let refusal = client.editorOpenRefusal(in: view.file.workspaceId) {
          EditorRefusalView(refusal: refusal)
        } else if load == .ready {
          EditorCodeViewport(
            client: client, view: view, selectedPosition: $selectedPosition,
            navigationTarget: navigationTarget,
            diff: diff, vimEnabled: vimEnabled, vimMode: $vimMode,
            vimCommandLine: $vimCommandLine, definition: definition,
            findReferences: findReferences)
        } else {
          EditorLoadStateView(load: load, retry: retry)
        }
        if view.review != nil {
          EditorAgentReviewBar(
            client: client, view: view, selectedPosition: selectedPosition)
        }
        EditorStatusBar(
          view: view,
          connectionNotice: client.editorConnectionNotice(view, caret: selectedPosition),
          selectedPosition: selectedPosition, lsp: languageStatus, diff: diff,
          vimEnabled: vimEnabled, vimMode: vimMode, vimCommandLine: vimCommandLine,
          onReviewTrust: client.projectTrust.isRestricted(view.file.workspaceId)
            ? { client.projectTrust.requestReview(view.file.workspaceId) } : nil)
      }
    }
    .background(MacTheme.face)
    .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control))
  }
}

private struct EditorCodeViewport: View {
  @Bindable var client: EngineClient
  let view: EditorFileView
  @Binding var selectedPosition: TextPosition?
  let navigationTarget: EditorNavigationTarget?
  let diff: EditorDiffPresentation?
  let vimEnabled: Bool
  @Binding var vimMode: EditorVimMode
  @Binding var vimCommandLine: String?
  let definition: (TextPosition) -> Void
  let findReferences: (TextPosition) -> Void
  @State private var find: EditorFindController?
  @State private var previewFits = false
  @Environment(EditorInputPreferences.self) private var inputPreferences

  var body: some View {
    VStack(spacing: 0) {
      if let find, find.isPresented {
        EditorFindBar(client: client, find: find, revision: view.file.revision)
      }
      HStack(spacing: 0) {
        EditorNativeViewport(
          client: client, view: view, selectedPosition: $selectedPosition,
          navigationTarget: navigationTarget,
          diffMarkers: diff?.gutterMarkers(lineCount: view.file.lineCount) ?? [:],
          agentReviewLines: reviewPresentation?.gutterLines(lineCount: view.file.lineCount) ?? [],
          agentCursors: Array(view.agentCursors.values),
          vimEnabled: vimEnabled, vimMode: $vimMode, vimCommandLine: $vimCommandLine,
          onDefinition: definition, onReferences: findReferences, find: find,
          softWrap: inputPreferences.softWrap,
          onToggleSoftWrap: { inputPreferences.setSoftWrap(!inputPreferences.softWrap) },
          onDiscardRefusedEdits: { client.askToDiscardRefusedEdits(in: view.file.fileId) }
        )
        .background(MacTheme.face)
        if view.file.language == .markdown, let viewport = view.viewport,
          previewFits
        {
          Rectangle().fill(MacTheme.well).frame(width: 1)
          EditorMarkdownPreview(viewport: viewport)
        }
      }
      .onGeometryChange(for: CGFloat.self) {
        $0.size.width
      } action: { width in
        // The view is drawn again only when the preview appears or goes, not at every width.
        let fits = MacPaneLayoutMetrics.editorShowsPreview(textAreaWidth: width)
        if fits != previewFits { previewFits = fits }
      }
    }
    .task(id: view.file.fileId) {
      if find?.fileId != view.file.fileId {
        find = EditorFindController(client: client, fileId: view.file.fileId)
      }
    }
  }

  private var reviewPresentation: EditorAgentReviewPresentation? {
    view.review.map {
      EditorAgentReviewPresentation(
        $0, fallbackName: view.agentCursors[$0.paneId]?.name ?? "Agent")
    }
  }
}

struct EditorAgentReviewBar: View {
  @Bindable var client: EngineClient
  let view: EditorFileView
  let selectedPosition: TextPosition?
  @State private var resolvingHunkId: String?
  @State private var showComment = false

  private var presentation: EditorAgentReviewPresentation? {
    view.review.map {
      EditorAgentReviewPresentation(
        $0, fallbackName: view.agentCursors[$0.paneId]?.name ?? "Agent")
    }
  }

  var body: some View {
    if let presentation {
      VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
        HStack(spacing: MacTheme.Space.x8) {
          Image(systemName: "person.crop.circle.badge.checkmark")
            .font(.system(size: MacTheme.TypeScale.control, weight: .semibold)).foregroundStyle(
              MacTheme.accent)
          Text(
            "Review \(presentation.hunks.count) agent \(presentation.hunks.count == 1 ? "change" : "changes")"
          )
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
          Spacer(minLength: 0)
          Button(commentLabel) { showComment = true }
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
            .buttonStyle(.paneSecondary)
            .disabled(selectedPosition == nil)
        }
        ScrollView(.horizontal) {
          HStack(spacing: MacTheme.Space.x8) {
            ForEach(presentation.hunks) { hunk in
              EditorAgentReviewHunkCard(
                hunk: hunk, busy: resolvingHunkId != nil,
                accept: { resolve(hunk, accept: true) },
                reject: { resolve(hunk, accept: false) })
            }
          }
        }
        .scrollIndicators(.hidden)
      }
      .padding(.horizontal, MacTheme.Space.x10).padding(.vertical, MacTheme.Space.x8)
      .background(MacTheme.canvas)
      .appSheet(isPresented: $showComment) {
        EditorReviewCommentSheet(
          client: client, fileId: view.file.fileId, position: selectedPosition,
          isPresented: $showComment)
      }
    }
  }

  private var commentLabel: String {
    selectedPosition.map { "Comment on line \(UInt64($0.line) + 1)" } ?? "Select a line"
  }

  private func resolve(_ hunk: EditorAgentReviewHunk, accept: Bool) {
    guard let review = view.review else { return }
    resolvingHunkId = hunk.id
    Task { @MainActor in
      defer { resolvingHunkId = nil }
      do {
        if accept {
          _ = try await client.acceptEditorReview(
            fileId: view.file.fileId, hunkId: hunk.id, baseRevision: review.revision)
        } else {
          _ = try await client.rejectEditorReview(
            fileId: view.file.fileId, hunkId: hunk.id, baseRevision: review.revision)
        }
      } catch { client.problem = error.localizedDescription }
    }
  }
}

private struct EditorAgentReviewHunkCard: View {
  let hunk: EditorAgentReviewHunk
  let busy: Bool
  let accept: () -> Void
  let reject: () -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x8) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text("\(hunk.authorName) · line \(identifier: UInt64(hunk.line) + 1)")
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
          .foregroundStyle(MacTheme.ink)
        Text(hunk.summary.isEmpty ? "Agent change" : hunk.summary)
          .font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
          .lineLimit(1).frame(maxWidth: 210, alignment: .leading)
      }
      Text("\(hunk.changedLineCount)")
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
        .foregroundStyle(MacTheme.accent)
      Button("Accept", action: accept)
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        .buttonStyle(.panePrimary).disabled(busy)
      Button("Reject", action: reject)
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        .buttonStyle(.paneSecondary).disabled(busy)
    }
    .padding(.horizontal, MacTheme.Space.x10)
    .frame(height: PaneLayoutContentMetrics.editorReviewHeight)
    .background(MacTheme.agentBlue, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
  }
}

private struct EditorReviewCommentSheet: View {
  let client: EngineClient
  let fileId: String
  let position: TextPosition?
  @Binding var isPresented: Bool
  @State private var comment = ""
  @State private var failure = SheetFailure()

  private var contentReady: Bool {
    !comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
  }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      Text("Request a change on line \(identifier: UInt64(position?.line ?? 0) + 1)")
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      Text("The request goes to the agent that authored the pending change.")
        .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
      TextEditor(text: $comment)
        .font(MacTheme.ui(MacTheme.TypeScale.caption)).scrollContentBackground(.hidden)
        .floatingField(textArea: true).frame(minHeight: 120)
        .keepsHostPathsOut(of: $comment, for: client)
      SheetFailureText(failure, style: MacTheme.agentConversation)
      HStack {
        Spacer()
        Button("Cancel") { failure.close { isPresented = false } }.buttonStyle(.floatingSecondary)
        Button("Send request", action: submit)
          .buttonStyle(.floatingPrimary).disabled(!contentReady || failure.isBusy)
      }
    }
    .padding(MacTheme.Space.x16).macSheetSurface(.reviewComment)
    .closesOnEscape { failure.close { isPresented = false } }
    .foregroundStyle(MacTheme.ink).onDisappear { failure.close() }
  }

  private func submit() {
    guard let position, !failure.isBusy else { return }
    let body = comment.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !body.isEmpty else { return }
    failure.run(in: client) {
      let range = SoyehtProtocol.TextRange(start: position, end: position)
      let result = try await client.commentOnEditorReview(
        fileId: fileId, range: range, body: body)
      if !result.delivered { client.problem = "The author pane is no longer available." }
    } ifStillOpen: {
      failure.close { isPresented = false }
    }
  }
}

private struct EditorDiffSheet: View {
  let file: SoyehtProtocol.FileDocument
  let result: FileDiffResult
  @Binding var isPresented: Bool

  private var presentation: EditorDiffPresentation { EditorDiffPresentation(result) }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      header
      columnLabels
      if presentation.rows.isEmpty {
        emptyState
      } else {
        diffRows
      }
    }
    .padding(MacTheme.Space.x14).macSheetSurface(.editorDiff)
    .closesOnEscape { isPresented = false }
    .foregroundStyle(MacTheme.ink)
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x10) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x3) {
        Text("Changes against HEAD")
          .font(MacTheme.ui(MacTheme.TypeScale.title, weight: .bold))
        Text(file.path)
          .font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.secondary)
      }
      Spacer()
      Text(changeSummary)
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .bold))
        .foregroundStyle(MacTheme.secondary)
      Button("Done") { isPresented = false }.buttonStyle(.paneSecondary)
    }
  }

  private var columnLabels: some View {
    HStack(spacing: 1) {
      diffColumnLabel("HEAD")
      diffColumnLabel("CURRENT BUFFER")
    }
  }

  private var diffRows: some View {
    ScrollView([.horizontal, .vertical]) {
      LazyVStack(spacing: 1) {
        ForEach(presentation.rows) { row in
          HStack(spacing: 1) {
            EditorDiffCell(side: row.old, kind: row.kind, current: false, blame: nil)
            EditorDiffCell(
              side: row.new, kind: row.kind, current: true,
              blame: row.new.line.flatMap { presentation.blameByLine[$0] })
          }
        }
      }
    }
    .paneWell(radius: MacTheme.Radius.control)
  }

  private var emptyState: some View {
    VStack(spacing: MacTheme.Space.x8) {
      Image(systemName: "checkmark.circle")
        .font(.system(size: 24, weight: .medium)).foregroundStyle(MacTheme.success)
      Text("The current buffer matches HEAD")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .bold))
        .foregroundStyle(MacTheme.secondary)
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .paneWell(radius: MacTheme.Radius.control)
  }

  private func diffColumnLabel(_ label: String) -> some View {
    Text(label).font(MacTheme.ui(MacTheme.TypeScale.micro, weight: .bold))
      .tracking(0.8).foregroundStyle(MacTheme.secondary)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, MacTheme.Space.x10).frame(height: 22)
  }

  private var changeSummary: String {
    let changed = presentation.rows.filter { $0.kind != .context }.count
    return "\(changed) changed \(changed == 1 ? "line" : "lines")"
  }
}

private struct EditorDiffCell: View {
  let side: EditorDiffSide
  let kind: EditorDiffRowKind
  let current: Bool
  let blame: FileBlame?

  var body: some View {
    HStack(spacing: 0) {
      Text(side.line.map { "\(UInt64($0) + 1)" } ?? "")
        .font(MacTheme.mono(MacTheme.TypeScale.small)).foregroundStyle(MacTheme.muted)
        .frame(width: 38, alignment: .trailing).padding(.trailing, MacTheme.Space.x6)
      Text(prefix)
        .font(MacTheme.mono(MacTheme.TypeScale.small, weight: .bold))
        .foregroundStyle(markerColor).frame(width: 14)
      Text(side.text ?? "")
        .font(MacTheme.mono(11.5)).foregroundStyle(MacTheme.ink)
        .frame(minWidth: 390, maxWidth: .infinity, alignment: .leading)
      if let author = side.author {
        Text(author.name).font(MacTheme.ui(MacTheme.TypeScale.micro, weight: .bold))
          .foregroundStyle(MacTheme.secondary).padding(.horizontal, MacTheme.Space.x6)
      }
    }
    .frame(height: 20).background(cellBackground)
    .help(blameHelp)
  }

  private var prefix: String {
    switch (kind, current) {
    case (.added, true): "+"
    case (.removed, false): "−"
    case (.modified, true): "+"
    case (.modified, false): "−"
    default: " "
    }
  }

  private var markerColor: Color {
    switch kind {
    case .added: MacTheme.diffAdded
    case .removed: MacTheme.danger
    case .modified: MacTheme.warning
    case .context: MacTheme.muted
    }
  }

  private var cellBackground: Color {
    guard side.text != nil else { return MacTheme.well.opacity(0.45) }
    switch kind {
    case .added: return current ? MacTheme.diffAdded.opacity(0.12) : MacTheme.face
    case .removed: return current ? MacTheme.face : MacTheme.danger.opacity(0.10)
    case .modified: return MacTheme.warning.opacity(0.10)
    case .context: return MacTheme.face
    }
  }

  private var blameHelp: String {
    guard let blame else { return "" }
    return "\(blame.author) · \(blame.summary) · \(blame.commit)"
  }
}

private struct EditorReferencesSheet: View {
  @Bindable var client: EngineClient
  let items: [FileLocation]
  @Binding var isPresented: Bool
  @State private var failure = SheetFailure()

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x12) {
      HStack {
        Text("References")
          .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .bold))
        Spacer()
        Button("Done") { failure.close { isPresented = false } }.buttonStyle(.paneSecondary)
      }
      SheetFailureText(failure, style: MacTheme.agentConversation)
      if items.isEmpty {
        Text("No references found")
          .font(MacTheme.ui(MacTheme.TypeScale.caption)).foregroundStyle(MacTheme.secondary)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      } else {
        ScrollView {
          LazyVStack(spacing: MacTheme.Space.x6) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
              Button {
                open(item)
              } label: {
                HStack {
                  Text(item.path).font(MacTheme.mono(MacTheme.TypeScale.caption))
                  Spacer()
                  Text(
                    "\(UInt64(item.range.start.line) + 1):\(UInt64(item.range.start.column) + 1)"
                  )
                  .font(MacTheme.mono(MacTheme.TypeScale.small))
                  .foregroundStyle(MacTheme.secondary)
                }
                .padding(.horizontal, MacTheme.Space.x10).frame(height: 38)
                .background(MacTheme.face, in: RoundedRectangle(cornerRadius: 8))
              }
            }
          }
        }
      }
    }
    .padding(MacTheme.Space.x16).macSheetSurface(.editorReferences)
    .closesOnEscape { failure.close { isPresented = false } }
    .foregroundStyle(MacTheme.ink).onDisappear { failure.close() }
  }

  private func open(_ location: FileLocation) {
    failure.run(in: client) {
      _ = try await client.openEditorLocation(location)
      isPresented = false
    }
  }
}

/// Stands in for the text of a pane until its first page is here: a spinner while the page is
/// on its way, and the engine's reason with a retry when the read failed.
private struct EditorLoadStateView: View {
  let load: EditorPaneLoad
  let retry: () -> Void

  var body: some View {
    VStack(spacing: MacTheme.Space.x10) {
      if case .failed(let reason) = load {
        PaneLoadFailure(
          title: "Could not open this file", reason: reason, identifier: "editor-load-retry",
          retry: retry)
      } else {
        ProgressView()
        Text("Loading editor viewport")
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(MacTheme.secondary)
      }
    }
    .padding(MacTheme.Space.x12)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
  }
}
