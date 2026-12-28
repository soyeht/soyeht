#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import Testing
  import WebKit

  @testable import SoyehtClient

  private struct Pick: Decodable {
    let kind: String
    let element: Element?
    struct Element: Decodable {
      let outerHtml: String
      let viewportRect: WebRect
    }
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

  @Test @MainActor func thePickCropRectScalesWithPageZoomAndCapturesTheZoomedElement() async throws
  {
    let page = WebTestPages.page(
      body: """
        <div style="position:fixed;inset:0;background:#fff"></div>
        <div id=box style="position:fixed;left:300px;top:200px;width:80px;height:80px;background:#f00"></div>
        """, script: "")
    let fixture = await WebPageFixture.loaded(page)

    for zoom in [1.5, 0.75] {
      fixture.webView.pageZoom = zoom
      _ = try await script(WebElementPickerScripts.installScript, in: fixture)
      let picks = try await pick("box", in: fixture)
      let viewportRect = try #require(picks.first?.element?.viewportRect)
      let crop = try #require(
        WebElementPickerScripts.cropRect(
          for: viewportRect, zoom: zoom, in: fixture.webView.bounds))

      #expect(abs(crop.minX - (CGFloat(viewportRect.x) * zoom - 16)) < 1, "zoom=\(zoom)")
      #expect(abs(crop.minY - (CGFloat(viewportRect.y) * zoom - 16)) < 1, "zoom=\(zoom)")

      let config = WKSnapshotConfiguration()
      config.rect = crop
      let image = try await WebPageReader.snapshot(fixture.webView, configuration: config)
      let cgImage = try #require(image.cgImage(forProposedRect: nil, context: nil, hints: nil))
      let color = try #require(
        NSBitmapImageRep(cgImage: cgImage).colorAt(x: cgImage.width / 2, y: cgImage.height / 2))
      #expect(color.redComponent > 0.8 && color.greenComponent < 0.2, "zoom=\(zoom)")
    }
  }

  @Test @MainActor
  func webScriptUtf8PrefixNeverSplitsMultibyteOrSurrogateCharacters() async throws {
    let fixture = await WebPageFixture.loaded(pickerPage)
    let cut2 = try await script(
      "\(WebScriptBounds.utf8Prefix)\nreturn utf8Prefix('é'.repeat(20), 9);", in: fixture)
    let cut3 = try await script(
      "\(WebScriptBounds.utf8Prefix)\nreturn utf8Prefix('漢'.repeat(10), 8);", in: fixture)
    let cut4 = try await script(
      "\(WebScriptBounds.utf8Prefix)\nreturn utf8Prefix('a😀b', 4);", in: fixture)
    #expect(cut2 == "éééé" && cut2.utf8.count == 8)
    #expect(cut3 == "漢漢" && cut3.utf8.count == 6)
    #expect(cut4 == "a" && cut4.utf8.count == 1)
  }
#endif
