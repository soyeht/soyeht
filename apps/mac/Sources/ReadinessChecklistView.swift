import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The setup checklist: what this machine has of what Soyeht needs, and the command that
/// installs each thing it lacks. The empty workspace and Preferences both show it, for an engine
/// that answers or this computer's own.
struct ReadinessChecklistView: View {
  let client: EngineClient
  /// Starting the engine and copying the diagnostics are of this computer: they are offered only
  /// when this says that it is this computer's engine that does not answer.
  let engine: EngineInView
  /// While the engine does not answer, the checklist also offers to copy the diagnostics: the
  /// empty workspace asks for it, Preferences has a section of its own.
  var offersDiagnostics = false
  /// The empty workspace draws the checklist on a pane's flat interior, Preferences on its own
  /// surface: each gives the buttons its style.
  var onPane = false
  @Environment(EngineServiceSetup.self) private var service

  var body: some View {
    let checklist = client.readinessChecklist
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      HStack(spacing: MacTheme.Space.x10) {
        Text(checklist.headline)
          .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
          .accessibilityIdentifier("readiness-headline")
        Spacer()
        Button("Check again") { client.refreshReadiness() }
          .checklistButton(onPane: onPane)
          .disabled(!client.connected)
          .accessibilityIdentifier("readiness-refresh")
      }
      group(checklist.rows.filter { $0.kind != .harness }, in: checklist)
      if let notice = service.newerDataNotice(for: engine) {
        Text(notice)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.warning)
          .fixedSize(horizontal: false, vertical: true)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.vertical, MacTheme.Space.x6)
          .readinessRow(identifier: "readiness-data-is-newer")
      } else if engine == .thisComputerDown, service.offersStart {
        EngineStartRow(setup: service, onPane: onPane)
      }
      if engine == .thisComputerDown, offersDiagnostics {
        DiagnosticsCopyAction(identifier: "readiness-diagnostics-copy")
          .checklistButton(onPane: onPane)
          .frame(maxWidth: .infinity, alignment: .leading)
          .readinessRow(identifier: "readiness-diagnostics")
      }
      let agents = checklist.rows(of: .harness)
      if !agents.isEmpty {
        Text("Agents · one is enough")
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
          .foregroundStyle(MacTheme.secondary)
          .padding(.top, MacTheme.Space.x6)
        group(agents, in: checklist)
      }
      if let failure = client.loadFailure(.readiness) {
        Text(failure)
          .font(MacTheme.ui(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
      }
    }
    .task(id: client.connected) {
      if client.connected { client.refreshReadiness() }
    }
  }

  private func group(
    _ rows: [ReadinessChecklist.Row], in checklist: ReadinessChecklist
  ) -> some View {
    VStack(spacing: MacTheme.Space.x4) {
      ForEach(rows) { row in ReadinessRowView(row: row, warns: checklist.warns(for: row)) }
    }
  }
}

extension View {
  /// The style of a button of the checklist on its surface. On a pane, ink on the one that moves
  /// the setup on (`leads`).
  @ViewBuilder fileprivate func checklistButton(onPane: Bool, leads: Bool = false) -> some View {
    if !onPane {
      buttonStyle(.floatingSecondary)
    } else if leads {
      buttonStyle(.panePrimary)
    } else {
      buttonStyle(.paneSecondary)
    }
  }

  /// A row of the setup list: flat, with a hairline under it.
  fileprivate func readinessRow(identifier: String) -> some View {
    padding(.horizontal, MacTheme.Space.x10)
      .frame(minHeight: DesignTokens.Layout.readinessRowHeight)
      .overlay(alignment: .bottom) { Rectangle().fill(MacTheme.well).frame(height: 1) }
      .accessibilityIdentifier(identifier)
  }
}

private struct ReadinessRowView: View {
  let row: ReadinessChecklist.Row
  let warns: Bool

  var body: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Image(systemName: symbol)
        .foregroundStyle(color)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text(row.title)
          .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        if let note = row.note {
          Text(note)
            .font(MacTheme.ui(MacTheme.TypeScale.micro))
            .foregroundStyle(MacTheme.muted)
            .textSelection(.enabled)
        }
      }
      if !row.required && row.kind == .tool {
        Text("optional")
          .font(MacTheme.ui(MacTheme.TypeScale.micro))
          .foregroundStyle(MacTheme.muted)
      }
      Spacer(minLength: MacTheme.Space.x10)
      if let hint = row.hint {
        Text(hint)
          .font(MacTheme.mono(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary)
          .textSelection(.enabled)
          .lineLimit(1)
        Button {
          NSPasteboard.general.clearContents()
          NSPasteboard.general.setString(hint, forType: .string)
        } label: {
          Image(systemName: "doc.on.doc")
        }
        .buttonStyle(.plain)
        .help("Copy the command")
        .accessibilityLabel("Copy the install command for \(row.title)")
      }
    }
    .readinessRow(identifier: "readiness-row-\(row.id)")
  }

  private var symbol: String {
    switch (row.state, warns) {
    case (.ready, _): "checkmark.circle.fill"
    case (.missing, true): "exclamationmark.triangle.fill"
    case (.missing, false): "circle"
    }
  }

  private var color: Color {
    switch (row.state, warns) {
    case (.ready, _): MacTheme.success
    case (.missing, true): MacTheme.warning
    case (.missing, false): MacTheme.muted
    }
  }
}

/// The way to start the engine from the app's own bundle, for a person who has not turned on its
/// background start (or whose start failed). It is a button, never an automatic registration.
private struct EngineStartRow: View {
  let setup: EngineServiceSetup
  let onPane: Bool
  @Environment(AppRelocation.self) private var relocation

  var body: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Text(message)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
      Spacer(minLength: MacTheme.Space.x10)
      if setup.phase == .moveFirst {
        if relocation.canMove {
          Button(ClientPolicy.appMoveAction) { Task { await relocation.move() } }
            .checklistButton(onPane: onPane, leads: true)
            .accessibilityIdentifier("engine-service-move")
        }
      } else {
        Button(buttonTitle) { Task { await setup.enable() } }
          .checklistButton(onPane: onPane, leads: true)
          .accessibilityIdentifier("engine-service-start")
      }
    }
    .readinessRow(identifier: "readiness-engine-start")
  }

  private var message: String {
    switch setup.phase {
    case .moveFirst:
      relocation.explanation ?? ClientPolicy.appMoveExplanation
    case .failed(let detail): detail
    case .ready: "Soyeht's engine is set up to start at login, but it is not running now."
    default: "Start the engine now and keep it running whenever you are logged in."
    }
  }

  private var buttonTitle: String {
    if case .failed = setup.phase { "Try again" } else { "Start Soyeht" }
  }
}

/// The "Copy diagnostics" button and the sentence about the last try (ADR 0118, contract 14
/// section 4). The desktop app shows the same sentences. It works with no engine, which is when a
/// person needs the report most. The surface it stands on gives the button its style.
struct DiagnosticsCopyAction: View {
  @Environment(DiagnosticsCopy.self) private var diagnostics
  let identifier: String

  var body: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Button(ClientPolicy.diagnosticsAction) { Task { await diagnostics.copy() } }
        .disabled(diagnostics.phase == .working)
        .accessibilityIdentifier(identifier)
      DiagnosticsMessage(identifier: identifier)
    }
  }
}

/// The sentence about the last "Copy diagnostics" try, in a warning color when it failed.
struct DiagnosticsMessage: View {
  @Environment(DiagnosticsCopy.self) private var diagnostics
  let identifier: String

  var body: some View {
    if let message = diagnostics.message {
      Text(message)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(diagnostics.isFailure ? MacTheme.warning : MacTheme.secondary)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityIdentifier("\(identifier)-message")
    }
  }
}

/// The Diagnostics block of Preferences: what the report is, and the button.
struct DiagnosticsSection: View {
  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
      Text(ClientPolicy.diagnosticsTitle)
        .padding(.top, MacTheme.Space.x10)
        .font(MacTheme.ui(MacTheme.TypeScale.body, weight: .semibold))
      Text(ClientPolicy.diagnosticsSummary)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
      DiagnosticsCopyAction(identifier: "diagnostics-copy")
        .buttonStyle(.floatingSecondary)
    }
  }
}
