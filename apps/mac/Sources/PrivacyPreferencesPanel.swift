import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// What Soyeht does with your data, in plain words: the same page the Windows and Linux app shows
/// (`SafeDefaultsPresentation.privacy`, contract 25).
struct PrivacyPreferencesPanel: View {
  var body: some View {
    ScrollView(.vertical) {
      VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
        Text(ClientPolicy.privacyTitle)
          .font(MacTheme.chrome(MacTheme.TypeScale.subheading, weight: .bold))
        ForEach(Array(SafeDefaultsPresentation.privacy.enumerated()), id: \.offset) { _, entry in
          if entry.isHeading {
            Text(entry.text)
              .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
              .padding(.top, MacTheme.Space.x6)
          } else {
            Text(entry.text)
              .font(MacTheme.chrome(MacTheme.TypeScale.caption))
              .foregroundStyle(MacTheme.secondary)
              .fixedSize(horizontal: false, vertical: true)
          }
        }
      }
      .frame(maxWidth: .infinity, alignment: .topLeading)
      .padding(MacTheme.Space.x14)
    }
    .accessibilityIdentifier("privacy-preferences")
  }
}
