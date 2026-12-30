import AppKit
import Foundation
import SoyehtClient
import WebKit

extension MacWebSession: WKNavigationDelegate, WKUIDelegate {
  func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation?) {
    navigationGeneration &+= 1
    // The end of the navigation this one replaces may have put the capture back.
    pageObservation.navigationWillStart(to: webView.url)
    loadFailure = nil
    notice = nil
    structuredActions.navigationStarted()
    elementPicker.navigationStarted()
  }

  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation?) {
    committedURL = webView.url?.absoluteString
    pageObservation.pageIsShown(webView.url)
    reader.navigationStarted()
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation?) {
    loadFailure = nil
    reportCurrentNavigation()
  }

  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation?,
    withError error: any Error
  ) {
    recordFailure(error)
  }

  func webView(
    _ webView: WKWebView, didFail navigation: WKNavigation?, withError error: any Error
  ) {
    recordFailure(error)
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    let url = webView.url?.absoluteString ?? requestedURL?.absoluteString ?? ""
    loadFailure = WebLoadFailure.crashed(url: url)
  }

  private func recordFailure(_ error: any Error) {
    // While another navigation runs, the page that will be on the screen is not known yet.
    if !webView.isLoading { pageObservation.pageIsShown(webView.url) }
    let nsError = error as NSError
    let failedURL =
      (nsError.userInfo[NSURLErrorFailingURLStringErrorKey] as? String)
      ?? (nsError.userInfo[NSURLErrorFailingURLErrorKey] as? URL)?.absoluteString
      ?? requestedURL?.absoluteString ?? webView.url?.absoluteString ?? ""
    guard
      let failure = WebLoadFailure.classify(
        domain: nsError.domain, code: nsError.code, url: failedURL,
        fallback: nsError.localizedDescription)
    else { return }
    loadFailure = failure
  }

  /// Refuses `url`, and says so when the page itself was to leave for another app.
  private func refuse(_ url: URL, isMainFrame: Bool) -> WKNavigationActionPolicy {
    if let message = WebNavigationPolicy.refusedSchemeNotice(
      url: url.absoluteString, isMainFrame: isMainFrame)
    {
      notice = message
    }
    return .cancel
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction
  ) async -> WKNavigationActionPolicy {
    guard let url = navigationAction.request.url else { return .cancel }
    if navigationAction.shouldPerformDownload {
      notice = WebLoadFailure.downloadRefusedNotice
      return .cancel
    }
    let isMainFrame = navigationAction.targetFrame?.isMainFrame == true
    let isSubframe = navigationAction.targetFrame?.isMainFrame == false
    // A link of the page that asks for a new window is the page leaving, too.
    let saysRefusal =
      isMainFrame
      || (navigationAction.targetFrame == nil && navigationAction.sourceFrame.isMainFrame)
    if isProjectPage {
      // A project page goes only where its own address does; a frame may also load what the
      // page makes itself. A new window (no target frame) is never opened.
      guard
        ProjectPageNavigation.allows(
          isProjectPage: true, pageAddress: projectPageAddress, target: url.absoluteString,
          isMainFrame: isMainFrame, hasTargetFrame: navigationAction.targetFrame != nil)
      else { return refuse(url, isMainFrame: saysRefusal) }
    } else if !WebNavigationPolicy.allowsRegularNavigation(
      url: url.absoluteString, isSubframe: isSubframe)
    {
      return refuse(url, isMainFrame: saysRefusal)
    }
    if isMainFrame {
      pageObservation.navigationWillStart(to: url)
    }
    return .allow
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse
  ) async -> WKNavigationResponsePolicy {
    let response = navigationResponse.response as? HTTPURLResponse
    if WebNavigationPolicy.isDownloadResponse(
      canShowMIMEType: navigationResponse.canShowMIMEType,
      contentDisposition: response?.value(forHTTPHeaderField: "Content-Disposition"))
    {
      notice = WebLoadFailure.downloadRefusedNotice
      return .cancel
    }
    if navigationResponse.isForMainFrame, let response,
      WebNavigationPolicy.asksForPassword(
        status: response.statusCode,
        authenticate: response.value(forHTTPHeaderField: "WWW-Authenticate"))
    {
      notice = WebLoadFailure.passwordRefusedNotice
    }
    if navigationResponse.isForMainFrame {
      pageObservation.navigationWillStart(to: navigationResponse.response.url)
    }
    return .allow
  }

  /// A new window opens in the same page. Dialogs of a page (`alert`, `confirm`, `prompt`) stay at
  /// the web view's default, which closes them at once (ADR 0110).
  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
    for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    guard
      WebNavigationPolicy.newWindowURL(
        isProjectPage: isProjectPage, target: navigationAction.request.url?.absoluteString,
        fromMainFrame: navigationAction.sourceFrame.isMainFrame,
        isLinkActivated: navigationAction.navigationType == .linkActivated) != nil
    else { return nil }
    open(navigationAction.request)
    return nil
  }

  func webView(
    _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
    initiatedByFrame frame: WKFrameInfo
  ) async -> [URL]? {
    guard onScreen, openPanel == nil else { return nil }
    let panel = NSOpenPanel()
    panel.message = WebNavigationPolicy.openPanelMessage(
      host: frame.securityOrigin.host,
      allowsMultipleSelection: parameters.allowsMultipleSelection)
    panel.allowsMultipleSelection = parameters.allowsMultipleSelection
    panel.canChooseDirectories = parameters.allowsDirectories
    panel.canChooseFiles = !parameters.allowsDirectories
    openPanel = panel
    defer { if openPanel === panel { openPanel = nil } }
    // Not a sheet, which would hold Quit.
    let response = await panel.begin()
    return response == .OK ? panel.urls : nil
  }
}
