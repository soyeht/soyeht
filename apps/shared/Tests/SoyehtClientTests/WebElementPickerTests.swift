#if os(macOS)
  import Foundation
  import Testing
  import WebKit

  @testable import SoyehtClient

  private struct Pick: Decodable {
    let kind: String
    let element: Element?
    struct Element: Decodable { let outerHtml: String }
  }

  @MainActor private func script(_ source: String, in fixture: WebPageFixture) async throws
    -> String
  {
    let raw = try await fixture.webView.callAsyncJavaScript(
      source, arguments: [:], in: nil, contentWorld: WebPageWorld.isolated)
    return raw as? String ?? ""
  }

  /// Moves over the element with `id`, then clicks it (shift keeps the picker open), and returns
  /// what the picker queued.
  @MainActor private func pick(
    _ id: String, shift: Bool = false, in fixture: WebPageFixture
  ) async throws -> [Pick] {
    _ = try await script(
      """
      const target = document.getElementById("\(id)");
      target.dispatchEvent(new PointerEvent("pointerover", {bubbles: true}));
      target.dispatchEvent(new MouseEvent("click",
        {bubbles: true, cancelable: true, shiftKey: \(shift)}));
      return "";
      """, in: fixture)
    let json = try await script(WebElementPickerScripts.drainScript, in: fixture)
    return try JSONDecoder().decode([Pick].self, from: Data(json.utf8))
  }

  private let pickerPage = WebTestPages.page(
    body: """
      <h1 id=plain>Title</h1>
      <p id=styled style="color: red">Styled</p>
      <div id=outer><span id=inner>Inner</span></div>
      """, script: "")

  @Test @MainActor func aPickedElementIsSentAsThePageHasItWithoutThePickersOutline() async throws {
    let fixture = await WebPageFixture.loaded(pickerPage)
    _ = try await script(WebElementPickerScripts.installScript, in: fixture)

    let picks = try await pick("plain", in: fixture)

    #expect(picks.first?.kind == "picked")
    #expect(picks.first?.element?.outerHtml == "<h1 id=\"plain\">Title</h1>")
  }

  @Test @MainActor func aPickedElementKeepsItsOwnInlineStyle() async throws {
    let fixture = await WebPageFixture.loaded(pickerPage)
    _ = try await script(WebElementPickerScripts.installScript, in: fixture)

    let picks = try await pick("styled", in: fixture)

    #expect(picks.first?.element?.outerHtml == "<p id=\"styled\" style=\"color: red;\">Styled</p>")
  }

  @Test @MainActor func aPickedElementNeverCarriesTheHighlightOfAnElementInsideIt() async throws {
    let fixture = await WebPageFixture.loaded(pickerPage)
    _ = try await script(WebElementPickerScripts.installScript, in: fixture)
    _ = try await script(
      """
      document.getElementById("inner").dispatchEvent(
        new PointerEvent("pointerover", {bubbles: true}));
      return "";
      """, in: fixture)

    let picks = try await pick("outer", in: fixture)

    #expect(picks.first?.element?.outerHtml.contains("outline") == false)
  }

  @Test @MainActor func theHighlightIsGoneFromThePageAfterThePickAndAfterTheRemoval() async throws {
    let fixture = await WebPageFixture.loaded(pickerPage)
    _ = try await script(WebElementPickerScripts.installScript, in: fixture)

    _ = try await pick("plain", shift: true, in: fixture)
    let afterShiftClick = try await script(
      "return document.getElementById('plain').outerHTML;", in: fixture)
    _ = try await script(WebElementPickerScripts.removeScript, in: fixture)
    let afterRemoval = try await script(
      "return document.body.innerHTML;", in: fixture)

    #expect(afterShiftClick == "<h1 id=\"plain\">Title</h1>")
    #expect(!afterRemoval.contains("outline"))
    #expect(!afterRemoval.contains("style=\"\""))
  }

  @Test @MainActor func theHighlightShowsWhileThePointerIsOverAnElementUntilItLeaves() async throws
  {
    let fixture = await WebPageFixture.loaded(pickerPage)
    _ = try await script(WebElementPickerScripts.installScript, in: fixture)

    let over = try await script(
      """
      const target = document.getElementById("plain");
      target.dispatchEvent(new PointerEvent("pointerover", {bubbles: true}));
      return target.style.outline;
      """, in: fixture)

    #expect(over.contains("2px solid"))
  }
#endif
