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
    let faces = URL.applicationSupportDirectory.appending(
      path: "faces", directoryHint: .isDirectory)
    _companion = State(
      initialValue: WatchCompanion(
        link: WatchPhoneChannel(), player: WatchSpeaker(),
        installer: WatchFaceInstaller(directory: faces), watchId: WatchIdentity.id))
  }

  var body: some Scene {
    WindowGroup {
      WatchRootView(companion: companion)
        .onChange(of: phase, initial: true) { _, phase in
          if phase == .active { companion.becameActive() } else { companion.becameInactive() }
        }
    }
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
