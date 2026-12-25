import SwiftUI

/// How the banners of a file look on one screen: palette roles and the screen's own fonts.
public struct FileNoticeBannerStyle {
  let ink: Color
  let danger: Color
  let well: Color
  let textFont: Font
  let iconFont: Font
  let button: PanePillButtonStyle
  let radius: CGFloat
  /// The height of a button's label: 0 for a pointer, more where a finger presses it.
  let actionHeight: CGFloat

  public init(
    ink: Color, danger: Color, well: Color, textFont: Font, iconFont: Font,
    button: PanePillButtonStyle, radius: CGFloat, actionHeight: CGFloat = 0
  ) {
    self.ink = ink
    self.danger = danger
    self.well = well
    self.textFont = textFont
    self.iconFont = iconFont
    self.button = button
    self.radius = radius
    self.actionHeight = actionHeight
  }
}

/// The banners of the file a pane shows (`EditorFileView.notices`): flat wells inside the pane,
/// showing what is wrong and the buttons of its notice. The parent lays them out.
public struct FileNoticeBanners: View {
  private let notices: [FileNotice]
  private let paneId: String
  private let style: FileNoticeBannerStyle
  private let perform: (FileNoticeAction) -> Void

  public init(
    _ notices: [FileNotice], paneId: String, style: FileNoticeBannerStyle,
    perform: @escaping (FileNoticeAction) -> Void
  ) {
    self.notices = notices
    self.paneId = paneId
    self.style = style
    self.perform = perform
  }

  public var body: some View {
    ForEach(notices) { notice in
      HStack(spacing: DesignTokens.Space.x8) {
        Image(systemName: "exclamationmark.triangle.fill")
          .font(style.iconFont).foregroundStyle(style.danger)
        Text(notice.text)
          .font(style.textFont).foregroundStyle(style.ink)
          .fixedSize(horizontal: false, vertical: true)
        Spacer(minLength: 0)
        ForEach(notice.actions, id: \.rawValue) { action in
          Button {
            perform(action)
          } label: {
            Text(action.title).frame(minHeight: style.actionHeight)
          }
          .buttonStyle(style.button)
          .accessibilityIdentifier("file-notice-\(action.rawValue)-\(paneId)")
        }
      }
      .padding(.horizontal, DesignTokens.Space.x10).frame(minHeight: 34)
      .paneInteriorFill(style.well, radius: style.radius)
      .accessibilityElement(children: .contain)
      .accessibilityIdentifier("file-notice-\(notice.kind.rawValue)-\(paneId)")
    }
  }
}
