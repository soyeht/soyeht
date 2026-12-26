import AppKit
import SoyehtClient
import SoyehtProtocol
import SwiftUI

/// Opens and closes the details balloon of the rail's usage rings (`UsageHover`). It watches the
/// pointer itself while a balloon is open: a report that the pointer left a ring can come late
/// when the window is busy, and a balloon that waited for it stayed over the conversation.
@MainActor @Observable final class UsageHoverController {
  private(set) var state = UsageHover()
  /// Read only by the pointer watchdog, never by a view body, so `register` may write it from a
  /// view update without publishing a change.
  @ObservationIgnored private var views: [UsageProvider: WeakView] = [:]
  private var watchdog: Task<Void, Never>?
  private var pending: Task<Void, Never>?

  private struct WeakView { weak var view: NSView? }

  var shown: UsageProvider? { state.shown }

  func register(_ view: NSView, for provider: UsageProvider) {
    views[provider] = WeakView(view: view)
  }

  func pointer(_ provider: UsageProvider, inside: Bool) {
    apply(inside ? state.entered(provider) : state.left(provider))
    watch()
  }

  func pressed() {
    state.pointerGone()
    watch()
  }

  /// Opens the balloon of `opening` after `delay`, or closes the one that is open when it is nil.
  private func later(_ delay: Duration, opening: UsageProvider?) {
    pending?.cancel()
    pending = Task { [weak self] in
      do { try await Task.sleep(for: delay) } catch { return }
      guard let self else { return }
      withAnimation(.easeOut(duration: Self.fade)) {
        if let opening { state.openElapsed(on: opening) } else { state.graceElapsed() }
      }
      watch()
    }
  }

  /// While a balloon is open, looks every moment at where the pointer is and corrects what the
  /// reports missed, through the same steps as a report (`UsageHover.pointerSeen`).
  private func watch() {
    guard state.shown != nil else {
      watchdog?.cancel()
      watchdog = nil
      return
    }
    guard watchdog == nil else { return }
    watchdog = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: Self.watchInterval) } catch { return }
        guard let self else { return }
        if state.shown == nil {
          watchdog = nil
          return
        }
        apply(state.pointerSeen(over: ringUnderPointer()))
      }
    }
  }

  private static let watchInterval = Duration.milliseconds(100)
  /// The fade of a balloon in and out.
  static let fade = 0.12

  private func apply(_ step: UsageHover.Step) {
    switch step {
    case .none: break
    case .openAfterDelay:
      if let provider = state.hovered { later(UsageHover.openDelay, opening: provider) }
    case .closeAfterGrace: later(UsageHover.closeGrace, opening: nil)
    }
  }

  private func ringUnderPointer() -> UsageProvider? {
    views.first { _, entry in
      guard let view = entry.view, let window = view.window else { return false }
      let point = view.convert(window.mouseLocationOutsideOfEventStream, from: nil)
      return view.bounds.contains(point)
    }?.key
  }
}

/// Hands the ring's AppKit view to the controller, which asks it where the pointer is.
private struct RingViewReader: NSViewRepresentable {
  let controller: UsageHoverController
  let provider: UsageProvider

  func makeNSView(context: Context) -> NSView {
    let view = NSView()
    controller.register(view, for: provider)
    return view
  }

  func updateNSView(_ view: NSView, context: Context) {
    controller.register(view, for: provider)
  }
}

struct UsageRing: View {
  let reading: UsageReading
  let hover: UsageHoverController
  let onDetails: (UsageProvider) -> Void

  private var hovering: Bool { hover.shown == reading.provider }

  var body: some View {
    Button {
      hover.pressed()
      onDetails(reading.provider)
    } label: {
      VStack(spacing: 0) {
        ZStack {
          Circle()
            .fill(MacTheme.face)
            .frame(
              width: DesignTokens.UsageRing.faceDiameter,
              height: DesignTokens.UsageRing.faceDiameter)
          UsageRingGauge(presentation, geometry: Self.geometry, track: MacTheme.track)
            .frame(width: DesignTokens.UsageRing.diameter, height: DesignTokens.UsageRing.diameter)
          ProviderGlyph(reading.provider)
            .foregroundStyle(MacTheme.ink)
            .frame(
              width: DesignTokens.UsageRing.glyphSize, height: DesignTokens.UsageRing.glyphSize)
        }
        .frame(width: DesignTokens.UsageRing.diameter, height: DesignTokens.UsageRing.diameter)
        Text(presentation.percentage)
          .font(MacTheme.ui(DesignTokens.UsageRing.percentageSize, weight: .semibold))
          .foregroundStyle(presentation.isStale ? MacTheme.muted : MacTheme.secondary)
          .frame(height: DesignTokens.UsageRing.percentageHeight)
      }
      .opacity(presentation.emphasis.ringOpacity)
      .frame(width: DesignTokens.UsageRing.diameter, height: DesignTokens.UsageRing.height)
    }
    .buttonStyle(.plain)
    .paletteFocusRing(
      RoundedRectangle(cornerRadius: MacTheme.Radius.compact, style: .continuous)
    )
    .help("\(reading.provider.displayName) usage")
    .accessibilityLabel("\(reading.provider.displayName) usage \(presentation.percentage)")
    .accessibilityValue(presentation.isStale ? "Last known reading" : "")
    .accessibilityIdentifier("usage-ring-\(reading.provider.rawValue)")
    .background(RingViewReader(controller: hover, provider: reading.provider))
    .onHover { value in
      withAnimation(.easeOut(duration: UsageHoverController.fade)) {
        hover.pointer(reading.provider, inside: value)
      }
    }
    .overlay(alignment: .topLeading) {
      if hovering {
        UsageDetailBalloon(reading: reading)
          .offset(x: 48, y: -8)
          .allowsHitTesting(false)
          .transition(.opacity.combined(with: .scale(scale: 0.98, anchor: .topLeading)))
      }
    }
    .zIndex(hovering ? 20 : 0)
  }

  private static let geometry = UsageRingGeometry(
    arcWidth: DesignTokens.UsageRing.arcWidth, trackWidth: DesignTokens.UsageRing.trackWidth)

  private var presentation: UsagePresentation { UsagePresentation(reading) }
}

struct UsageDetailBalloon: View {
  let reading: UsageReading

  private var model: UsageDetailModel { UsageDetailModel(reading, onThisMac: true) }

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x6) {
      header
      switch model.content {
      case .notice(let notice):
        stateMessage(notice)
      case .windows(let rows, let hint):
        ForEach(Array(rows.enumerated()), id: \.offset) { UsageWindowRow(row: $0.element) }
        if let hint {
          Text(hint)
            .font(MacTheme.ui(MacTheme.TypeScale.micro))
            .foregroundStyle(MacTheme.muted)
            .fixedSize(horizontal: false, vertical: true)
        }
      }
      // The source line is a sentence with a login's name in it: it wraps, it is never cut.
      Text(model.footer)
        .font(MacTheme.ui(MacTheme.TypeScale.micro))
        .foregroundStyle(MacTheme.muted)
        .fixedSize(horizontal: false, vertical: true)
    }
    .padding(MacTheme.Space.x12)
    .frame(width: 250, alignment: .leading)
    .foregroundStyle(MacTheme.ink)
    .floatingSurface(.menu)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("usage-detail-\(reading.provider.rawValue)")
  }

  private var header: some View {
    HStack(spacing: MacTheme.Space.x6) {
      Circle().fill(model.statusColor(in: SoyehtThemeColors.active)).frame(width: 8, height: 8)
      Text(model.providerName)
        .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
      Spacer(minLength: MacTheme.Space.x4)
      Text(model.reset)
        .font(MacTheme.ui(MacTheme.TypeScale.micro))
        .foregroundStyle(MacTheme.muted)
    }
    .frame(height: 16)
  }

  private func stateMessage(_ notice: UsageDetailModel.Notice) -> some View {
    Label(notice.message, systemImage: notice.symbol)
      .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
      .foregroundStyle(MacTheme.secondary)
      .fixedSize(horizontal: false, vertical: true)
      .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading)
  }
}

private struct UsageWindowRow: View {
  let row: UsageDetailModel.Row

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x3) {
      HStack(spacing: MacTheme.Space.x4) {
        Text(row.label)
          .font(MacTheme.ui(MacTheme.TypeScale.small, weight: .semibold))
        Spacer(minLength: MacTheme.Space.x4)
        Text(row.percentage)
          .font(MacTheme.ui(MacTheme.TypeScale.micro, weight: .semibold))
        Text(row.reset)
          .font(MacTheme.ui(MacTheme.TypeScale.micro))
          .foregroundStyle(MacTheme.muted)
      }
      GeometryReader { geometry in
        ZStack(alignment: .leading) {
          Capsule().fill(MacTheme.well)
          Capsule().fill(row.band.color)
            .opacity(row.barOpacity)
            .frame(width: geometry.size.width * row.fraction)
        }
      }
      .frame(height: 6)
    }
  }
}

struct UsageSettingsDetail: View {
  @Bindable var client: EngineClient
  @Binding var selectedProvider: UsageProvider?
  @State private var refreshNotice: String?

  var body: some View {
    VStack(alignment: .leading, spacing: MacTheme.Space.x16) {
      HStack {
        Text("Usage").font(MacTheme.ui(MacTheme.TypeScale.heading, weight: .semibold))
        Spacer()
        Button(action: refresh) {
          Label("Refresh", systemImage: "arrow.clockwise")
        }
        .buttonStyle(.floatingSecondary)
      }
      Text("Subscription windows reported by the provider tools signed in on the computer.")
        .font(MacTheme.ui(MacTheme.TypeScale.caption))
        .foregroundStyle(MacTheme.secondary)
      if let refreshNotice {
        Text(refreshNotice)
          .font(MacTheme.ui(MacTheme.TypeScale.small))
          .foregroundStyle(MacTheme.secondary)
      }
      ViewThatFits(in: .horizontal) {
        HStack(alignment: .top, spacing: MacTheme.Space.x16) {
          providerList(width: 210)
          selectedDetail
          Spacer(minLength: 0)
        }
        ScrollView(.vertical) {
          VStack(spacing: MacTheme.Space.x12) {
            providerList(width: nil)
            selectedDetail
          }
          .frame(maxWidth: .infinity)
        }
      }
      Spacer(minLength: 0)
    }
    .padding(.vertical, MacTheme.Space.x16)
    .padding(.horizontal, 22)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .background(MacTheme.face, in: RoundedRectangle(cornerRadius: MacTheme.Radius.control))
    .onAppear { chooseFirstProvider() }
    .onChange(of: client.usage.readings.map(\.provider)) { _, _ in chooseFirstProvider() }
    .onChange(of: selectedProvider) { _, _ in refreshNotice = nil }
    .onChange(of: selectedReading?.fetchedAt) { _, _ in refreshNotice = nil }
    .onChange(of: client.connected) { _, connected in
      if connected { refreshNotice = nil }
    }
  }

  private var selectedReading: UsageReading? {
    client.usage.readings.first { $0.provider == selectedProvider }
  }

  private func providerList(width: CGFloat?) -> some View {
    VStack(spacing: MacTheme.Space.x8) {
      ForEach(client.usage.readings, id: \.provider) { reading in
        let presentation = UsagePresentation(reading)
        Button {
          selectedProvider = reading.provider
        } label: {
          HStack(spacing: MacTheme.Space.x10) {
            ProviderGlyph(reading.provider).frame(width: 18, height: 18)
            Text(reading.provider.displayName)
              .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
            Spacer()
            Text(presentation.percentage)
              .font(MacTheme.ui(MacTheme.TypeScale.control, weight: .semibold))
          }
          .foregroundStyle(presentation.isStale ? MacTheme.muted : MacTheme.ink)
          .padding(.horizontal, MacTheme.Space.x12)
          .frame(maxWidth: .infinity, minHeight: 42)
          .background(
            selectedProvider == reading.provider ? MacTheme.well : Color.clear,
            in: RoundedRectangle(cornerRadius: MacTheme.Radius.compact))
        }
        .buttonStyle(.plain)
      }
    }
    .padding(MacTheme.Space.x8)
    .frame(width: width)
    .floatingSurface(.menu, casts: false)
  }

  @ViewBuilder private var selectedDetail: some View {
    if let reading = selectedReading {
      UsageDetailBalloon(reading: reading)
    } else {
      Text("No usage reader is available.")
        .font(MacTheme.ui(MacTheme.TypeScale.caption, weight: .semibold))
        .foregroundStyle(MacTheme.secondary)
        .frame(maxWidth: .infinity, minHeight: 122)
    }
  }

  private func chooseFirstProvider() {
    if selectedReading == nil { selectedProvider = client.usage.readings.first?.provider }
  }

  private func refresh() {
    let provider = selectedProvider
    refreshNotice = nil
    Task {
      do {
        try await client.refreshUsage(provider)
        if selectedProvider == provider { refreshNotice = nil }
      } catch is CancellationError {
      } catch {
        if selectedProvider == provider {
          refreshNotice = UsageReplica.refreshNotice(for: error)
        }
      }
    }
  }
}
