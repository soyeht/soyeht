import OSLog
import SoyehtClient
import UIKit
import WatchConnectivity

private let watchLinkLogger = Logger(subsystem: "com.soyeht.next", category: "watch")

/// The phone's WatchConnectivity session: the one place the iPhone app touches that framework. It
/// carries the relay's envelopes (contract 21) and decides nothing; every rule is `WatchRelay`'s.
@MainActor
final class PhoneWatchLink: NSObject, WatchTransport, WCSessionDelegate {
  private let session: WCSession? = WCSession.isSupported() ? .default : nil
  private var background = UIBackgroundTaskIdentifier.invalid
  var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)?
  var onReachabilityChange: (@MainActor () -> Void)?
  var onTransferFinished: (@MainActor (URL) -> Void)?

  override init() {
    super.init()
    session?.delegate = self
    session?.activate()
  }

  var isReachable: Bool { session?.activationState == .activated && session?.isReachable == true }

  var hasWatchApp: Bool {
    session?.activationState == .activated && session?.isPaired == true
      && session?.isWatchAppInstalled == true
  }

  func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
    guard let session, isReachable else { throw WatchTransportError.unreachable }
    let message = try envelope.dictionary()
    return try await withCheckedThrowingContinuation { continuation in
      session.sendMessage(
        message,
        replyHandler: { reply in
          do {
            continuation.resume(returning: try WatchEnvelope(dictionary: reply))
          } catch {
            continuation.resume(throwing: WatchTransportError.failed)
          }
        },
        errorHandler: { _ in continuation.resume(throwing: WatchTransportError.failed) })
    }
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

  // MARK: WCSessionDelegate

  nonisolated func session(
    _ session: WCSession, activationDidCompleteWith state: WCSessionActivationState,
    error: Error?
  ) {
    Task { @MainActor in self.onReachabilityChange?() }
  }

  nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
    Task { @MainActor in self.onReachabilityChange?() }
  }

  /// A face transfer ended: the relay may send that face again if the watch asks, and a failure
  /// is logged by its fact, never its text.
  nonisolated func session(
    _ session: WCSession, didFinish fileTransfer: WCSessionFileTransfer, error: Error?
  ) {
    if error != nil { watchLinkLogger.error("file transfer failed") }
    let file = fileTransfer.file.fileURL
    Task { @MainActor in self.onTransferFinished?(file) }
  }

  nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

  /// Another watch became the active one: the session starts again for it.
  nonisolated func sessionDidDeactivate(_ session: WCSession) { session.activate() }

  nonisolated func session(
    _ session: WCSession, didReceiveMessage message: [String: Any],
    replyHandler: @escaping ([String: Any]) -> Void
  ) {
    nonisolated(unsafe) let answer = replyHandler
    let envelope: WatchEnvelope
    do {
      envelope = try WatchEnvelope(dictionary: message)
    } catch {
      answer(Self.refusal)
      return
    }
    Task { @MainActor in
      let reply = await self.receive?(envelope)
      do {
        answer(try reply?.dictionary() ?? Self.refusal)
      } catch {
        answer(Self.refusal)
      }
    }
  }

  /// The answer to a message that is not one of the relay's, made as every answer is.
  private nonisolated static var refusal: [String: Any] {
    do {
      return try WatchMessage.ack(.refused(WatchAck.Code.malformed)).envelope(session: "")
        .dictionary()
    } catch {
      return [:]  // the system then answers with an empty dictionary
    }
  }
}
