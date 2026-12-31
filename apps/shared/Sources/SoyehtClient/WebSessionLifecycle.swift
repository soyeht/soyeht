import Foundation
import SoyehtProtocol

/// Which web sessions a host makes and which it ends after the panes or the page shown change.
///
/// A host creates and ends sessions then, never while a view renders, so a view only reads the
/// session it is given. A session is made for a web pane that is on screen, and for the pane an
/// agent command names; a web pane in a workspace that is not shown costs nothing and loads
/// nothing.
public enum WebSessionLifecycle {
  /// The web panes that need a session: those of `shownWorkspaceId` when `destination` draws web
  /// panes. An agent command makes the session of the pane it names by itself.
  public static func needed(
    panes: [Pane], shownWorkspaceId: String?, destination: WorkspaceDestination
  ) -> Set<String> {
    guard destination.showsWebPanes else { return [] }
    return Set(
      panes.lazy.filter { $0.mode == .web && $0.workspaceId == shownWorkspaceId }.map(\.paneId))
  }

  /// The pane ids whose session no longer matches a web pane: the pane is gone or is no longer
  /// a web pane, or it switched between a private and a persistent session. `sessions` maps each
  /// live session's pane id to whether it is private.
  public static func ended(sessions: [String: Bool], panes: [Pane]) -> Set<String> {
    var current: [String: Bool] = [:]
    for pane in panes where pane.mode == .web { current[pane.paneId] = pane.incognito == true }
    return Set(sessions.filter { current[$0.key] != $0.value }.keys)
  }

  /// The size an unmounted web view takes until a pane mounts it and gives it the pane's size:
  /// the viewport when known and positive, otherwise the 1280×720 default.
  public static func unmountedSize(for viewport: WebViewport?) -> (width: Double, height: Double) {
    let width = viewport.map(\.width).flatMap { $0 > 0 ? Double($0) : nil } ?? 1_280
    let height = viewport.map(\.height).flatMap { $0 > 0 ? Double($0) : nil } ?? 720
    return (width, height)
  }
}

/// Tracks which mounted surfaces currently show a web page across windows, so hiding or closing
/// one window does not mark the page off-screen while another still shows it.
public struct WebPageVisibility<Surface: Hashable & Sendable>: Sendable {
  private var visible: Set<Surface> = []

  public init() {}

  public var isOnScreen: Bool { !visible.isEmpty }

  /// Records whether `surface` shows the page. Returns `true` when the page just left the screen
  /// everywhere (transitioned from shown to hidden).
  @discardableResult
  public mutating func setVisible(_ isVisible: Bool, for surface: Surface) -> Bool {
    let wasOnScreen = isOnScreen
    if isVisible {
      visible.insert(surface)
    } else {
      visible.remove(surface)
    }
    return wasOnScreen && !isOnScreen
  }
}

/// Pure navigation, new-window and download rules shared by the Mac web host and its tests
/// (ADR 0110).
public enum WebNavigationPolicy {
  public static func allowedWebURL(_ raw: String) -> URL? {
    guard let components = URLComponents(string: raw),
      let scheme = components.scheme?.lowercased(), ["http", "https"].contains(scheme),
      components.host?.isEmpty == false,
      // The engine holds no address with a user name: the pane would show the page before.
      components.percentEncodedUser == nil, components.percentEncodedPassword == nil
    else { return nil }
    return components.url
  }

  /// Regular panes allow `http`/`https` in the main frame, and also `about:blank`, `about:srcdoc`,
  /// `blob:` and `data:` inside subframes so embedded editors, previews and widgets still work.
  public static func allowsRegularNavigation(url: String, isSubframe: Bool) -> Bool {
    if allowedWebURL(url) != nil { return true }
    guard isSubframe else { return false }
    let lower = url.lowercased()
    return lower == "about:blank" || lower == "about:srcdoc"
      || lower.hasPrefix("blob:") || lower.hasPrefix("data:")
  }

  /// A new window opens in the same page when its address is `http` or `https`, never on a
  /// project page. From a subframe, only a link the person followed may open in the pane.
  public static func newWindowURL(
    isProjectPage: Bool, target: String?, fromMainFrame: Bool = true, isLinkActivated: Bool = false
  ) -> URL? {
    guard !isProjectPage, fromMainFrame || isLinkActivated, let target else { return nil }
    return allowedWebURL(target)
  }

  /// Whether a web command may run while a load failure card covers the page. Only navigating away
  /// or resizing the viewport is allowed; commands that read, picture or act on the page fail
  /// instead of reaching the hidden page behind the card.
  public static func allowsCommandDuringFailure(_ command: WebCommandKind) -> Bool {
    command == .navigate || command == .resize
  }

  /// Notice shown when a main-frame navigation is refused because its scheme is not `http` or
  /// `https`. Subframes stay silent.
  public static func refusedSchemeNotice(url: String, isMainFrame: Bool) -> String? {
    guard isMainFrame, allowedWebURL(url) == nil else { return nil }
    return WebLoadFailure.unsupportedSchemeNotice
  }

  public static func isDownloadResponse(
    canShowMIMEType: Bool, contentDisposition: String?
  ) -> Bool {
    if !canShowMIMEType { return true }
    let kind = contentDisposition?
      .split(separator: ";", maxSplits: 1).first?
      .trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    return kind == "attachment"
  }

  /// Whether the server asks for a name and a password the pane has no field for. A 401 without
  /// this header is a page with its own sign-in.
  public static func asksForPassword(status: Int, authenticate: String?) -> Bool {
    guard status == 401, let scheme = authenticate?.lowercased() else { return false }
    return scheme.hasPrefix("basic") || scheme.hasPrefix("digest")
  }

  /// Prompt for a web page's file picker so the person sees which site asks; only safe host
  /// characters are shown because the host comes from the page's origin.
  public static func openPanelMessage(host: String, allowsMultipleSelection: Bool) -> String {
    let cleaned = String(
      host.unicodeScalars.filter {
        ("a"..."z").contains($0) || ("A"..."Z").contains($0) || ("0"..."9").contains($0)
          || $0 == "." || $0 == "-" || $0 == ":"
      })
    let site = cleaned.isEmpty ? "this page" : cleaned
    let noun = allowsMultipleSelection ? "files" : "a file"
    return "Choose \(noun) for \(site)."
  }
}

/// Plain-language failure state shown inside a web pane when a navigation fails or the page
/// process terminates.
public struct WebLoadFailure: Equatable, Sendable {
  public static let downloadRefusedNotice =
    "File downloads are not supported in this pane. Open the page in your browser to download."

  public static let passwordRefusedNotice =
    "This page asks for a name and a password that cannot be entered here."

  public static let unsupportedSchemeNotice =
    "This link opens another app, which a web pane cannot do."

  public let url: String
  public let title: String
  public let detail: String

  public init(url: String, title: String, detail: String) {
    self.url = url
    self.title = title
    self.detail = detail
  }

  public static func crashed(url: String) -> WebLoadFailure {
    WebLoadFailure(
      url: url, title: "This page stopped responding",
      detail: "Reload the page to open it again.")
  }

  /// Maps a navigation error to a user-visible failure, or returns `nil` when the error is a
  /// cancellation or policy interruption that should not replace the page.
  public static func classify(
    domain: String, code: Int, url: String, fallback: String
  ) -> WebLoadFailure? {
    if domain == NSURLErrorDomain, code == NSURLErrorCancelled { return nil }
    // WebKitErrorFrameLoadInterruptedByPolicyChange (102) and PlugInWillHandleLoad (204).
    if domain == "WebKitErrorDomain", code == 102 || code == 204 { return nil }
    if domain == NSURLErrorDomain {
      let (title, detail) = urlErrorCopy(code: code, fallback: fallback)
      return WebLoadFailure(url: url, title: title, detail: detail)
    }
    let detail = fallback.isEmpty ? "The page failed to load." : fallback
    return WebLoadFailure(url: url, title: "Page could not be loaded", detail: detail)
  }

  private static func urlErrorCopy(code: Int, fallback: String) -> (String, String) {
    switch code {
    case NSURLErrorServerCertificateHasBadDate:
      return (
        "Certificate not trusted",
        "This site's security certificate has expired or has an invalid date."
      )
    case NSURLErrorServerCertificateNotYetValid:
      return (
        "Certificate not trusted",
        "This site's security certificate is not valid yet."
      )
    case NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasUnknownRoot,
      NSURLErrorClientCertificateRejected, NSURLErrorClientCertificateRequired:
      return (
        "Certificate not trusted",
        "This site's security certificate is not trusted and cannot be opened here."
      )
    case NSURLErrorSecureConnectionFailed:
      return ("Connection not secure", "Could not establish a secure connection to this site.")
    case NSURLErrorCannotFindHost:
      return ("Page could not be loaded", "The server could not be found.")
    case NSURLErrorCannotConnectToHost:
      return ("Page could not be loaded", "Could not connect to the server.")
    case NSURLErrorTimedOut:
      return ("Page could not be loaded", "The request timed out.")
    case NSURLErrorNotConnectedToInternet:
      return ("Page could not be loaded", "This computer is not connected to the internet.")
    case NSURLErrorNetworkConnectionLost:
      return ("Page could not be loaded", "The network connection was lost.")
    default:
      let detail = fallback.isEmpty ? "The page failed to load." : fallback
      return ("Page could not be loaded", detail)
    }
  }
}

/// Throttles address or title changes that a page makes itself: at most one report per `interval`,
/// with a trailing report so the last change is always told.
public struct WebNavigationThrottle: Sendable {
  public static let interval: Duration = .milliseconds(250)

  public enum Decision: Equatable, Sendable {
    case sendNow
    case schedule(Duration)
    case alreadyScheduled
  }

  private let interval: Duration
  private var lastSent: ContinuousClock.Instant?
  private var pending = false

  public init(interval: Duration = Self.interval) {
    self.interval = interval
  }

  public mutating func recordChange(at now: ContinuousClock.Instant) -> Decision {
    if let lastSent {
      let elapsed = now - lastSent
      if elapsed < interval {
        if pending { return .alreadyScheduled }
        pending = true
        return .schedule(interval - elapsed)
      }
    }
    lastSent = now
    pending = false
    return .sendNow
  }

  public mutating func markSent(at now: ContinuousClock.Instant) {
    lastSent = now
    pending = false
  }

  public mutating func flush(at now: ContinuousClock.Instant) -> Bool {
    guard pending else { return false }
    lastSent = now
    pending = false
    return true
  }
}
