import SwiftUI

/// The content of a sheet that is as tall as what is in it, and no taller than `heightLimit` (the
/// plan of `MacSheetLayoutPolicy`): in a short window the fields scroll between the header and the
/// footer, which stay in reach.
public struct ScrollingSheet<Header: View, Fields: View, Footer: View>: View {
  private let heightLimit: Double?
  private let spacing: CGFloat
  private let insets: EdgeInsets
  private let header: Header
  private let fields: Fields
  private let footer: Footer

  public init(
    heightLimit: Double?, spacing: CGFloat, insets: EdgeInsets, @ViewBuilder header: () -> Header,
    @ViewBuilder fields: () -> Fields, @ViewBuilder footer: () -> Footer
  ) {
    self.heightLimit = heightLimit
    self.spacing = spacing
    self.insets = insets
    self.header = header()
    self.fields = fields()
    self.footer = footer()
  }

  public var body: some View {
    VStack(alignment: .leading, spacing: spacing) {
      header
      ScrollView {
        VStack(alignment: .leading, spacing: spacing) { fields }
          .frame(maxWidth: .infinity, alignment: .leading)
      }
      .scrollBounceBehavior(.basedOnSize)
      footer
    }
    .padding(insets)
    .frame(maxHeight: heightLimit.map { CGFloat($0) })
    .fixedSize(horizontal: false, vertical: true)
  }
}
