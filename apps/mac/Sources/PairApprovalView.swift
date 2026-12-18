import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// The one approval of a request to pair, used wherever the Mac can show one (the bar over the
/// window and the pairing sheet; ADR 0152). It always shows the comparison code the new device
/// shows, and what to do with it: no approval offers Allow without the code. A request whose
/// fingerprint has no code cannot be compared, so it can only be denied.
struct PairApprovalView: View {
  let request: PairPrompt
  /// `true` when the person allowed the request, `false` when they denied it.
  let decide: (Bool) -> Void

  var body: some View {
    VStack(spacing: MacTheme.Space.x12) {
      Text(PairingCopy.allowQuestion(request.deviceName, kind: request.deviceKind))
        .font(MacTheme.chrome(MacTheme.TypeScale.subheading, weight: .bold))
      Text(PairingCopy.fullControl).font(MacTheme.chrome(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary).multilineTextAlignment(.center)
        .accessibilityIdentifier("pair-full-control")
      if let code = request.comparisonCode {
        Text(code).font(MacTheme.mono(MacTheme.TypeScale.heading, weight: .semibold))
          .textSelection(.enabled)
          .accessibilityIdentifier("pair-comparison-code")
        Text(PairingCopy.compareOnMac).font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.secondary).multilineTextAlignment(.center)
      } else {
        Text(PairingCopy.noComparisonCode).font(MacTheme.chrome(MacTheme.TypeScale.caption))
          .foregroundStyle(MacTheme.danger).multilineTextAlignment(.center)
      }
      HStack {
        Button("Deny") { decide(false) }.buttonStyle(.paneSecondary)
        Button("Allow") { decide(true) }.buttonStyle(.panePrimary)
          .disabled(request.comparisonCode == nil)
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("pair-approval")
  }
}

/// One paired device of the list: its name, a short fingerprint that opens the whole one, and
/// whether it still has access.
struct PairedPhoneRow: View {
  let device: Device
  @State private var showingFingerprint = false

  var body: some View {
    HStack(spacing: MacTheme.Space.x12) {
      Image(systemName: device.kind == .computer ? "laptopcomputer" : "iphone")
        .font(.system(size: MacTheme.TypeScale.subheading, weight: .medium))
        .foregroundStyle(MacTheme.accent)
      VStack(alignment: .leading, spacing: MacTheme.Space.x2) {
        Text(PairingCopy.kindWord(device.kind).map { "\($0) · \(device.name)" } ?? device.name)
          .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
        Button {
          showingFingerprint = true
        } label: {
          HStack(spacing: MacTheme.Space.x4) {
            Text(compactFingerprint)
              .font(MacTheme.mono(MacTheme.TypeScale.small))
            Image(systemName: "ellipsis.circle")
              .font(.system(size: MacTheme.TypeScale.small, weight: .medium))
          }
          .foregroundStyle(MacTheme.secondary)
        }
        .buttonStyle(.plain)
        .help("Show full device fingerprint")
        .accessibilityLabel("Show full fingerprint for \(device.name)")
        .popover(isPresented: $showingFingerprint, arrowEdge: .bottom) {
          VStack(alignment: .leading, spacing: MacTheme.Space.x8) {
            Text("Device fingerprint")
              .font(MacTheme.chrome(MacTheme.TypeScale.caption, weight: .bold))
            Text(device.fingerprint)
              .font(MacTheme.mono(MacTheme.TypeScale.small))
              .textSelection(.enabled)
          }
          .padding(MacTheme.Space.x16)
          .frame(width: 520, alignment: .leading)
        }
      }
      Spacer()
      Text(device.revoked ? "Revoked" : "Paired")
        .font(MacTheme.chrome(MacTheme.TypeScale.small, weight: .semibold))
        .foregroundStyle(device.revoked ? MacTheme.danger : MacTheme.success)
    }
    .padding(MacTheme.Space.x14)
    .neoRaised(radius: MacTheme.Radius.control, elevation: .chip)
  }

  private var compactFingerprint: String {
    guard device.fingerprint.count > 17 else { return device.fingerprint }
    return "\(device.fingerprint.prefix(8))…\(device.fingerprint.suffix(8))"
  }
}
