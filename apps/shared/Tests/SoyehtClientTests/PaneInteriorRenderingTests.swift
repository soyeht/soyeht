#if os(macOS)
  import SwiftUI
  import Testing

  /// A drawing registers the faces of the app before its view is measured, whatever test ran before.
  /// One that measured first got the system's face, and the same button had two sizes in one run.
  ///
  /// The rule is what is checked, not a size: registering cannot be taken back for one test, so the
  /// flag is, and a drawing that leaves it down until its view is laid out fails here in any order.
  @MainActor @Test func aDrawingRegistersTheFacesBeforeItsViewIsLaidOut() throws {
    let seen = FacesSeen()
    PaneInteriorRendering.fontsRegistered = false
    _ = try #require(
      PaneInteriorRendering.bitmap(
        FacesProbe(seen: seen), size: CGSize(width: 20, height: 20), turns: 1))
    #expect(seen.registered.first == true)
  }

  @MainActor private final class FacesSeen {
    var registered: [Bool] = []
  }

  private struct FacesProbe: View {
    let seen: FacesSeen

    var body: some View {
      seen.registered.append(PaneInteriorRendering.fontsRegistered)
      return Color.clear
    }
  }
#endif
