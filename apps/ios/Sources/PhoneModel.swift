import Observation
import SoyehtClient
import UIKit

@MainActor @Observable
final class PhoneModel {
  var client: EngineClient?
  /// The access to the Mac this device is paired with, as the Keychain holds it.
  private(set) var credential: DeviceCredential?
  var pairing: PairingSession?
  var problem: String?
  /// A tapped pairing link that waits for the person's answer.
  var incomingPairing: IncomingPairing?
  /// A pane a tapped notification asked to show; cleared once it is on screen.
  var requestedPaneId: String?
  @ObservationIgnored let push = PhonePush()
  /// The phone's side of the watch relay (contract 21); it serves whichever client is current.
  @ObservationIgnored let watch = WatchRelay(transport: PhoneWatchLink())
  @ObservationIgnored private var pairTask: Task<Void, Never>?
  @ObservationIgnored private var loaded = false
  @ObservationIgnored private var pendingNotificationAnswers = 0

  init() {
    // A message of a watch may start the app with no screen (or find it in the background): the
    // engine client is resumed for it, and let go again when the last watch is gone and the app
    // is still in the background (contract 21 section 11).
    watch.wake = { [weak self] in self?.resume(quiet: true) }
    watch.onIdle = { [weak self] in self?.stopIfBackgroundIdle() }
  }

  /// `quiet`: a watch or background notice woke the app with no one looking. A credential that
  /// cannot be read then is not an alert for later, and is read again the next time (the Keychain
  /// may not be open yet); the person sees the problem only when they open the app.
  func loadCredential(quiet: Bool = false) {
    guard !loaded else { return }
    do {
      if let saved = try CredentialVault.load() {
        credential = saved
        client = EngineClient(credential: saved)
        watch.attach(client)
      }
      loaded = true
    } catch { if !quiet { problem = error.localizedDescription } }
  }

  func resume(quiet: Bool = false) {
    loadCredential(quiet: quiet)
    client?.start()
  }

  func stopIfBackgroundIdle() {
    if UIApplication.shared.applicationState == .background, !watch.hasSessions,
      pendingNotificationAnswers == 0
    {
      client?.stop()
    }
  }
  /// A link another app or a web page opened: the person is asked before it pairs (ADR 0129).
  /// The camera and the paste field pair at once through `pair`.
  /// A link that arrives while a pairing runs or anything is up over the app is ignored: it must not
  /// change what the person is deciding, and its own question could not be shown.
  func receive(link: String) {
    guard pairTask == nil, incomingPairing == nil, problem == nil, !Self.isCovered else { return }
    // A link can start the app: the computer it would replace is named in the question.
    loadCredential(quiet: true)
    do {
      incomingPairing = try IncomingPairing(link, replacing: credential)
    } catch { problem = error.localizedDescription }
  }
  /// Whether a sheet, a question or a popover of any view is on screen.
  private static var isCovered: Bool {
    UIApplication.shared.connectedScenes.contains { scene in
      (scene as? UIWindowScene)?.windows.contains {
        $0.rootViewController?.presentedViewController != nil
      } == true
    }
  }
  func pair(_ uri: String) {
    guard pairTask == nil else { return }
    do {
      let reachability = try PairingLink(uri).reachability
      #if targetEnvironment(simulator)
        _ = reachability  // The simulator shares the Mac's loopback.
      #else
        // On a device a loopback link names the phone itself: say why it cannot connect.
        if let text = reachability.problemText {
          problem = text
          return
        }
      #endif
    } catch {
      problem = error.localizedDescription
      return
    }
    let pairing = PairingSession()
    self.pairing = pairing
    pairTask = Task {
      defer {
        if self.pairing === pairing {
          self.pairing = nil
          pairTask = nil
        }
      }
      do {
        let paired = try await pairing.pair(uri, deviceName: UIDevice.current.name)
        guard self.pairing === pairing else { return }
        try CredentialVault.save(paired)
        let replaced = client
        credential = paired
        loaded = true
        requestedPaneId = nil
        client = EngineClient(credential: paired)
        watch.attach(client)
        client?.start()
        release(replaced)
      } catch is CancellationError {
        // ignored: cancellation already cleared the pairing state.
      } catch {
        if self.pairing === pairing { problem = error.localizedDescription }
      }
    }
  }
  func cancelPairing() {
    pairTask?.cancel()
    pairTask = nil
    pairing?.cancel()
    pairing = nil
  }
  /// Answers from a notification action through the same request the pane uses. When the
  /// Mac cannot be reached, the alert comes back so the person can try again.
  func answerFromNotification(
    paneId: String, requestId: String, optionId: String, retry: PhoneNotice
  ) async {
    pendingNotificationAnswers += 1
    defer {
      pendingNotificationAnswers -= 1
      stopIfBackgroundIdle()
    }
    guard let client else { return await retry.postUndelivered() }
    do {
      try await client.answerPermission(paneId: paneId, requestId: requestId, optionId: optionId)
    } catch {
      await retry.postUndelivered()
    }
  }
  func forgetMac() {
    do {
      try CredentialVault.forget()
      credential = nil
      requestedPaneId = nil
      let forgotten = client
      client = nil
      watch.attach(nil)
      release(forgotten)
    } catch { problem = error.localizedDescription }
  }

  private func release(_ old: EngineClient?) {
    guard let old else { return }
    guard old.connected else {
      old.stop()
      return
    }
    // Best effort, silent by design: a Mac this device no longer knows should stop
    // sending alerts, and it cannot be retried once replaced or forgotten.
    Task {
      do {
        try await old.unregisterPush()
      } catch {
        // ignored: the old Mac is being released and cannot be retried from here.
      }
      old.stop()
    }
  }
}
