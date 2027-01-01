import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// "Move to…" (contract 26, section 10.2): where the session goes, what goes with it and "Move",
/// then the progress and how the move ended. The rules and the words are `MoveSheet`; this draws
/// the stage the model is in and forwards the person's choices.
struct MoveSheetView: View {
  let model: MoveSheetModel
  let paneName: String
  let onClose: () -> Void

  private var sheet: MoveSheet { model.sheet }

  var body: some View {
    let pad = MacTheme.Space.x18
    MacSheetSurface(kind: .moveSession) { plan in
      ScrollingSheet(
        heightLimit: plan.heightLimit, spacing: MacTheme.Space.x12,
        insets: EdgeInsets(top: pad, leading: pad, bottom: pad, trailing: pad)
      ) {
        header
      } fields: {
        pageFields
      } footer: {
        pageFooter
      }
    }
    .background(MacTheme.face)
    .closesOnEscape(close)
    .interactiveDismissDisabled(!sheet.canDismiss)
    .task { model.check() }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("move-sheet")
  }

  private var header: some View {
    HStack(alignment: .firstTextBaseline, spacing: MacTheme.Space.x8) {
      Text(ClientPolicy.moveTitle)
        .font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
      Text(verbatim: subtitle)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
        .lineLimit(1)
      Spacer()
      MoveSheetCloseButton(enabled: sheet.canDismiss, close: close)
    }
  }

  /// The pane while the person chooses and pushes, the computer once the move has one.
  private var subtitle: String {
    switch sheet.stage {
    case .choosing, .pushing: paneName
    default: sheet.candidate?.name ?? paneName
    }
  }

  @ViewBuilder private var pageFields: some View {
    switch sheet.stage {
    case .choosing: choosing
    case .pushing: progressBody(ClientPolicy.movePushing)
    case .moving: progressBody(sheet.progress ?? "")
    case .ended(let ended): endedFields(ended)
    }
  }

  @ViewBuilder private var pageFooter: some View {
    switch sheet.stage {
    case .choosing: footer
    case .pushing: EmptyView()
    case .moving:
      HStack {
        Spacer()
        button(ClientPolicy.cancel, id: "move-cancel", primary: false, action: model.cancel)
      }
    case .ended(let ended): endedFooter(ended)
    }
  }

  // MARK: Choosing

  @ViewBuilder private var choosing: some View {
    label(ClientPolicy.moveSheetMachine)
    VStack(spacing: MacTheme.Space.x2) {
      ForEach(Array(sheet.candidates.enumerated()), id: \.offset) { index, candidate in
        computerRow(index, candidate)
      }
    }
    if let chosen = sheet.candidate {
      projects(on: chosen.name)
    }
    if let checked = sheet.checked {
      facts(checked)
      switches
    }
  }

  private func computerRow(_ index: Int, _ candidate: MoveCandidate) -> AnyView {
    let ready: Bool
    let lines: [String]
    switch candidate.readiness {
    case .checking: (ready, lines) = (false, [ClientPolicy.moveChecking])
    case .ready: (ready, lines) = (true, [ClientPolicy.moveReady])
    case .refused(let found): (ready, lines) = (false, found)
    case .failed:
      (ready, lines) = (
        false, [MoveWords.fill(ClientPolicy.moveCheckFailed, [("machine", candidate.name)])]
      )
    }
    let row = choiceRow(
      title: candidate.name, lines: lines, chosen: sheet.chosen == index, enabled: ready,
      id: "move-computer-\(index)"
    ) { model.choose(index) }
    switch candidate.readiness {
    case .failed, .refused: break
    case .checking, .ready: return AnyView(row)
    }
    // A computer that did not answer or refused can be asked again.
    return AnyView(
      HStack(spacing: MacTheme.Space.x8) {
        row
        button(
          ClientPolicy.moveTryAgain, id: "move-check-again-\(index)", primary: false,
          action: model.checkAgain)
      })
  }

  @ViewBuilder private func projects(on machine: String) -> some View {
    let projects = sheet.projects
    if !projects.isEmpty || sheet.canClone {
      label(MoveWords.fill(ClientPolicy.moveSheetProject, [("machine", machine)]))
      VStack(spacing: MacTheme.Space.x2) {
        ForEach(Array(projects.enumerated()), id: \.offset) { index, project in
          choiceRow(
            title: project.workspace.name,
            lines: sheet.projectLines(project),
            chosen: sheet.project == index, enabled: project.workspace.trust == .trusted,
            id: "move-project-\(index)"
          ) { model.chooseProject(index) }
        }
        if sheet.canClone {
          choiceRow(
            title: ClientPolicy.moveCloneIt, lines: [], chosen: sheet.cloneIt, enabled: true,
            id: "move-clone-it"
          ) { model.chooseClone() }
        }
      }
    }
    if sheet.needsConfirmation {
      toggleRow(
        ClientPolicy.moveSameProject, id: "move-same-project",
        isOn: Binding(
          get: { sheet.confirmSameRepository }, set: { model.setConfirmSameRepository($0) }))
    }
  }

  private func facts(_ checked: MoveChecked) -> some View {
    let names = MoveWords.Names(machine: sheet.candidate?.name ?? "", harness: sheet.harness)
    let lines =
      MoveWords.whatGoes(checked.summary) + MoveWords.staysBehind(checked.summary)
      + checked.warnings.map { MoveWords.warning($0, names) }.filter { !$0.isEmpty }
      + [sheet.trustNotice].compactMap { $0 }
    return VStack(alignment: .leading, spacing: MacTheme.Space.x4) {
      Label(checked.summary.branch, systemImage: "arrow.triangle.branch")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .lineLimit(1)
      ForEach(Array(lines.enumerated()), id: \.offset) { _, line in caption(line) }
    }
  }

  @ViewBuilder private var switches: some View {
    if sheet.turnRunning {
      toggleRow(
        ClientPolicy.moveStopTurn, id: "move-stop-turn",
        isOn: Binding(get: { sheet.stopTurn }, set: { model.setStopTurn($0) }))
    }
    label(ClientPolicy.moveContinueAfter)
    VStack(spacing: MacTheme.Space.x2) {
      choiceRow(
        title: ClientPolicy.moveContinue, lines: [], chosen: sheet.continueWork, enabled: true,
        id: "move-continue"
      ) { model.setContinueWork(true) }
      choiceRow(
        title: ClientPolicy.moveWait, lines: [], chosen: !sheet.continueWork, enabled: true,
        id: "move-wait"
      ) { model.setContinueWork(false) }
    }
  }

  private var footer: some View {
    HStack(alignment: .bottom, spacing: MacTheme.Space.x12) {
      caption(
        sheet.candidate.map {
          MoveWords.fill(ClientPolicy.moveDataNotice, [("machine", $0.name)])
        } ?? "")
      Spacer(minLength: 0)
      if sheet.canPush {
        button(ClientPolicy.movePushIt, id: "move-push", primary: false, action: model.push)
      }
      button(ClientPolicy.cancel, id: "move-cancel", primary: false, action: close)
      button(ClientPolicy.moveButton, id: "move-go", primary: true, action: model.move)
        .disabled(!sheet.canMove)
    }
  }

  // MARK: Progress and the end

  private func progressBody(_ text: String) -> some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      Text(verbatim: text).font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
      if let silent = sheet.silent { caption(silent) }
      if let waiting = sheet.waiting { caption(waiting) }
    }
  }

  @ViewBuilder private func endedFields(_ ended: MoveEnded) -> some View {
    let machine = sheet.candidate?.name ?? ""
    switch ended {
    case .moved(let arrival):
      let names = MoveWords.Names(machine: machine, harness: "")
      MoveSheetLines(
        [MoveWords.fill(ClientPolicy.moveDone, [("machine", machine)])]
          + arrival.warnings.map { MoveWords.warning($0, names) }.filter { !$0.isEmpty })
    case .refused(let found, _, _), .stopped(let found, _):
      MoveSheetLines(found)
    case .paused:
      MovePausedPageView(model: model, close: close)
    }
  }

  @ViewBuilder private func endedFooter(_ ended: MoveEnded) -> some View {
    switch ended {
    case .moved:
      buttons { closeButton(primary: true) }
    case .refused(_, let turnRunning, let tooLarge):
      buttons {
        closeButton(primary: false)
        if tooLarge && !sheet.pushed {
          button(ClientPolicy.movePushIt, id: "move-push", primary: true, action: model.push)
        } else if turnRunning {
          button(
            ClientPolicy.moveStopTurn, id: "move-stop-and-move", primary: true,
            action: model.stopAndMove)
        } else {
          button(ClientPolicy.moveTryAgain, id: "move-again", primary: true, action: model.tryAgain)
        }
      }
    case .stopped(_, let tryAgain):
      buttons {
        closeButton(primary: !tryAgain)
        if tryAgain {
          button(ClientPolicy.moveTryAgain, id: "move-again", primary: true, action: model.tryAgain)
        }
      }
    case .paused:
      EmptyView()
    }
  }

  private func buttons(@ViewBuilder _ content: () -> some View) -> some View {
    HStack(spacing: MacTheme.Space.x8) {
      Spacer()
      content()
    }
  }

  private func closeButton(primary: Bool) -> some View {
    button(ClientPolicy.moveClose, id: "move-done", primary: primary, action: close)
  }

  private func close() {
    // A move that runs is held by this sheet, which closes after "Cancel". A paused one always
    // closes: that sends nothing, and the pane shows the move again.
    if sheet.canDismiss { onClose() }
  }

  // MARK: Parts

  private func label(_ text: String) -> some View {
    Text(verbatim: text)
      .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(MacTheme.secondary)
  }

  private func caption(_ text: String) -> some View {
    Text(verbatim: text)
      .font(MacTheme.ui(MacTheme.TypeScale.caption))
      .foregroundStyle(MacTheme.secondary)
      .frame(maxWidth: .infinity, alignment: .leading)
      .fixedSize(horizontal: false, vertical: true)
  }

  @ViewBuilder private func button(
    _ title: String, id: String, primary: Bool, action: @escaping () -> Void
  ) -> some View {
    if primary {
      Button(title, action: action).buttonStyle(.floatingPrimary)
        .accessibilityIdentifier(id)
    } else {
      Button(title, action: action).buttonStyle(.floatingSecondary)
        .accessibilityIdentifier(id)
    }
  }

  /// A choice among several: its words, what it says under them, and the check of the chosen one.
  private func choiceRow(
    title: String, lines: [String], chosen: Bool, enabled: Bool, id: String,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      HStack(spacing: MacTheme.Space.x10) {
        VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
          Text(verbatim: title)
            .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            .lineLimit(1)
          ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
            Text(verbatim: line)
              .font(MacTheme.ui(MacTheme.TypeScale.small))
              .foregroundStyle(MacTheme.secondary)
              .fixedSize(horizontal: false, vertical: true)
          }
        }
        Spacer(minLength: MacTheme.Space.x8)
        Image(systemName: "checkmark")
          .opacity(chosen ? 1 : 0)
          .accessibilityHidden(true)
      }
      .padding(.horizontal, MacTheme.Space.x10)
      .padding(.vertical, MacTheme.Space.x6)
      .frame(maxWidth: .infinity, alignment: .leading)
      .background(
        chosen ? MacTheme.well : MacTheme.face,
        in: RoundedRectangle(cornerRadius: MacTheme.Radius.control)
      )
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .disabled(!enabled)
    .accessibilityIdentifier(id)
    .accessibilityAddTraits(chosen ? .isSelected : [])
  }

  /// A choice that is on or off.
  private func toggleRow(_ title: String, id: String, isOn: Binding<Bool>) -> some View {
    Toggle(isOn: isOn) {
      Text(verbatim: title).font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
    }
    .toggleStyle(.checkbox)
    .accessibilityIdentifier(id)
  }
}
