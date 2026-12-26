import SoyehtClient
import SwiftUI

struct WebLoadFailureView: View {
  let failure: WebLoadFailure
  let canDismiss: Bool
  let reload: () -> Void
  let dismiss: () -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x10) {
      HStack(spacing: MacTheme.Space.x8) {
        Image(systemName: "exclamationmark.triangle.fill")
          .foregroundStyle(MacTheme.warning)
        Text(failure.title)
          .font(MacTheme.ui(MacTheme.TypeScale.subheading, weight: .bold))
          .foregroundStyle(MacTheme.ink)
      }
      Text(failure.detail)
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
      if !failure.url.isEmpty {
        Text(failure.url)
          .font(MacTheme.mono(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.muted)
          .textSelection(.enabled)
          .lineLimit(2)
      }
      HStack(spacing: MacTheme.Space.x10) {
        Button(action: reload) {
          Label("Reload", systemImage: "arrow.clockwise")
            .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
            .foregroundStyle(MacTheme.accent)
        }
        .buttonStyle(.plain)
        if canDismiss {
          Button("Dismiss", action: dismiss)
            .font(MacTheme.ui(MacTheme.TypeScale.small))
            .foregroundStyle(MacTheme.secondary)
            .buttonStyle(.plain)
        }
      }
    }
    .padding(MacTheme.Space.x16)
    .frame(maxWidth: 420, alignment: .leading)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(MacTheme.canvas)
    .clipShape(RoundedRectangle(cornerRadius: MacTheme.Radius.control, style: .continuous))
  }
}

struct WebNoticeBanner: View {
  let message: String
  let dismiss: () -> Void

  var body: some View {
    HStack(spacing: MacTheme.Space.x10) {
      Image(systemName: "exclamationmark.triangle.fill")
        .foregroundStyle(MacTheme.warning)
      Text(message)
        .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(MacTheme.ink)
        .lineLimit(2)
      Spacer(minLength: 0)
      Button("Dismiss", action: dismiss)
        .font(MacTheme.ui(MacTheme.TypeScale.small))
        .foregroundStyle(MacTheme.secondary)
        .buttonStyle(.plain)
    }
    .padding(.horizontal, MacTheme.Space.x12)
    .padding(.vertical, MacTheme.Space.x8)
    .paneCard(radius: MacTheme.Radius.pill)
    .padding(MacTheme.Space.x12)
  }
}
