#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import Testing
  import WebKit

  @testable import SoyehtClient

  /// The joined picture's pixels per point of the page. It is the machine's screen density, or less
  /// for a page over the pixel budget, so a place in the page is not a place in the picture. The
  /// fixture's web view is 800 points wide.
  private func pixelsPerPoint(_ image: NSImage) -> Double { image.size.width / 800 }

  /// The color of the picture at a point of the page.
  private func color(of image: NSImage, x: Double, y: Double) -> NSColor? {
    guard let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
      return nil
    }
    let scale = pixelsPerPoint(image)
    return NSBitmapImageRep(cgImage: cgImage).colorAt(x: Int(x * scale), y: Int(y * scale))
  }

  private func hue(of image: NSImage, x: Double, y: Double) -> Double? {
    color(of: image, x: x, y: y).map { Double($0.hueComponent) * 360 }
  }

  private func hueDistance(_ left: Double, _ right: Double) -> Double {
    let difference = abs(left - right).truncatingRemainder(dividingBy: 360)
    return min(difference, 360 - difference)
  }

  @Test @MainActor func aReadStitchesEveryScreenInPlaceAndStopsAtTheEndOfThePage() async throws {
    let fixture = await WebPageFixture.loaded()

    let capture = try await fixture.read(screens: ProtocolLimits.webReadScreens)

    let pixels = capture.image.size.width * capture.image.size.height
    let png = capture.image.tiffRepresentation.flatMap { NSBitmapImageRep(data: $0) }?
      .representation(using: .png, properties: [:])

    #expect(pixels <= WebPageReader.pixelBudget)
    #expect((png?.count ?? .max) <= ProtocolLimits.webScreenshotBytes)
    #expect(capture.endOfPage)
    #expect(capture.screens > 1 && capture.screens <= ProtocolLimits.webReadScreens)
    // Each 300 px block sits where the page put it, below the 40 px bar, whichever screen it was taken on.
    for block in 0..<10 {
      let sampled = hue(of: capture.image, x: 700, y: Double(40 + block * 300 + 150))
      let expected = Double(WebTestPages.hue(block))
      #expect(
        sampled.map { hueDistance($0, expected) < 8 } == true,
        "block \(block): \(String(describing: sampled)) vs \(expected)")
    }
    let page = try await fixture.webView.callAsyncJavaScript(
      "return document.documentElement.scrollHeight", arguments: [:], in: nil,
      contentWorld: WebPageWorld.isolated)
    #expect(abs(capture.image.size.height / capture.image.size.width - 3_040.0 / 800) < 0.02)
    #expect((page as? Double) == 3_040)
  }

  @Test @MainActor func aReadReturnsTheVisibleTextAndLinksOnceEach() async throws {
    let fixture = await WebPageFixture.loaded()

    let capture = try await fixture.read(screens: ProtocolLimits.webReadScreens)

    let lines = capture.text.split(separator: "\n").map(String.init)
    #expect(lines.filter { $0 == "Sticky bar" }.count == 1)
    for block in 0..<10 { #expect(lines.filter { $0 == "Block \(block) text" }.count == 1) }
    #expect(
      capture.links.map(\.href) == [
        "https://reader.example/post/0", "https://reader.example/post/4",
        "https://reader.example/post/9",
      ])
    #expect(capture.links.first?.text == "Open post 0")
    #expect(!capture.truncated)
  }

  @Test @MainActor func aReadOfAnEndlessPageVisitsOnlyTheScreensItWasGiven() async throws {
    let fixture = WebPageFixture()
    await fixture.load(WebTestPages.endless, baseURL: "https://feed.example/")

    let capture = try await fixture.read(screens: 3)

    #expect(capture.screens == 3)
    #expect(!capture.endOfPage)
    #expect(capture.text.contains("Post 0"))
    #expect(capture.text.contains("Post 4"))
    let over = try await fixture.read(screens: ProtocolLimits.webReadScreens + 50)
    #expect(over.screens <= ProtocolLimits.webReadScreens)
  }

  @Test @MainActor func aReadStopsWhenTheCallerSaysAPersonTookOver() async throws {
    let fixture = await WebPageFixture.loaded()

    let failure = await fixture.read(failingAtCall: 3) {
      throw ClientFailure.webHost(.human_took_over, "taken")
    }

    #expect((failure as? ClientFailure)?.localizedDescription == "taken")
  }

  @Test @MainActor func aReadWithNoContentStillReturnsThePicture() async throws {
    let fixture = await WebPageFixture.loaded(WebTestPages.tall(blocks: 1))

    let capture = try await fixture.read(screens: 4, collectsContent: false)

    #expect(capture.screens == 1)
    #expect(capture.endOfPage)
    #expect(capture.text.isEmpty && capture.links.isEmpty)
  }

  @MainActor private func scrollOffset(_ fixture: WebPageFixture) async throws -> Double {
    let raw = try await fixture.webView.callAsyncJavaScript(
      "return window.scrollY", arguments: [:], in: nil, contentWorld: WebPageWorld.isolated)
    return (raw as? Double) ?? -1
  }

  @MainActor private func scroll(_ fixture: WebPageFixture, to offset: Double) async throws {
    _ = try await fixture.webView.callAsyncJavaScript(
      "window.scrollTo(0, \(offset))", arguments: [:], in: nil,
      contentWorld: WebPageWorld.isolated)
    try await Task.sleep(for: .milliseconds(400))
  }

  @Test @MainActor func aReadPutsThePersonsPlaceBackWhenItEnds() async throws {
    let fixture = await WebPageFixture.loaded()
    try await scroll(fixture, to: 900)

    let capture = try await fixture.read(screens: 3)

    #expect(capture.screens == 3)
    #expect(abs(try await scrollOffset(fixture) - 900) < 1)
  }

  @Test @MainActor func aReadThatFailsPutsThePlaceBackAndOneThatIsTakenOverDoesNot() async throws {
    let fixture = await WebPageFixture.loaded()
    try await scroll(fixture, to: 900)

    let resized = await fixture.read(failingAtCall: 5) {
      fixture.webView.setFrameSize(NSSize(width: 700, height: 500))
    }
    #expect((resized as? ClientFailure)?.localizedDescription.contains("resized") == true)
    #expect(abs(try await scrollOffset(fixture) - 900) < 1)

    fixture.webView.setFrameSize(NSSize(width: 800, height: 600))
    let taken = await fixture.read(failingAtCall: 6) {
      throw ClientFailure.webHost(.human_took_over, "taken")
    }
    #expect(taken != nil)
    #expect(abs(try await scrollOffset(fixture) - 900) > 1)
  }

  @Test @MainActor func aPinchZoomTakeoverMidReadStopsAsTakenOverWithoutRestoring() async throws {
    let fixture = await WebPageFixture.loaded()
    let run = fixture.reader.runScript
    defer { fixture.reader.runScript = run }
    var tookOver = false
    func readWithTakeover() async -> (any Error)? {
      do {
        _ = try await fixture.reader.read(
          screens: 3, collectsContent: false, deadline: .now + .seconds(60),
          between: {
            if tookOver { throw ClientFailure.webHost(.human_took_over, "taken") }
          })
        return nil
      } catch { return error }
    }

    try await scroll(fixture, to: 900)
    var bandsCalls = 0
    fixture.reader.runScript = { script, arguments in
      let result = try await run(script, arguments)
      if arguments["bands"] as? Bool == true {
        bandsCalls += 1
        if bandsCalls == 2 {
          tookOver = true
          fixture.webView.pageZoom = 1.5
        }
      }
      return result
    }
    let zoomed = await readWithTakeover()
    if case .webHost(.human_took_over, _)? = zoomed as? ClientFailure {
      let offset = try await scrollOffset(fixture)
      #expect(abs(offset - 900) > 1, "offset=\(offset)")
    } else {
      Issue.record("expected human_took_over, got \(String(describing: zoomed))")
    }

    fixture.webView.pageZoom = 1.0
    try await scroll(fixture, to: 900)
    tookOver = false
    let failed = NSError(
      domain: WKError.errorDomain, code: WKError.javaScriptResultTypeIsUnsupported.rawValue)
    fixture.reader.runScript = { script, arguments in
      if !tookOver, arguments["bands"] as? Bool == true {
        tookOver = true
        throw failed
      }
      return try await run(script, arguments)
    }
    let errored = await readWithTakeover()
    #expect((errored as NSError?)?.domain == WKError.errorDomain)
    let afterError = try await scrollOffset(fixture)
    #expect(abs(afterError - 900) > 1, "offset=\(afterError)")
  }

  @Test @MainActor func aTakeoverIsCheckedRightBeforeTheFirstScrollDown() async throws {
    let fixture = await WebPageFixture.loaded()

    // Checks: 1 before top, 2 before screen 1, 3 after state, 4 after tile, 5 before scroll down.
    let taken = await fixture.read(failingAtCall: 5) {
      throw ClientFailure.webHost(.human_took_over, "taken")
    }

    #expect(taken != nil)
    #expect(try await scrollOffset(fixture) == 0)
  }

  @Test @MainActor func aTakeoverDuringTheLastScreenFailsTheRead() async throws {
    let fixture = await WebPageFixture.loaded(WebTestPages.tall(blocks: 1))

    let failure = await fixture.read(screens: 1, failingAtCall: 4) {
      throw ClientFailure.webHost(.human_took_over, "taken")
    }

    #expect((failure as? ClientFailure)?.localizedDescription == "taken")
  }

  @Test @MainActor func aStickyBarTallerThanTheNativeJointLeavesNoBandInThePicture() async throws {
    let fixture = await WebPageFixture.loaded(WebTestPages.tall(barHeight: 90))

    for collectsContent in [true, false] {
      let capture = try await fixture.read(
        screens: ProtocolLimits.webReadScreens, collectsContent: collectsContent)

      #expect(capture.endOfPage, "collectsContent=\(collectsContent)")
      // Within 4 pixels: the two sides are rounded down apart from each other. A band is 50 points.
      #expect(
        abs(capture.image.size.height - 3_090 * pixelsPerPoint(capture.image)) < 4,
        "collectsContent=\(collectsContent)")
      var dark: [Int] = []
      for row in stride(from: 100, to: 3_085, by: 5) {
        let brightness = color(of: capture.image, x: 700, y: Double(row))?.brightnessComponent
        if (brightness ?? 0) < 0.5 { dark.append(row) }
      }
      #expect(dark.isEmpty, "collectsContent=\(collectsContent) dark rows at \(dark)")
    }
  }

  @Test @MainActor func aReadStopsAsStaleAndSkipsRestoreWhenThePageNavigatesMidRead() async throws {
    let fixture = await WebPageFixture.loaded()
    try await scroll(fixture, to: 900)

    let failure = await fixture.read(failingAtCall: 4) {
      fixture.webView.loadHTMLString(
        WebTestPages.tall(), baseURL: URL(string: "https://other.example/"))
    }

    if case .webHost(.stale_reference, _)? = failure as? ClientFailure {
      // Expected: the read stopped as soon as the page navigated.
    } else {
      Issue.record("expected stale_reference, got \(String(describing: failure))")
    }
    try await Task.sleep(for: .milliseconds(300))
    #expect(try await scrollOffset(fixture) < 1)
  }

  @Test @MainActor func aScriptThatANavigationEndedIsAStaleReadAndAnotherErrorStaysItself()
    async throws
  {
    let fixture = await WebPageFixture.loaded()
    let run = fixture.reader.runScript
    defer { fixture.reader.runScript = run }
    let ended = NSError(
      domain: WKError.errorDomain, code: WKError.javaScriptResultTypeIsUnsupported.rawValue)
    func failure(atFirst: Bool, leaving: Bool) async -> (any Error)? {
      var failed = false
      fixture.reader.runScript = { script, arguments in
        guard !failed, atFirst || arguments["bands"] as? Bool == true else {
          return try await run(script, arguments)
        }
        failed = true
        if leaving { fixture.reader.navigationStarted() }
        throw ended
      }
      do {
        _ = try await fixture.read(screens: 3, collectsContent: false)
        return nil
      } catch { return error }
    }

    for atFirst in [true, false] {
      let left = await failure(atFirst: atFirst, leaving: true)
      guard case .webHost(.stale_reference, _)? = left as? ClientFailure else {
        Issue.record("expected stale_reference, got \(String(describing: left))")
        continue
      }
    }
    // The page is still there: its own error, and the place it was scrolled to.
    try await scroll(fixture, to: 900)
    let stayed = await failure(atFirst: false, leaving: false)
    #expect((stayed as NSError?)?.domain == WKError.errorDomain)
    #expect(abs(try await scrollOffset(fixture) - 900) < 1)
  }

  /// What a snapshot of a view of `size` points gives on a screen of `scale` pixels per point.
  private func snapshot(of size: CGSize, scale: Int) throws -> NSImage {
    let context = try #require(
      CGContext(
        data: nil, width: Int(size.width) * scale, height: Int(size.height) * scale,
        bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue))
    return NSImage(cgImage: try #require(context.makeImage()), size: size)
  }

  @Test @MainActor func aScreenshotKeepsTheBudgetInThePixelsOfItsScreen() throws {
    let pane = CGSize(width: 1_440, height: 900)
    for (scale, wide, high) in [(1, 1_440, 900), (2, 2_529, 1_581)] {
      let sent = try WebPageReader.withinBudget(try snapshot(of: pane, scale: scale))

      // Read as the PNG encoder reads it.
      let bitmap = try #require(sent.tiffRepresentation.flatMap { NSBitmapImageRep(data: $0) })
      #expect(bitmap.pixelsWide == wide && bitmap.pixelsHigh == high, "at \(scale)")
      #expect(sent.size == pane)
    }
  }

  @Test @MainActor func aReadScrollsTheInnerScrollerWhenTheDocumentDoesNotScroll() async throws {
    let fixture = await WebPageFixture.loaded(WebTestPages.innerScroller())

    let capture = try await fixture.read(screens: ProtocolLimits.webReadScreens)

    #expect(capture.endOfPage)
    #expect(capture.screens > 1)
    #expect(capture.text.contains("Row 0 text") && capture.text.contains("Row 9 text"))
    for row in 0..<10 {
      let sampled = hue(of: capture.image, x: 700, y: Double(row * 300 + 150))
      #expect(
        sampled.map { hueDistance($0, Double(WebTestPages.hue(row))) < 8 } == true, "row \(row)")
    }
    let limited = try await fixture.read(screens: 2)
    #expect(limited.screens == 2)
    #expect(!limited.endOfPage)
  }

  @Test @MainActor func aReadOfAPageLongerThanTheScreenLimitSaysItDidNotReachTheEnd() async throws {
    let fixture = await WebPageFixture.loaded(WebTestPages.tall(blocks: 80))

    let capture = try await fixture.read(
      screens: ProtocolLimits.webReadScreens, collectsContent: false)

    #expect(capture.screens == ProtocolLimits.webReadScreens)
    #expect(!capture.endOfPage)
  }

  @Test @MainActor func aPageWithATextOfAnySizeOrHalfACharacterIsRead() async throws {
    let fixture = await WebPageFixture.loaded(
      WebTestPages.page(
        body: """
          <p id=half></p><p id=long style='height:20px;overflow:hidden'></p>
          <a id=far href='/x'>Far</a> <a href='/near' aria-label='Near'>Near</a>
          <button id=button></button>
          """,
        script: """
          document.getElementById('half').textContent = 'Half\\ud83d of it';
          document.getElementById('long').textContent = 'word '.repeat(400000);
          document.getElementById('far').href = '/' + 'x'.repeat(100000);
          document.getElementById('button').textContent = 'Go\\ude00 on';
          """))

    let capture = try await fixture.read(screens: 1)

    #expect(capture.text.hasPrefix("Half of it\nword word"))
    #expect(capture.text.utf8.count <= ProtocolLimits.webReadTextBytes)
    #expect(capture.text.utf8.count > ProtocolLimits.webReadTextBytes - 100)
    #expect(capture.links.map(\.href) == ["https://reader.example/near"])
    #expect(capture.truncated)
    let snapshot = try await fixture.actions.snapshot(generation: 1)
    #expect(String(describing: snapshot).contains("Go on"))
  }
#endif
