import OSLog
import SoyehtAvatar
import SoyehtTheme
import SoyehtWatchRelay
import SwiftUI

let watchLogger = Logger(subsystem: "com.soyeht.next.watch", category: "watch")

/// The watch app (contract 21): the face of the workspace's avatar, its voice, and the person's
/// answers, served by the iPhone app. Everything it decides is in `WatchCompanion`.
@main @MainActor
struct SoyehtWatchApp: App {
  @State private var companion: WatchCompanion
  @Environment(\.scenePhase) private var phase

  init() {
    // The watch is dark: the system draws its clock in white, which a light canvas would hide.
    SoyehtThemeStore.shared.select(.neoMidnightTeal)
    let faces = URL.applicationSupportDirectory.appending(
      path: "faces", directoryHint: .isDirectory)
    _companion = State(
      initialValue: WatchCompanion(
        link: WatchPhoneChannel(), player: WatchSpeaker(),
        installer: WatchFaceInstaller(directory: faces), watchId: WatchIdentity.id,
        memory: WatchSelectionDefaults()))
  }

  var body: some Scene {
    WindowGroup {
      WatchRootView(companion: companion)
        .onChange(of: phase, initial: true) { _, phase in
          // `inactive` is the system's own text sheet, a notification or a wrist that is falling:
          // the phone is told `bye` only when the app leaves the screen.
          switch phase {
          case .active: companion.becameActive()
          case .background: companion.becameInactive()
          default: break
          }
        }
    }
  }
}

/// The workspace shown last, kept in the app's own defaults: its id is a random string the phone
/// gave, and nothing of what the person said.
@MainActor
final class WatchSelectionDefaults: WatchSelectionMemory {
  private static let key = "soyeht.next.watch.selected"

  var workspaceId: String? {
    get { UserDefaults.standard.string(forKey: Self.key) }
    set { UserDefaults.standard.set(newValue, forKey: Self.key) }
  }
}

/// The watch's own id: made once and kept, so the phone knows the same watch again.
enum WatchIdentity {
  static let key = "soyeht.next.watch.id"

  static var id: String {
    if let held = UserDefaults.standard.string(forKey: key) { return held }
    let made = UUID().uuidString
    UserDefaults.standard.set(made, forKey: key)
    return made
  }
}
