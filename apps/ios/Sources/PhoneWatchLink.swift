import OSLog
import SoyehtClient
import UIKit
import WatchConnectivity

private let watchLinkLogger = Logger(subsystem: "com.soyeht.next", category: "watch")

/// The phone's WatchConnectivity session: the one place the iPhone app touches that framework. The
/// session and the messages are `WatchSessionBridge`'s (shared with the watch's app); this adds what
/// only the phone has: the pairing, the application context, the files and the background task. It
/// decides nothing: every rule is `WatchRelay`'s (contract 21).
@MainActor
final class PhoneWatchLink: WatchSessionBridge, WatchTransport {
  private var background = UIBackgroundTaskIdentifier.invalid
  var onTransferFinished: (@MainActor (URL) -> Void)?
  var onDeactivate: (@MainActor () -> Void)?
  var onActivate: (@MainActor () -> Void)?
  var onWatchStateChange: (@MainActor () -> Void)?

  var hasWatchApp: Bool {
    session?.activationState == .activated && session?.isPaired == true
      && session?.isWatchAppInstalled == true
  }

  func publish(_ envelope: WatchEnvelope) {
    do {
      try session?.updateApplicationContext(try envelope.dictionary())
    } catch {
      watchLinkLogger.error("application context refused")
    }
  }

  func transfer(file: URL, _ envelope: WatchEnvelope) {
    do {
      session?.transferFile(file, metadata: try envelope.dictionary())
    } catch {
      watchLinkLogger.error("file transfer refused")
    }
  }

  /// A face file's name is its face id (the library writes it so).
  var outstandingFaceIds: Set<String> {
    Set(
      (session?.outstandingFileTransfers ?? []).map {
        $0.file.fileURL.deletingPathExtension().lastPathComponent
      })
  }

  /// A session the watch has on holds a background task, so that the phone's app answers it
  /// while the phone is locked; the system ends it when it wants to, and the relay copes.
  func keepAwake(_ on: Bool) {
    if on, background == .invalid {
      background = UIApplication.shared.beginBackgroundTask(withName: "soyeht-watch-relay") {
        [weak self] in self?.release()
      }
    } else if !on {
      release()
    }
  }

  private func release() {
    guard background != .invalid else { return }
    UIApplication.shared.endBackgroundTask(background)
    background = .invalid
  }

  override func sessionActivated() { onActivate?() }

  override func sessionDeactivated() { onDeactivate?() }

  // MARK: WCSessionDelegate, the phone's part

  /// A face transfer ended: the relay may send that face again if the watch asks, and a failure
  /// is logged by its fact, never its text.
  nonisolated func session(
    _ session: WCSession, didFinish fileTransfer: WCSessionFileTransfer, error: Error?
  ) {
    if error != nil { watchLinkLogger.error("file transfer failed") }
    let file = fileTransfer.file.fileURL
    Task { @MainActor in self.onTransferFinished?(file) }
  }

  nonisolated func sessionWatchStateDidChange(_ session: WCSession) {
    Task { @MainActor in self.onWatchStateChange?() }
  }
}
