import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func navigationReportCutsLongTitlesAndDropsOversizedAddresses() {
  let longTitle = String(repeating: "é", count: ProtocolLimits.webTitleBytes)
  let trimmed = WebNavigationReport(url: "https://a.test/page", title: longTitle)
  #expect(trimmed?.url == "https://a.test/page")
  #expect((trimmed?.title.utf8.count ?? 0) <= ProtocolLimits.webTitleBytes)
  #expect(trimmed?.title.isEmpty == false)

  let longURL =
    "https://signin.test/" + String(repeating: "a", count: ProtocolLimits.webFieldBytes)
  #expect(WebNavigationReport(url: longURL, title: "Sign in") == nil)

  let next = WebNavigationReport(url: "https://a.test/done", title: "Done")
  #expect(next != nil)
  #expect(next != trimmed)
}

@Test func openPanelMessageNamesOnlySafeHostCharacters() {
  #expect(
    WebNavigationPolicy.openPanelMessage(
      host: "docs.example-1.test", allowsMultipleSelection: false)
      == "Choose a file for docs.example-1.test.")
  #expect(
    WebNavigationPolicy.openPanelMessage(host: "::1", allowsMultipleSelection: true)
      == "Choose files for ::1.")
  #expect(
    WebNavigationPolicy.openPanelMessage(host: "", allowsMultipleSelection: false)
      == "Choose a file for this page.")
  #expect(
    WebNavigationPolicy.openPanelMessage(host: "  \n\t ", allowsMultipleSelection: true)
      == "Choose files for this page.")
  #expect(
    WebNavigationPolicy.openPanelMessage(
      host: "a.test\n\u{202E}click /here?", allowsMultipleSelection: false)
      == "Choose a file for a.testclickhere.")
}
