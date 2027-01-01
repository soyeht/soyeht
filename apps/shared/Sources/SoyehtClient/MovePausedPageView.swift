#if os(macOS)
  import SoyehtProtocol
  import SwiftUI

  /// The page of the sheet of a move that waits for the person (contract 26, section 10.2), and the
  /// question before a release that nobody but the source is asked about. The answer that changes
  /// nothing comes first and is the one Return gives, as Escape does (`MoveSheetCloseButton`). Every
  /// other answer takes a press on its own button.
  public struct MovePausedPageView: View {
    let model: MoveSheetModel
    let close: () -> Void

    public init(model: MoveSheetModel, close: @escaping () -> Void) {
      self.model = model
      self.close = close
    }

    public var body: some View {
      if let question = model.releaseQuestion {
        page([question], keep: ClientPolicy.moveReleaseKeep, actions: [.force])
          .onDisappear { model.forgetRelease() }
      } else if let paused = model.paused {
        page(paused.lines, keep: ClientPolicy.moveClose, actions: paused.actions)
      }
    }

    private func page(_ lines: [String], keep: String, actions: [MoveAction]) -> some View {
      VStack(alignment: .leading, spacing: DesignTokens.Space.x12) {
        MoveSheetLines(lines)
        HStack(spacing: DesignTokens.Space.x8) {
          Spacer()
          Button(keep, action: close)
            .buttonStyle(.floatingPrimary)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("move-done")
          ForEach(Array(actions.enumerated()), id: \.offset) { order, action in
            Button(action.title) { model.decide(action) }
              .buttonStyle(.floatingSecondary)
              .accessibilityIdentifier("move-\(order)")
          }
        }
      }
    }
  }

  /// The X of the sheet, which Escape presses whatever has the keyboard: a sheet that opens with
  /// nothing focused hears no exit command.
  public struct MoveSheetCloseButton: View {
    let enabled: Bool
    let close: () -> Void

    public init(enabled: Bool, close: @escaping () -> Void) {
      self.enabled = enabled
      self.close = close
    }

    public var body: some View {
      Button(action: close) { Image(systemName: "xmark") }
        .buttonStyle(.plain)
        .keyboardShortcut(.cancelAction)
        .disabled(!enabled)
        .foregroundStyle(SoyehtThemeColors.active.secondary)
        .help(ClientPolicy.moveClose)
        .accessibilityLabel(ClientPolicy.moveClose)
        .accessibilityIdentifier("move-close")
    }
  }

  /// The lines of a last page of the sheet: what happened, and under it what follows from it.
  public struct MoveSheetLines: View {
    let lines: [String]

    public init(_ lines: [String]) { self.lines = lines }

    public var body: some View {
      let colors = SoyehtThemeColors.active
      VStack(alignment: .leading, spacing: DesignTokens.Space.x4) {
        ForEach(Array(lines.enumerated()), id: \.offset) { order, line in
          Text(verbatim: line)
            .font(
              order == 0
                ? PaneInteriorFont.ui(DesignTokens.TypeScale.label, weight: .semibold)
                : PaneInteriorFont.ui(DesignTokens.TypeScale.caption)
            )
            .foregroundStyle(order == 0 ? colors.ink : colors.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
    }
  }
#endif
