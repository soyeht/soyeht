import Foundation
import Observation
import SoyehtClient
import SoyehtProtocol
import WebKit

struct WebElementSelection: Sendable {
  let package: WebElementPackage
  let images: [WebHostAttachment]
}

private struct PickEvent: Decodable {
  let kind: String
  let element: PickedMetadata?
}

private struct PickedMetadata: Decodable {
  let selector: String
  let path: [String]
  let outerHtml: String
  let styles: WebComputedStyles
  let accessibility: WebAccessibility
  let viewportRect: WebRect
  let pageRect: WebRect
}

@MainActor @Observable final class WebElementPicker {
  private let webView: WKWebView
  private var polling: Task<Void, Never>?
  private var session: UInt64 = 0
  private(set) var isActive = false
  private(set) var elements: [WebPickedElement] = []
  private(set) var images: [WebHostAttachment] = []

  init(webView: WKWebView) { self.webView = webView }

  var selection: WebElementSelection? {
    guard !elements.isEmpty, elements.count == images.count,
      let url = webView.url?.absoluteString
    else { return nil }
    return WebElementSelection(
      package: WebElementPackage(
        url: String(url.prefix(ProtocolLimits.webFieldBytes)),
        title: String((webView.title ?? "").prefix(ProtocolLimits.webTitleBytes)),
        elements: elements),
      images: images)
  }

  func toggle() {
    if isActive { deactivate(clear: false) } else { activate() }
  }

  func clear() {
    session &+= 1
    elements = []
    images = []
  }

  func takeSelection() -> WebElementSelection? {
    let value = selection
    deactivate(clear: true)
    return value
  }

  func navigationStarted() {
    deactivate(clear: true)
  }

  private func activate() {
    clear()
    isActive = true
    let token = session
    polling?.cancel()
    polling = Task { [weak self] in
      guard let self else { return }
      do {
        guard !Task.isCancelled, self.session == token, isActive else { return }
        _ = try await webView.callAsyncJavaScript(
          WebElementPickerScripts.installScript, arguments: [:], in: nil,
          contentWorld: WebPageWorld.isolated)
        guard !Task.isCancelled, self.session == token, isActive else {
          await removeFromPage()
          return
        }
        try await poll(token: token)
      } catch {
        guard !Task.isCancelled, self.session == token, isActive else { return }
        deactivate(clear: false)
      }
    }
  }

  private func deactivate(clear: Bool) {
    polling?.cancel()
    polling = nil
    isActive = false
    Task { @MainActor [weak self] in await self?.removeFromPage() }
    if clear { self.clear() }
  }

  private func removeFromPage() async {
    guard !isActive else { return }
    do {
      let result = try await webView.callAsyncJavaScript(
        WebElementPickerScripts.removeScript, arguments: [:], in: nil,
        contentWorld: WebPageWorld.isolated)
      _ = result as? Bool
    } catch {
      // Best effort, silent by design: a page that navigated or closed has no picker left.
    }
  }

  private func poll(token: UInt64) async throws {
    while !Task.isCancelled, session == token, isActive {
      try await Task.sleep(for: .milliseconds(80))
      guard !Task.isCancelled, session == token, isActive else { return }
      let events: [PickEvent] = try await decoded(WebElementPickerScripts.drainScript)
      guard !Task.isCancelled, session == token, isActive else { return }
      for event in events {
        guard !Task.isCancelled, session == token, isActive else { return }
        if event.kind == "cancelled" || event.kind == "finished" {
          deactivate(clear: false)
          return
        }
        if let element = event.element { await append(element, token: token) }
      }
    }
  }

  private func append(_ raw: PickedMetadata, token: UInt64) async {
    guard !Task.isCancelled, session == token, isActive else { return }
    guard elements.count < 20 else {
      deactivate(clear: false)
      return
    }
    let image: WebHostAttachment
    do {
      image = try await WebScreenshotCapture.capture(
        webView: webView, viewportRect: raw.viewportRect)
    } catch {
      // Skip a single element whose crop fails instead of wiping earlier Shift-clicked picks.
      return
    }
    guard !Task.isCancelled, session == token else { return }
    let component = await componentSource(selector: raw.selector)
    guard !Task.isCancelled, session == token, elements.count < 20 else { return }
    let element = WebPickedElement(
      selector: raw.selector, path: raw.path, outerHtml: raw.outerHtml,
      styles: raw.styles, accessibility: raw.accessibility,
      viewportRect: raw.viewportRect, pageRect: raw.pageRect,
      image: image.reference, component: component)
    elements.append(element)
    images.append(image)
  }

  /// Frameworks keep their component records on the page's own DOM objects, which an isolated
  /// world cannot see. So the one read that needs the page world runs only for a development
  /// host (the person's own page), once per picked element, and changes nothing (ADR 0109).
  private func componentSource(selector: String) async -> WebComponentSource? {
    guard WebObservationPolicy.observes(webView.url) else { return nil }
    // A failed or empty probe is the normal case (no framework, or a navigation in between): the
    // pick then simply carries no component.
    do {
      let raw = try await webView.callAsyncJavaScript(
        WebElementPickerScripts.componentScript, arguments: ["selector": selector], in: nil,
        contentWorld: .page)
      guard let json = raw as? String else { return nil }
      return try JSONDecoder().decode(WebComponentSource.self, from: Data(json.utf8))
    } catch {
      return nil
    }
  }

  private func decoded<T: Decodable>(_ script: String) async throws -> T {
    let raw = try await webView.callAsyncJavaScript(
      script, arguments: [:], in: nil, contentWorld: WebPageWorld.isolated)
    guard let json = raw as? String, let data = json.data(using: .utf8) else {
      throw ClientFailure.webHost(.internal_error, "The selected element is invalid.")
    }
    return try JSONDecoder().decode(T.self, from: data)
  }
}
