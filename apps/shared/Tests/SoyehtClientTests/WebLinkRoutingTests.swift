import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func webLinkRoutingDefaultsLocalLinksInsideAndExternalLinksToTheSystem() throws {
  #expect(
    WebLinkRouting.destination(for: "http://localhost:5173/app")
      == .soyeht(try #require(URL(string: "http://localhost:5173/app"))))
  #expect(
    WebLinkRouting.destination(for: "http://127.0.0.1:8291")
      == .soyeht(try #require(URL(string: "http://127.0.0.1:8291"))))
  #expect(
    WebLinkRouting.destination(for: "https://example.test/docs")
      == .system(try #require(URL(string: "https://example.test/docs"))))
  #expect(
    WebLinkRouting.destination(
      for: "https://example.test/docs", openExternalLinksInSoyeht: true)
      == .soyeht(try #require(URL(string: "https://example.test/docs"))))
}

@Test func withoutWebPanesOnlyALocalAddressIsStillSoyehts() throws {
  let external = try #require(URL(string: "https://example.test/docs"))
  let local = try #require(URL(string: "http://localhost:5173/app"))
  for (url, expected) in [(external, WebLinkDestination.system(external)), (local, .soyeht(local))]
  {
    #expect(
      WebLinkRouting.destination(
        for: url.absoluteString, openExternalLinksInSoyeht: true, webPanes: false) == expected)
  }
}

@Test func webLinkRoutingRejectsUnsafeSchemesCredentialsAndMalformedValues() {
  for value in [
    "file:///private/tmp/secret", "javascript:alert(1)", "https://name:secret@example.test",
    "https://", "not a URL",
  ] {
    #expect(WebLinkRouting.destination(for: value) == nil)
  }
}

@Test func webLinksPreserveBoundariesAndStripSentencePunctuation() {
  let text = "Open https://example.test/docs, then http://localhost:5173/app."
  let links = WebLinkRouting.links(in: text)
  #expect(links.map(\.label) == ["https://example.test/docs", "http://localhost:5173/app"])
  #expect(links.map { String(text[$0.range]) } == links.map(\.label))
}

@Test func unusableAddressesDoNotConsumeTheWebLinkCap() {
  let bad = Array(repeating: "https://user:pass@example.test", count: ClientPolicy.capsWebLinks)
  let text = (bad + ["https://example.test/after"]).joined(separator: " ")
  #expect(WebLinkRouting.links(in: text).map(\.label) == ["https://example.test/after"])
}

@MainActor @Test func webLinkPreferencePersistsTheExternalOverride() {
  let store = MemoryPreferenceStore()
  let preferences = WebLinkPreferences(preferences: store)
  #expect(!preferences.openExternalLinksInSoyeht)
  preferences.setOpenExternalLinksInSoyeht(true)
  #expect(WebLinkPreferences(preferences: store).openExternalLinksInSoyeht)
}

private struct WebLinkVector: Decodable {
  var name: String
  var text: String
  var links: [String]
}

/// The rules every client shares: the desktop client's Rust linker passes the same file.
@Test func everySharedVectorLinksTheSameAddresses() throws {
  let file = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    .deletingLastPathComponent().deletingLastPathComponent()
    .appendingPathComponent("contracts/vectors/web-links.json")
  let all = try JSONDecoder().decode([WebLinkVector].self, from: Data(contentsOf: file))
  #expect(all.count > 15)
  for vector in all {
    #expect(WebLinkRouting.links(in: vector.text).map(\.label) == vector.links, "\(vector.name)")
  }
}
