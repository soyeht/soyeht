#if canImport(WatchConnectivity)
  import Foundation
  import SoyehtProtocol
  import WatchConnectivity

  /// The part of the system's link that the phone's app and the watch's app share: the session, a
  /// message that waits for its answer, and the answer to a message of the other side (contract 21
  /// section 1). Each app adds what only its side has (files, the application context, the pairing)
  /// in a subclass. It decides nothing: every rule is the relay's.
  @MainActor open class WatchSessionBridge: NSObject, WCSessionDelegate {
    /// Nil when this device has no such link.
    public let session: WCSession?
    /// What is done with a message of the other side; its result is the answer it waits for.
    public var receive: (@MainActor (WatchEnvelope) async -> WatchEnvelope?)?
    /// The session was activated, or the other side became reachable or stopped being so.
    public var onReachabilityChange: (@MainActor () -> Void)?

    public override init() {
      session = WCSession.isSupported() ? .default : nil
      super.init()
      session?.delegate = self
      session?.activate()
    }

    public var isReachable: Bool {
      session?.activationState == .activated && session?.isReachable == true
    }

    /// Sends a message and waits for the other side's answer; nil when the answer is empty.
    public func send(_ envelope: WatchEnvelope) async throws -> WatchEnvelope? {
      guard let session, isReachable else { throw WatchLinkError.unreachable }
      let message = try envelope.dictionary()
      return try await withCheckedThrowingContinuation { continuation in
        session.sendMessage(
          message,
          replyHandler: { reply in
            do {
              continuation.resume(returning: try WatchEnvelope(dictionary: reply))
            } catch {
              // An empty answer, or one that is not the relay's: the message was heard.
              continuation.resume(returning: nil)
            }
          },
          errorHandler: { _ in continuation.resume(throwing: WatchLinkError.failed) })
      }
    }

    // MARK: WCSessionDelegate

    public nonisolated func session(
      _ session: WCSession, activationDidCompleteWith state: WCSessionActivationState,
      error: Error?
    ) {
      Task { @MainActor in
        self.sessionActivated()
        self.onReachabilityChange?()
      }
    }

    public nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
      Task { @MainActor in self.onReachabilityChange?() }
    }

    public nonisolated func session(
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
        do {
          answer(try await self.receive?(envelope)?.dictionary() ?? [:])
        } catch {
          answer(Self.refusal)
        }
      }
    }

    #if os(iOS)
      public nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

      /// Another watch became the active one: the session starts again for it.
      public nonisolated func sessionDidDeactivate(_ session: WCSession) {
        Task { @MainActor in self.sessionDeactivated() }
        session.activate()
      }
    #endif

    /// What the phone does when its session is activated: the system's state (the transfers it
    /// still holds) is readable from here on, and not before.
    open func sessionActivated() {}

    /// What the phone does when its session is deactivated (another watch became the active one).
    open func sessionDeactivated() {}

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
#endif
