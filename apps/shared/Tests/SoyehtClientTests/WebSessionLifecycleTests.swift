import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func pane(
  _ id: String, mode: PaneMode = .web, incognito: Bool? = nil, workspace: String = "w"
) -> Pane {
  var pane = PaneLayoutFixture.pane(id, workspace: workspace, mode: mode)
  pane.incognito = incognito
  return pane
}

@Test func aPageWithAUserNameInItsAddressIsNotOpened() {
  for refused in ["https://good.test@other.test/", "https://ana:key@example.com/"] {
    #expect(WebNavigationPolicy.allowedWebURL(refused) == nil, "\(refused)")
    #expect(!WebNavigationPolicy.allowsRegularNavigation(url: refused, isSubframe: true))
  }
  #expect(WebNavigationPolicy.allowedWebURL("https://example.com/@ana?to=b@c.d") != nil)
}

@Test func aSessionOfALiveWebPaneOfTheSameKindContinues() {
  #expect(
    WebSessionLifecycle.ended(
      sessions: ["a": false, "b": true], panes: [pane("a"), pane("b", incognito: true)]
    ).isEmpty)
  #expect(
    WebSessionLifecycle.ended(sessions: ["a": false], panes: [pane("a", incognito: false)]).isEmpty)
}

@Test func aSessionEndsWhenItsPaneIsGoneOrIsNoLongerAWebPane() {
  let ended = WebSessionLifecycle.ended(
    sessions: ["gone": false, "terminal": false, "web": false],
    panes: [pane("terminal", mode: .terminal), pane("web")])
  #expect(ended == ["gone", "terminal"])
}

@Test func aSessionEndsWhenItsPaneSwitchesBetweenPrivateAndPersistent() {
  #expect(
    WebSessionLifecycle.ended(
      sessions: ["a": false, "b": true], panes: [pane("a", incognito: true), pane("b")])
      == ["a", "b"])
}

@Test func aWebPaneWithoutASessionEndsNothing() {
  #expect(WebSessionLifecycle.ended(sessions: [:], panes: [pane("a")]).isEmpty)
}

private let twoWorkspaces = [
  pane("a", workspace: "one"), pane("b", workspace: "two"),
  pane("t", mode: .terminal, workspace: "one"),
]

@Test func onlyTheWebPanesOfTheShownWorkspaceNeedASession() {
  #expect(
    WebSessionLifecycle.needed(
      panes: twoWorkspaces, shownWorkspaceId: "one", destination: .agents) == ["a"])
  #expect(
    WebSessionLifecycle.needed(
      panes: twoWorkspaces, shownWorkspaceId: "none", destination: .web
    ).isEmpty)
}

@Test func switchingTheShownWorkspaceMakesTheOtherPanesNeedASession() {
  let before = WebSessionLifecycle.needed(
    panes: twoWorkspaces, shownWorkspaceId: "one", destination: .web)
  let after = WebSessionLifecycle.needed(
    panes: twoWorkspaces, shownWorkspaceId: "two", destination: .web)
  #expect(before == ["a"])
  #expect(after == ["b"])
}

@Test func aPageThatDrawsNoWebPaneNeedsNoSession() {
  for destination in WorkspaceDestination.allCases where !destination.showsWebPanes {
    #expect(
      WebSessionLifecycle.needed(
        panes: twoWorkspaces, shownWorkspaceId: "one", destination: destination
      ).isEmpty, "\(destination)")
  }
  #expect(WorkspaceDestination.agents.showsWebPanes && WorkspaceDestination.web.showsWebPanes)
}

@Test func regularPaneNavigationAllowsEmbeddedSubframesAndBlocksUnsafeSchemes() {
  let embedded = [
    "about:blank", "about:srcdoc", "blob:https://example.test/id",
    "data:text/html,<h1>Preview</h1>", "https://example.test/frame",
  ]
  for url in embedded {
    #expect(WebNavigationPolicy.allowsRegularNavigation(url: url, isSubframe: true), "\(url)")
  }
  for url in ["about:blank", "about:srcdoc", "blob:https://example.test/id", "data:text/plain,x"] {
    #expect(!WebNavigationPolicy.allowsRegularNavigation(url: url, isSubframe: false), "\(url)")
  }
  for unsafe in ["javascript:alert(1)", "file:///etc/passwd", "about:preferences"] {
    #expect(
      !WebNavigationPolicy.allowsRegularNavigation(url: unsafe, isSubframe: true), "\(unsafe)")
    #expect(
      !WebNavigationPolicy.allowsRegularNavigation(url: unsafe, isSubframe: false), "\(unsafe)")
  }
}

@Test func newWindowsOpenInTheSamePageOnlyForHttpAndHttpsOnRegularPanes() throws {
  #expect(
    WebNavigationPolicy.newWindowURL(isProjectPage: false, target: "https://example.test/next")
      == URL(string: "https://example.test/next"))
  #expect(
    WebNavigationPolicy.newWindowURL(isProjectPage: false, target: "http://localhost:3000/app")
      == URL(string: "http://localhost:3000/app"))
  for blocked in [nil, "javascript:alert(1)", "file:///tmp/a", "about:blank"] {
    #expect(WebNavigationPolicy.newWindowURL(isProjectPage: false, target: blocked) == nil)
  }
  #expect(
    WebNavigationPolicy.newWindowURL(isProjectPage: true, target: "https://example.test/next")
      == nil)
}

@Test func downloadResponsesAreDetectedFromMimeTypeOrAttachmentDisposition() {
  #expect(WebNavigationPolicy.isDownloadResponse(canShowMIMEType: false, contentDisposition: nil))
  for header in ["attachment", "ATTACHMENT", "attachment; filename=\"report.csv\""] {
    #expect(
      WebNavigationPolicy.isDownloadResponse(canShowMIMEType: true, contentDisposition: header),
      "\(header)")
  }
  for header in [nil, "inline", "inline; filename=preview.pdf"] {
    #expect(
      !WebNavigationPolicy.isDownloadResponse(canShowMIMEType: true, contentDisposition: header))
  }
}

@Test func onlyAServerThatAsksForAPasswordIsNamed() {
  let asks = WebNavigationPolicy.asksForPassword
  #expect(asks(401, "Basic realm=\"Staff\"") && asks(401, "Digest realm=\"a\""))
  #expect(!asks(401, nil) && !asks(401, "Bearer") && !asks(200, "Basic realm=\"Staff\""))
}

@Test func loadFailureClassifiesCertificatesNetworkCrashesAndIgnoresCancellations() {
  func classify(_ domain: String, _ code: Int) -> WebLoadFailure? {
    WebLoadFailure.classify(
      domain: domain, code: code, url: "https://bad-host.invalid/", fallback: "fallback")
  }
  #expect(classify(NSURLErrorDomain, NSURLErrorCancelled) == nil)
  #expect(classify("WebKitErrorDomain", 102) == nil)
  #expect(classify("WebKitErrorDomain", 204) == nil)

  for certCode in [
    NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasBadDate,
    NSURLErrorServerCertificateHasUnknownRoot, NSURLErrorServerCertificateNotYetValid,
  ] {
    let failure = classify(NSURLErrorDomain, certCode)
    #expect(failure?.title == "Certificate not trusted", "\(certCode)")
    #expect(failure?.url == "https://bad-host.invalid/")
  }

  let hostFailure = classify(NSURLErrorDomain, NSURLErrorCannotFindHost)
  #expect(hostFailure?.title == "Page could not be loaded")
  #expect(hostFailure?.detail == "The server could not be found.")

  let crash = WebLoadFailure.crashed(url: "https://heavy.example/")
  #expect(crash.title == "This page stopped responding")
  #expect(crash.url == "https://heavy.example/")
}

@Test func onlyNavigateAndResizeRunWhileALoadFailureCoversThePage() {
  #expect(WebNavigationPolicy.allowsCommandDuringFailure(.navigate))
  #expect(WebNavigationPolicy.allowsCommandDuringFailure(.resize))
  let blocked: [WebCommandKind] = [
    .read, .snapshot, .screenshot, .click, .type, .press, .hover, .select, .scroll, .evaluate,
    .wait, .console, .network,
  ]
  for command in blocked {
    #expect(!WebNavigationPolicy.allowsCommandDuringFailure(command), "\(command)")
  }
}

@Test func subframeNewWindowsOpenOnlyWhenThePersonFollowedALink() {
  let target = "https://example.test/next"
  #expect(
    WebNavigationPolicy.newWindowURL(
      isProjectPage: false, target: target, fromMainFrame: false, isLinkActivated: false) == nil)
  #expect(
    WebNavigationPolicy.newWindowURL(
      isProjectPage: false, target: target, fromMainFrame: false, isLinkActivated: true)
      == URL(string: target))
  #expect(
    WebNavigationPolicy.newWindowURL(
      isProjectPage: true, target: target, fromMainFrame: false, isLinkActivated: true) == nil)
  #expect(
    WebNavigationPolicy.newWindowURL(
      isProjectPage: false, target: target, fromMainFrame: true, isLinkActivated: false)
      == URL(string: target))
}

@Test func mainFrameRefusedSchemesSetANoticeAndSubframesStaySilent() {
  for blocked in ["mailto:user@example.test", "tel:+15551234", "file:///tmp/a", "myapp://open"] {
    #expect(
      WebNavigationPolicy.refusedSchemeNotice(url: blocked, isMainFrame: true)
        == WebLoadFailure.unsupportedSchemeNotice, "\(blocked)")
    #expect(WebNavigationPolicy.refusedSchemeNotice(url: blocked, isMainFrame: false) == nil)
  }
  #expect(
    WebNavigationPolicy.refusedSchemeNotice(url: "https://example.test/", isMainFrame: true) == nil)
}

@Test func pageNavigationChangesAreThrottledTo250MsWithATrailingReport() {
  var throttle = WebNavigationThrottle()
  let start = ContinuousClock.now
  let first = throttle.recordChange(at: start)
  #expect(first == .sendNow)
  let second = throttle.recordChange(at: start + .milliseconds(10))
  #expect(second == .schedule(.milliseconds(240)))
  let third = throttle.recordChange(at: start + .milliseconds(50))
  #expect(third == .alreadyScheduled)
  let flushed = throttle.flush(at: start + .milliseconds(250))
  #expect(flushed)
  let flushedAgain = throttle.flush(at: start + .milliseconds(250))
  #expect(!flushedAgain)
  let fourth = throttle.recordChange(at: start + .milliseconds(300))
  #expect(fourth == .schedule(.milliseconds(200)))
  throttle.markSent(at: start + .milliseconds(350))
  let flushedAfterMark = throttle.flush(at: start + .milliseconds(500))
  #expect(!flushedAfterMark)
  let fifth = throttle.recordChange(at: start + .milliseconds(600))
  #expect(fifth == .sendNow)
}

@Test func unmountedWebViewUsesViewportOrDefaultSize() {
  let fallback = WebSessionLifecycle.unmountedSize(for: nil)
  #expect(fallback.width == 1_280 && fallback.height == 720)
  let zero = WebSessionLifecycle.unmountedSize(
    for: WebViewport(width: 0, height: 0, preset: .responsive, zoomPercent: 100))
  #expect(zero.width == 1_280 && zero.height == 720)
  let mobile = WebSessionLifecycle.unmountedSize(
    for: WebViewport(width: 375, height: 667, preset: .iphone_se, zoomPercent: 100))
  #expect(mobile.width == 375 && mobile.height == 667)
}

@Test func pageStaysOnScreenWhileAnotherWindowStillShowsIt() {
  var visibility = WebPageVisibility<Int>()
  #expect(!visibility.isOnScreen)
  let shownFirst = visibility.setVisible(true, for: 1)
  #expect(!shownFirst && visibility.isOnScreen)
  let shownSecond = visibility.setVisible(true, for: 2)
  #expect(!shownSecond && visibility.isOnScreen)
  let hidFirst = visibility.setVisible(false, for: 1)
  #expect(!hidFirst && visibility.isOnScreen)
  let hidSecond = visibility.setVisible(false, for: 2)
  #expect(hidSecond && !visibility.isOnScreen)
  let hidAgain = visibility.setVisible(false, for: 2)
  #expect(!hidAgain)
}
