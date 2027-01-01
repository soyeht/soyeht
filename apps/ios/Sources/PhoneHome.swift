import AVFoundation
import SoyehtClient
import SoyehtProtocol
import SwiftUI
import VisionKit

@MainActor enum PhonePalette {
  static var canvas: Color { SoyehtThemeColors.canvas }
  static var face: Color { SoyehtThemeColors.face }
  static var ink: Color { SoyehtThemeColors.ink }
  static var secondary: Color { SoyehtThemeColors.secondary }
  static var muted: Color { SoyehtThemeColors.muted }
  static var accent: Color { SoyehtThemeColors.accent }
  static var onAccent: Color { SoyehtThemeColors.onAccent }
  static var presentationLetterbox: Color { SoyehtThemeColors.presentationLetterbox }
  static var success: Color { SoyehtThemeColors.success }
  static var warning: Color { SoyehtThemeColors.warning }
  static var danger: Color { SoyehtThemeColors.danger }
}
struct PhoneHome: View {
  private enum ScanOutcome {
    case code(String)
    case failure(String)
  }

  @Bindable var model: PhoneModel
  @State private var scanning = false
  @State private var scanOutcome: ScanOutcome?
  @State private var uri = ""
  @State private var forgetFromMenu = false
  @State private var showingSettings = false
  var body: some View {
    root
      .tint(PhonePalette.accent)
      .onChange(of: DictationEngineStore.shared.installPrompt) { _, prompt in
        // The dictation shortcut found one engine installed: open the install step.
        if prompt != nil { showingSettings = true }
      }
      .onChange(of: model.client != nil) { _, paired in
        if paired { uri = "" } else { showingSettings = false }
      }
      .sheet(isPresented: $showingSettings) {
        if let client = model.client {
          PhoneSettings(client: client)
        }
      }
      .sheet(isPresented: $scanning, onDismiss: handleScanOutcome) {
        QRScanner { value in
          scanOutcome = .code(value)
          scanning = false
        } failure: { message in
          scanOutcome = .failure(message)
          scanning = false
        }
        .overlay(alignment: .topTrailing) {
          Button("Close") { scanning = false }.buttonStyle(.borderedProminent).padding(24)
        }
      }
      .alert(
        "Could not complete",
        isPresented: Binding(
          get: { model.problem != nil && !scanning && !showingSettings },
          set: { if !$0 { model.problem = nil } })
      ) {
        Button("OK") { model.problem = nil }
      } message: {
        Text(model.problem ?? "")
      }
      .alert(
        model.incomingPairing?.title ?? "",
        isPresented: Binding(
          get: { model.incomingPairing != nil }, set: { if !$0 { model.incomingPairing = nil } }),
        presenting: model.incomingPairing
      ) { incoming in
        Button("Pair") { model.pair(incoming.link) }
        Button("Cancel", role: .cancel) {}
      } message: { incoming in
        Text(incoming.message)
      }
  }
  /// Once a Mac is paired, its workspaces own the screen; before that, onboarding or the
  /// pending pairing does.
  @ViewBuilder private var root: some View {
    if model.pairing == nil, let client = model.client {
      PhoneWorkspaceSplit(
        client: client, requestedPaneId: $model.requestedPaneId,
        homeSheetOpen: showingSettings || scanning,
        dismissHomeSheets: dismissHomeSheets
      ) {
        PhoneComputerStatus(status: $0, forget: model.forgetMac)
      } options: {
        macOptions
      }
    } else {
      NavigationStack {
        Group {
          if let pairing = model.pairing { pairingView(pairing) } else { onboarding }
        }
        .phoneHomeColumn()
      }
    }
  }
  private var macOptions: some View {
    macOptionsMenu.confirmsForget(isPresented: $forgetFromMenu, forget: model.forgetMac)
  }
  private var macOptionsMenu: some View {
    Menu {
      Button {
        showingSettings = true
      } label: {
        Label("Settings", systemImage: "gearshape")
      }
      Button("Forget this computer", role: .destructive) { forgetFromMenu = true }
    } label: {
      Image(systemName: "ellipsis.circle")
    }
    .accessibilityLabel("Computer options")
  }
  private var onboarding: some View {
    ScrollView {
      VStack(spacing: 26) {
        SoyehtMark().padding(.top, 38)
        Text("Your work, with you").font(.system(size: 28, weight: .bold, design: .rounded))
          .multilineTextAlignment(.center)
        Text(PairingCopy.onboarding(on: DictationPlatform.current.title))
          .multilineTextAlignment(.center).foregroundStyle(PhonePalette.secondary)
        Button {
          scan()
        } label: {
          Label("Scan QR code", systemImage: "qrcode.viewfinder")
            .font(.headline).foregroundStyle(PhonePalette.face).frame(maxWidth: .infinity).padding(
              16)
        }.buttonStyle(.borderedProminent)
        DisclosureGroup("Use a pairing link") {
          VStack(spacing: 12) {
            TextField("soyeht-next://pair…", text: $uri, axis: .vertical)
              .textInputAutocapitalization(.never).autocorrectionDisabled()
              .textFieldStyle(.roundedBorder).accessibilityIdentifier("pairing-uri")
            Button("Connect") {
              model.pair(uri)
            }
            .disabled(uri.isEmpty)
          }.padding(.top, 10)
        }
        Text(
          "This device controls your computer: type in terminals, drive agents and answer permissions."
        )
        .font(.footnote).foregroundStyle(PhonePalette.secondary).multilineTextAlignment(.center)
      }.padding(28).frame(maxWidth: 560).frame(maxWidth: .infinity)
    }
  }
  private func pairingView(_ session: PairingSession) -> some View {
    VStack(spacing: 22) {
      ProgressView()
      Text(
        session.approvalCode == nil ? "Confirm on the computer" : ClientPolicy.pairingCodeTitle
      )
      .font(.system(.title2, design: .rounded, weight: .bold)).multilineTextAlignment(.center)
      Text(session.status).multilineTextAlignment(.center)
      if let code = session.approvalCode {
        pairingCode(code).accessibilityIdentifier("pairing-approval-code")
        pairingNote(ClientPolicy.pairingCodeInstruction)
        Text(session.comparisonCode).font(.system(.body, design: .monospaced))
        pairingNote(ClientPolicy.pairingCodeMismatch)
      } else {
        pairingNote(PairingCopy.compareOnDevice)
        pairingCode(session.comparisonCode)
      }
      Button("Cancel", role: .cancel) { model.cancelPairing() }
    }
    .padding(28)
    .phoneCenteredScroll()
  }
  private func pairingNote(_ text: String) -> some View {
    Text(text).font(.footnote).foregroundStyle(PhonePalette.secondary)
      .multilineTextAlignment(.center)
  }
  private func pairingCode(_ code: String) -> some View {
    Text(code).font(.system(size: 28, design: .monospaced))
      .textSelection(.enabled).padding(18).background(
        PhonePalette.face, in: RoundedRectangle(cornerRadius: 16))
  }

  private func dismissHomeSheets() {
    showingSettings = false
    scanning = false
  }

  private func scan() {
    Task {
      guard DataScannerViewController.isSupported else {
        model.problem =
          "The scanner is unavailable on this device. Use the pairing link."
        return
      }
      let allowed = await AVCaptureDevice.requestAccess(for: .video)
      guard allowed, DataScannerViewController.isAvailable else {
        model.problem = "Allow camera access in Settings or use the pairing link."
        return
      }
      scanOutcome = nil
      scanning = true
    }
  }

  private func handleScanOutcome() {
    guard let outcome = scanOutcome else { return }
    scanOutcome = nil
    switch outcome {
    case .code(let value): model.pair(value)
    case .failure(let message): model.problem = message
    }
  }
}

/// What stands in place of the panes while the computer is not connected: the wait for its state,
/// or the way out once it refused this device. The home and the pane beside it show the same one.
private struct PhoneComputerStatus: View {
  let status: PairedDeviceStatus
  let forget: () -> Void
  @State private var asking = false

  var body: some View {
    VStack(spacing: 20) {
      switch status {
      case .waiting(let text):
        ProgressView()
        Text("Fetching the computer's state…").font(.headline)
        explanation(text)
        Text("Keep Tailscale connected on both devices.")
          .font(.footnote).multilineTextAlignment(.center)
      case .pairAgain(let reason):
        Image(systemName: "lock").font(.largeTitle).accessibilityHidden(true)
        Text("Pair again on the computer").font(.headline)
        explanation(reason)
      }
      Button("Forget this computer") { asking = true }
        .confirmsForget(isPresented: $asking, forget: forget)
    }
    .padding(28)
    .phoneCenteredScroll()
  }

  private func explanation(_ text: String) -> some View {
    Text(text).font(.subheadline).multilineTextAlignment(.center)
      .foregroundStyle(PhonePalette.secondary)
  }
}

extension View {
  /// The question before the credential goes. It hangs on the control that asks it: on an iPad a
  /// confirmation is a popover, and one attached to the whole screen never showed.
  fileprivate func confirmsForget(
    isPresented: Binding<Bool>, forget: @escaping () -> Void
  ) -> some View {
    confirmationDialog(
      "Forget this computer?", isPresented: isPresented, titleVisibility: .visible
    ) {
      Button("Forget", role: .destructive, action: forget)
      Button("Cancel", role: .cancel) {}
    } message: {
      Text(
        "The credential will be removed from this device. To revoke access at the engine, use the computer."
      )
    }
  }

  /// The home column's frame, canvas and title, shared by onboarding and the pane sidebar.
  func phoneHomeColumn() -> some View {
    frame(maxWidth: .infinity, maxHeight: .infinity)
      .background(PhonePalette.canvas).foregroundStyle(PhonePalette.ink)
      .modifier(HomeTitleStyle())
  }

  /// Centers a card vertically when it fits and scrolls when text or landscape makes it taller.
  func phoneCenteredScroll() -> some View {
    GeometryReader { proxy in
      ScrollView {
        self.frame(maxWidth: .infinity, minHeight: proxy.size.height)
      }
      .scrollBounceBehavior(.basedOnSize)
    }
  }
}

/// A title does not wrap, so at an accessibility text size the sidebar's would end in an
/// ellipsis: it goes inline there and shows the product name alone.
private struct HomeTitleStyle: ViewModifier {
  @Environment(\.dynamicTypeSize) private var typeSize

  func body(content: Content) -> some View {
    content.navigationTitle(typeSize.isAccessibilitySize ? AppName.fallback : AppName.display())
      .navigationBarTitleDisplayMode(typeSize.isAccessibilitySize ? .inline : .automatic)
  }
}
