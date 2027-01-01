import SoyehtClient
import SoyehtProtocol
import SwiftUI

@MainActor
struct PhoneWritingLeaf: View {
  @Bindable var client: EngineClient
  let leaf: PhoneWritingLeafLayout
  let pane: Pane?
  let scrollActivityTick: Int
  let onAction: (PhoneWritingStateAction) -> Void
  let onSplit: (PaneLayoutAxis) -> Void

  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.phoneDismissCoversTick) private var dismissCoversTick
  @State private var chromeActivity = WritingChromeActivityState()
  /// The question before the pane closes, while it waits for its answer.
  @State private var paneToClose: AskedClose?
  @State private var showingIdeaBoard = false
  @State private var showingScenes = false
  @State private var presentingSlides = false
  @State private var selectedPresentationSlide: UInt32 = 0
  @State private var footnoteHeight = WritingChromeMetrics.standard.headerHeight
  @State private var presentationTask = LatestTask()
  @State private var toggling = false

  private var writing: WritingDocumentView? {
    guard let fileId = leaf.identity.fileId else { return nil }
    return client.writingDocuments[fileId]
  }

  private var file: EditorFileView? {
    guard let fileId = leaf.identity.fileId else { return nil }
    return client.editorFiles[fileId]
  }

  private var fileState: FileState { FileState(file) }

  var body: some View {
    VStack(spacing: 0) {
      header
        .frame(width: leaf.headerRect.size.width, height: leaf.headerRect.size.height)
      if leaf.expanded, let content = leaf.contentRect {
        VStack(spacing: 0) {
          fileNotices
          // What the banners leave of the planned content, which is all of it most of the time.
          GeometryReader { proxy in
            contentView(PaneLayoutSize(width: proxy.size.width, height: proxy.size.height))
              .frame(width: proxy.size.width, height: proxy.size.height)
          }
        }
        .frame(width: content.size.width, height: content.size.height)
      }
    }
    .frame(width: leaf.rowRect.size.width, height: leaf.rowRect.size.height, alignment: .top)
    .background(PhonePalette.face, in: RoundedRectangle(cornerRadius: DesignTokens.Radius.panel))
    .accessibilityElement(children: .contain)
    .confirmationDialog(
      paneToClose?.question.title ?? "", isPresented: askingToClose, titleVisibility: .visible,
      presenting: paneToClose
    ) { shown in
      Button(shown.question.confirmTitle, role: .destructive) {
        closePane(shown.id, answered: shown.question)
      }
      Button("Cancel", role: .cancel) {}
    } message: { shown in
      Text(shown.question.message)
    }
    .settlesClose(
      $paneToClose, now: paneToClose.map { client.pendingClose(forPane: $0.id) },
      close: closePane
    )
    // Only its two buttons close it, and each of them is an answer.
    .alert(
      ClientPolicy.editorDiscardQuestion,
      isPresented: Binding(get: { file?.asksToDiscard == true }, set: { _ in })
    ) {
      Button(ClientPolicy.editorEditsDiscard, role: .destructive) { answerDiscard(true) }
      Button(ClientPolicy.editorDiscardKeep, role: .cancel) { answerDiscard(false) }
    } message: {
      Text(ClientPolicy.editorDiscardNote)
    }
    .sheet(isPresented: $showingIdeaBoard) {
      if let writing, let structure = writing.structure {
        PhoneWritingIdeaBoard(
          client: client, writing: writing, structure: structure,
          accessibilityName: leaf.name)
      } else {
        unavailableSheet("Idea board", systemImage: "rectangle.3.group", kind: .ideaBoard) {
          showingIdeaBoard = false
        }
      }
    }
    .sheet(isPresented: $showingScenes) {
      if let writing, let file, let structure = writing.structure {
        PhoneWritingScenes(
          client: client, writing: writing, file: file, structure: structure,
          accessibilityName: leaf.name,
          onOpen: { onAction(.selectTab(leaf.identity, .document)) })
      } else {
        unavailableSheet("Scenes", systemImage: "list.number", kind: .scenes) {
          showingScenes = false
        }
      }
    }
    .fullScreenCover(isPresented: $presentingSlides) {
      if let writing {
        PhoneWritingPresentationPlayer(
          client: client, writing: writing,
          slides: writing.structure?.slides ?? [],
          initialSlide: selectedPresentationSlide,
          accessibilityName: leaf.name)
      } else {
        ContentUnavailableView {
          Label("Presentation unavailable", systemImage: "rectangle.on.rectangle")
        } actions: {
          Button("Close") { presentingSlides = false }
            .buttonStyle(.borderedProminent)
            .accessibilityIdentifier("phone-writing-presentation-close")
        }
      }
    }
    .onChange(of: scrollActivityTick) { _, _ in updateChrome(.pointerMoved) }
    .onChange(of: dismissCoversTick) { _, _ in
      showingIdeaBoard = false
      showingScenes = false
      presentingSlides = false
    }
    .onChange(of: scenePhase) { _, phase in
      if phase == .active { updateChrome(.pointerMoved) }
    }
    .onChange(of: leaf.expanded) { _, expanded in
      if !expanded { presentationTask.cancel() }
    }
    .onChange(of: leaf.activeTab) { _, _ in presentationTask.cancel() }
    .onDisappear { presentationTask.cancel() }
    .task(id: leaf.expanded ? client.writingLoadKey(leaf.identity.paneId) : nil) {
      guard leaf.expanded else { return }
      await client.loadWritingPaneForItsView(leaf.identity.paneId)
    }
  }

  private func unavailableSheet(
    _ title: String, systemImage: String, kind: PhoneWritingSheetKind,
    dismiss: @escaping () -> Void
  ) -> some View {
    NavigationStack {
      ContentUnavailableView {
        Label("\(title) unavailable", systemImage: systemImage)
      } description: {
        if let writing, writing.isPastLimits {
          Text(WritingDisplayText.pastLimits(writing.document.kind))
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(PhonePalette.canvas)
      .phoneWritingSheetNavigation(title)
      .toolbar {
        ToolbarItem(placement: .confirmationAction) {
          Button("Done", action: dismiss)
        }
      }
    }
    .phoneWritingSheet(kind)
  }

  private func loadFailure(_ reason: String) -> some View {
    ContentUnavailableView {
      Label("Could not open this document", systemImage: "exclamationmark.triangle")
    } description: {
      Text(reason)
    } actions: {
      Button(ClientPolicy.retry) {
        Task { await client.loadShownWritingPane(leaf.identity.paneId) }
      }
      .accessibilityIdentifier("phone-writing-load-retry")
    }
  }

  /// The banners of the document, the ones the editor pane shows for a file.
  @ViewBuilder private var fileNotices: some View {
    if let file {
      let notices = file.notices(
        offering: FileNoticeAction.writingPane, canChoose: client.offersConflictChoice)
      if !notices.isEmpty {
        VStack(spacing: DesignTokens.Space.x8) {
          FileNoticeBanners(notices, paneId: leaf.identity.paneId, style: .phoneWriting) { action in
            client.performFileNotice(action, of: file.file)
          }
        }
        .padding(.horizontal, DesignTokens.Space.x10).padding(.bottom, DesignTokens.Space.x6)
      }
    }
  }

  private var header: some View {
    VStack(spacing: 0) {
      HStack(spacing: 0) {
        Button {
          toggle()
        } label: {
          HStack(spacing: 8) {
            Image(systemName: icon)
              .font(.system(size: PhoneWritingLayoutMetrics.standard.headerKindIconSize))
              .foregroundStyle(PhonePalette.secondary)
              .frame(width: 22)
            Text(documentFileName)
              .font(
                .custom(
                  DesignTokens.Fonts.chrome,
                  size: PhoneWritingLayoutMetrics.standard.headerNamePointSize,
                  relativeTo: .subheadline
                ).weight(.semibold)
              )
              .foregroundStyle(PhonePalette.secondary)
              .lineLimit(1)
              .truncationMode(.middle)
              .frame(maxWidth: .infinity, alignment: .leading)
          }
          .frame(
            maxWidth: .infinity,
            minHeight: chromePlan.headerHeight,
            maxHeight: chromePlan.headerHeight,
            alignment: .leading
          )
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accessibilityLabel)
        .accessibilityValue(leaf.expanded ? "Expanded" : "Collapsed")
        .accessibilityHint(leaf.expanded ? "Collapses this document" : "Opens this document")
        .accessibilityIdentifier("phone-writing-header-\(leaf.identity.paneId)")

        if let metadataLabel {
          Text(metadataLabel)
            .font(
              .custom(
                DesignTokens.Fonts.chrome,
                size: PhoneWritingLayoutMetrics.standard.headerCountPointSize,
                relativeTo: .subheadline)
            )
            .foregroundStyle(PhonePalette.muted)
            .lineLimit(1)
            .truncationMode(.tail)
            .accessibilityLabel(metadataLabel)
        }
        if let word = fileState.wordWhileOffDisk {
          Text(word)
            .font(
              .custom(
                DesignTokens.Fonts.chrome,
                size: PhoneWritingLayoutMetrics.standard.headerCountPointSize,
                relativeTo: .subheadline
              ).weight(.bold)
            )
            .foregroundStyle(
              fileState.tone.phoneColor
            )
            .lineLimit(1)
            .padding(.leading, DesignTokens.Space.x6)
            .accessibilityIdentifier("phone-writing-file-state-\(leaf.identity.paneId)")
        }
        if leaf.companionAgentPaneId != nil {
          Image(systemName: "link")
            .font(.system(size: DesignTokens.TypeScale.body))
            .foregroundStyle(PhonePalette.secondary)
            .frame(width: 30, height: chromePlan.minimumActionTarget)
            .accessibilityLabel("Linked agent")
        }
        writingOptions
        Button {
          toggle()
        } label: {
          Image(systemName: leaf.expanded ? "chevron.up" : "chevron.down")
            .font(.system(size: PhoneWritingLayoutMetrics.standard.headerActionIconSize))
            .foregroundStyle(PhonePalette.secondary)
            .frame(
              width: chromePlan.minimumActionTarget,
              height: chromePlan.minimumActionTarget
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(leaf.expanded ? "Collapse document" : "Expand document")
      }
      .padding(.leading, PhoneWritingLayoutMetrics.standard.headerHorizontalInset)
      .frame(
        maxWidth: .infinity,
        minHeight: chromePlan.headerHeight,
        maxHeight: chromePlan.headerHeight
      )
      .opacity(fileState.tone == .attention ? 1 : chromeOpacity)

      if leaf.companionAgentPaneId != nil {
        HStack(spacing: 0) {
          tabButton(.document, title: "Document", systemImage: icon)
          tabButton(.agent, title: "Agent", systemImage: "bubble.left.and.bubble.right")
        }
        .frame(height: chromePlan.headerHeight)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Linked document and agent tabs")
      }
    }
    .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
  }

  private var writingOptions: some View {
    Menu {
      ForEach(Array(chromePlan.menuGroups.enumerated()), id: \.offset) { index, group in
        if index > 0 { Divider() }
        ForEach(group, id: \.rawValue) { action in
          writingMenuAction(action)
        }
      }
    } label: {
      Image(systemName: "ellipsis")
        .font(.system(size: PhoneWritingLayoutMetrics.standard.headerActionIconSize))
        .foregroundStyle(PhonePalette.secondary)
        .frame(
          width: chromePlan.minimumActionTarget,
          height: chromePlan.minimumActionTarget
        )
        .contentShape(Rectangle())
    }
    .accessibilityLabel("Writing options")
    .accessibilityIdentifier("phone-writing-options-\(leaf.identity.paneId)")
    // SwiftUI Menu has no reliable close callback. Revealing without latching a
    // synthetic "open" state keeps the next edit free to dim the chrome.
    .simultaneousGesture(TapGesture().onEnded { updateChrome(.pointerMoved) })
  }

  private var chromePlan: PhoneWritingChromePlan {
    PhoneWritingMetrics.chromePolicy.plan(
      kind: leaf.kind, fullWidth: writing?.document.fullWidth == true)
  }

  @ViewBuilder private func writingMenuAction(_ action: WritingChromeAction) -> some View {
    switch action {
    case .font:
      Menu("Font") {
        fontButton(WritingDisplayText.fontName(.reading_serif), .reading_serif)
        fontButton(WritingDisplayText.fontName(.classic_serif), .classic_serif)
        fontButton(WritingDisplayText.fontName(.sans), .sans)
      }
    case .useFullWidth:
      Button("Use full width") { setFullWidth(true) }
    case .useReadingWidth:
      Button("Use reading width") { setFullWidth(false) }
    case .focusMode:
      focusButton
    case .ideaBoard:
      Button("Idea board", systemImage: "rectangle.3.group") {
        openScreenplaySheet(.ideaBoard)
      }
    case .scenes:
      Button("Scenes", systemImage: "list.number") {
        openScreenplaySheet(.scenes)
      }
    case .present:
      Button("Present", systemImage: "play.rectangle") { presentSlides() }
    case .splitColumns:
      Button("Split columns", systemImage: "rectangle.split.2x1") {
        updateChrome(.menuChanged(false))
        onSplit(.horizontal)
      }
    case .splitRows:
      Button("Split rows", systemImage: "rectangle.split.1x2") {
        updateChrome(.menuChanged(false))
        onSplit(.vertical)
      }
    case .closePane:
      Button("Close pane", systemImage: "xmark", role: .destructive) { requestClose() }
    case .bold, .italic, .heading, .list, .quote, .link, .image:
      EmptyView()
    }
  }

  private var focusButton: some View {
    Button(writing?.document.focusMode == true ? "Leave Focus" : "Focus") {
      setFocus(writing?.document.focusMode != true)
    }
  }

  @ViewBuilder private func contentView(_ size: PaneLayoutSize) -> some View {
    if leaf.activeTab == .agent, let agentPaneId = leaf.companionAgentPaneId {
      AgentConversationView(
        client: client, paneId: agentPaneId, showsConfiguration: false,
        onExplicitRemoteAction: {
          PhoneWritingFocusPolicy.apply(.sendToAgent(agentPaneId)) { client.select($0) }
        }
      )
      .accessibilityIdentifier("phone-writing-agent-\(agentPaneId)")
      .task(id: client.connected ? "\(agentPaneId):\(client.connectionRevision)" : nil) {
        guard client.connected else { return }
        do {
          try await client.loadAgentConversation(agentPaneId)
        } catch is CancellationError {
          // ignored: tab switch, collapse or reconnect cancelled the load.
        } catch {
          client.problem = "Could not load the linked agent."
        }
      }
    } else if case .failed(let reason) = client.writingPaneLoad(leaf.identity.paneId) {
      loadFailure(reason)
    } else {
      VStack(spacing: 0) {
        documentContent(documentSize(in: size))
        if let footnote {
          VStack(spacing: DesignTokens.Space.x8) {
            Text(footnote)
              .font(.caption)
              .foregroundStyle(PhonePalette.secondary)
            if let discard = client.discardOffer(in: file) {
              Button(ClientPolicy.editorEditsDiscard, action: discard)
                .buttonStyle(PanePillButtonStyle(.secondary, style: .standard))
            }
          }
          .writingFootnote(height: $footnoteHeight)
        }
      }
    }
  }

  private func answerDiscard(_ discards: Bool) {
    guard let file else { return }
    client.answerDiscardQuestion(in: file.file.fileId, discards: discards)
  }

  /// The line under the document (`WritingDisplayText.footnote`).
  private var footnote: String? {
    guard leaf.availability == .ready else { return nil }
    return WritingDisplayText.footnote(
      file?.viewport, of: writing, paused: file.flatMap(client.editorPauseText))
  }

  /// The room for the document, above the line under it.
  private func documentSize(in room: PaneLayoutSize) -> PaneLayoutSize {
    PaneLayoutSize(
      width: room.width, height: max(0, room.height - (footnote == nil ? 0 : footnoteHeight)))
  }

  @ViewBuilder private func loading(_ title: String) -> some View {
    if let writing, writing.isPastLimits {
      writingState(
        WritingDisplayText.pastLimits(writing.document.kind),
        systemImage: "exclamationmark.triangle")
    } else {
      writingState(title, systemImage: "arrow.trianglehead.2.clockwise")
    }
  }

  @ViewBuilder private func documentContent(_ size: PaneLayoutSize) -> some View {
    switch leaf.availability {
    case .missingDocument:
      writingState("Loading document", systemImage: "arrow.trianglehead.2.clockwise")
    case .inconsistentDocument:
      writingState("This document needs to reload", systemImage: "exclamationmark.triangle")
    case .ready:
      if leaf.kind == .text, let writing {
        PhoneWritingTextSurface(
          client: client, pane: pane, writing: writing, file: file,
          size: size, font: leaf.font ?? PhoneWritingMetrics.fonts.prose,
          accessibilityName: leaf.name,
          onEditingActivity: { updateChrome(.edited) },
          onSelectionActivity: { updateChrome(.selectionChanged($0)) },
          onScrollActivity: { updateChrome(.pointerMoved) })
      } else if leaf.kind == .screenplay {
        if let writing, let file, let structure = writing.structure,
          let pageSize = leaf.screenplayPageSize,
          let fitScale = leaf.screenplayFitScale
        {
          PhoneWritingScreenplaySurface(
            client: client, identity: leaf.identity, writing: writing, file: file,
            structure: structure, target: client.editorNavigationTarget, viewportSize: size,
            pageSize: pageSize, fitScale: fitScale, zoomMultiplier: leaf.screenplayZoom,
            accessibilityName: leaf.name,
            onEditingActivity: { updateChrome(.edited) },
            onSelectionActivity: { updateChrome(.selectionChanged($0)) },
            onScrollActivity: { updateChrome(.pointerMoved) },
            onZoomChanged: { zoom in
              onAction(.setScreenplayZoom(leaf.identity, zoom))
            })
        } else {
          loading("Loading screenplay")
        }
      } else if leaf.kind == .presentation {
        if let writing, let structure = writing.structure {
          PhoneWritingPresentationSurface(
            client: client, writing: writing, structure: structure,
            size: size, font: leaf.font ?? PhoneWritingMetrics.fonts.prose,
            accessibilityName: leaf.name,
            selectedSlide: $selectedPresentationSlide,
            onActivity: { updateChrome(.pointerMoved) })
        } else {
          loading("Loading presentation")
        }
      } else {
        writingState("Open this document on the computer", systemImage: icon)
      }
    }
  }

  private func writingState(_ title: String, systemImage: String) -> some View {
    ContentUnavailableView(title, systemImage: systemImage)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var icon: String {
    switch leaf.kind {
    case .text: "doc.richtext"
    case .screenplay: "text.alignleft"
    case .presentation: "rectangle.on.rectangle"
    default: "doc"
    }
  }

  private var kindName: String {
    switch leaf.kind {
    case .text: "Text"
    case .screenplay: "Screenplay"
    case .presentation: "Presentation"
    default: "Writing document"
    }
  }

  private var accessibilityLabel: String {
    let link = leaf.companionAgentPaneId == nil ? "" : ", linked agent"
    return "\(pane?.name ?? leaf.name), \(kindName)\(link)"
  }

  private var documentFileName: String {
    guard let path = writing?.document.file.path else { return pane?.name ?? leaf.name }
    return WorkspaceFolderPolicy.name(of: path)
  }

  private var metadataLabel: String? {
    guard let structure = writing?.structure else { return nil }
    switch leaf.kind {
    case .text:
      return WritingDisplayText.count(Int(structure.wordCount), kind: .word)
    case .screenplay:
      return WritingDisplayText.count(structure.scenes.count, kind: .scene)
    case .presentation:
      return WritingDisplayText.count(structure.slides.count, kind: .slide)
    default:
      return nil
    }
  }

  private var chromeOpacity: Double {
    chromeActivity.visibility == .dimmed
      ? WritingChromeMetrics.standard.dimmedOpacity : 1
  }

  private var askingToClose: Binding<Bool> {
    Binding(get: { paneToClose != nil }, set: { if !$0 { paneToClose = nil } })
  }

  private func updateChrome(_ event: WritingChromeActivityEvent) {
    switch event {
    case .edited, .menuChanged(false): presentationTask.cancel()
    default: break
    }
    let before = chromeActivity.visibility
    var updated = chromeActivity
    updated.reduce(event)
    let after = updated.visibility
    let transition: PhoneWritingChromeTransition = after == .dimmed ? .dim : .reveal
    let duration = PhoneWritingMetrics.chromePolicy.duration(
      for: transition, reduceMotion: reduceMotion)
    if before == after || duration == 0 {
      chromeActivity = updated
    } else {
      withAnimation(.easeInOut(duration: duration)) { chromeActivity = updated }
    }
  }

  private func fontButton(_ title: String, _ font: WritingFont) -> some View {
    Button {
      setFont(font)
    } label: {
      if writing?.document.font == font {
        Label(title, systemImage: "checkmark")
      } else {
        Text(title)
      }
    }
  }

  private func setFont(_ font: WritingFont) {
    guard let fileId = writing?.document.file.fileId else { return }
    updateChrome(.menuChanged(false))
    Task { @MainActor in
      do { _ = try await client.setWritingPreferences(fileId: fileId, font: font) } catch {
        client.problem = "Could not change the document font."
      }
    }
  }

  private func setFullWidth(_ enabled: Bool) {
    guard let fileId = writing?.document.file.fileId else { return }
    updateChrome(.menuChanged(false))
    Task { @MainActor in
      do { _ = try await client.setWritingPreferences(fileId: fileId, fullWidth: enabled) } catch {
        client.problem = "Could not change the document width."
      }
    }
  }

  private func setFocus(_ enabled: Bool) {
    guard let fileId = writing?.document.file.fileId else { return }
    updateChrome(.menuChanged(false))
    Task { @MainActor in
      do { _ = try await client.setWritingPreferences(fileId: fileId, focusMode: enabled) } catch {
        client.problem = "Could not change Focus."
      }
    }
  }

  private enum ScreenplaySheet {
    case ideaBoard
    case scenes
  }

  private func openScreenplaySheet(_ sheet: ScreenplaySheet) {
    updateChrome(.menuChanged(false))
    presentationTask.run(
      { try await client.loadWritingPane(leaf.identity.paneId) },
      then: {
        switch sheet {
        case .ideaBoard: showingIdeaBoard = true
        case .scenes: showingScenes = true
        }
      },
      onFailure: { _ in client.problem = "Could not load the screenplay." })
  }

  private func presentSlides() {
    updateChrome(.menuChanged(false))
    presentationTask.run(
      { try await client.loadWritingPane(leaf.identity.paneId) },
      then: { presentingSlides = true },
      onFailure: { _ in client.problem = "Could not load the presentation." })
  }

  private func requestClose() {
    updateChrome(.menuChanged(false))
    let paneId = leaf.identity.paneId
    guard !client.actionsInFlight.contains(EngineClient.closePaneKey(paneId)) else { return }
    guard let question = client.closeConfirmation(forPane: paneId) else {
      closePane(paneId, answered: nil)
      return
    }
    paneToClose = AskedClose(id: paneId, question: question)
  }

  private func closePane(_ paneId: String, answered question: CloseConfirmation?) {
    Task { @MainActor in await client.closePaneSavingEdits(paneId, answered: question) }
  }

  private func tabButton(
    _ tab: PhoneWritingTab, title: String, systemImage: String
  ) -> some View {
    let selected = leaf.activeTab == tab
    return Button {
      onAction(.selectTab(leaf.identity, tab))
    } label: {
      Label(title, systemImage: systemImage)
        .font(.system(.subheadline, design: .rounded, weight: .semibold))
        .lineLimit(1)
        .frame(
          maxWidth: .infinity,
          minHeight: chromePlan.minimumActionTarget,
          maxHeight: chromePlan.minimumActionTarget
        )
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .foregroundStyle(selected ? PhonePalette.accent : PhonePalette.secondary)
    .background(selected ? PhonePalette.accent.opacity(0.12) : Color.clear)
    .accessibilityLabel("\(title) tab")
    .accessibilityValue(selected ? "Selected" : "Not selected")
    .accessibilityAddTraits(selected ? .isSelected : [])
    .accessibilityIdentifier(
      "phone-writing-tab-\(tab.rawValue)-\(leaf.identity.paneId)")
  }

  private func toggle() {
    guard !toggling else { return }
    toggling = true
    updateChrome(.pointerMoved)
    Task { @MainActor in
      defer { toggling = false }
      if leaf.expanded, let fileId = leaf.identity.fileId {
        await client.flushEditorEdits(fileId: fileId)
      }
      onAction(.toggle(leaf.identity))
    }
  }
}

extension FileState.Tone {
  @MainActor var phoneColor: Color {
    switch self {
    case .quiet: PhonePalette.muted
    case .pending: PhonePalette.warning
    case .attention: PhonePalette.danger
    }
  }
}

extension FileNoticeBannerStyle {
  /// The banners of a writing document on the phone and the iPad: system text styles, so Dynamic
  /// Type scales them, and a button a finger can press.
  @MainActor static var phoneWriting: FileNoticeBannerStyle {
    FileNoticeBannerStyle(
      ink: PhonePalette.ink, danger: PhonePalette.danger, well: SoyehtThemeColors.well,
      textFont: .system(.subheadline, design: .rounded, weight: .semibold),
      iconFont: .system(.subheadline, weight: .semibold),
      button: PanePillButtonStyle(
        .secondary, font: .system(.subheadline, design: .rounded, weight: .bold),
        ink: PhonePalette.ink, face: PhonePalette.face, well: PhonePalette.canvas,
        danger: PhonePalette.danger),
      radius: DesignTokens.Radius.compact,
      actionHeight: PaneInteriorMetrics.touchTarget - 2 * PaneInteriorMetrics.pillVerticalPadding)
  }
}
