import Foundation
import SoyehtWatchRelay
import WatchConnectivity

/// The watch's WatchConnectivity session: the one place the watch app touches that framework. The
/// session and the messages are `WatchSessionBridge`'s (shared with the phone's app); this adds
/// what only the watch has: the application context and the files it is sent. It decides nothing.
@MainActor
final class WatchPhoneChannel: WatchSessionBridge, WatchPhoneLink {
  var onContext: (@MainActor (WatchEnvelope) -> Void)?
  var onFile: (@MainActor (URL, WatchEnvelope) -> Void)?

  var receivedContext: WatchEnvelope? {
    guard let session else { return nil }
    do { return try WatchEnvelope(dictionary: session.receivedApplicationContext) } catch {
      return nil  // no context yet, or one that is not the relay's
    }
  }

  // MARK: WCSessionDelegate, the watch's part

  nonisolated func session(
    _ session: WCSession, didReceiveApplicationContext context: [String: Any]
  ) {
    let envelope: WatchEnvelope
    do { envelope = try WatchEnvelope(dictionary: context) } catch { return }
    Task { @MainActor in self.onContext?(envelope) }
  }

  nonisolated func session(_ session: WCSession, didReceive file: WCSessionFile) {
    guard let metadata = file.metadata else { return }
    let envelope: WatchEnvelope
    do { envelope = try WatchEnvelope(dictionary: metadata) } catch { return }
    // The system removes the file when this returns: it is copied first.
    let copy = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    do { try FileManager.default.copyItem(at: file.fileURL, to: copy) } catch { return }
    Task { @MainActor in
      // The copy is the receiver's to remove; with no receiver it is removed here.
      if let onFile = self.onFile { onFile(copy, envelope) } else { Self.remove(copy) }
    }
  }

  private nonisolated static func remove(_ copy: URL) {
    do { try FileManager.default.removeItem(at: copy) } catch {
      // It is in the app's temporary folder, which the system empties.
    }
  }
}
