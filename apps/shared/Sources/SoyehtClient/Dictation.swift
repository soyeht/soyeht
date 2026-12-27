import Foundation
import Observation

/// One dictation: the engine to listen with, the options it starts with, and what the mic shows.
public struct DictationSession {
  public let recognizer: SpeechRecognizing
  public let options: SpeechSessionOptions
  /// Short name of the engine, shown above the mic while it listens.
  public let badge: String?
  /// Why another engine listens than the one chosen, when that is the case.
  public let note: String?

  public init(
    recognizer: SpeechRecognizing, options: SpeechSessionOptions = SpeechSessionOptions(),
    badge: String? = nil, note: String? = nil
  ) {
    self.recognizer = recognizer
    self.options = options
    self.badge = badge
    self.note = note
  }
}

/// Voice dictation into the composer: tap the mic to listen, tap again (or stay silent) to
/// stop, and the transcript is inserted where the cursor is.
///
/// idle → authorizing → recording → finishing → idle; a refusal or an error leaves
/// `failed` with the reason, and the next tap starts over.
@MainActor @Observable public final class DictationController {
  public enum State: Equatable, Sendable {
    case idle
    case authorizing
    case recording(String)
    case finishing(String)
    case failed(String)
  }

  /// Silence after speech that ends the dictation.
  public static let silenceTimeout: Duration = .seconds(2)
  /// How long the mic listens when nothing is said at all.
  public static let noSpeechTimeout: Duration = .seconds(8)
  /// How long a stopped recognizer may take to report its final transcript.
  public static let finishTimeout: Duration = .seconds(2)

  public private(set) var state: State = .idle
  /// Receives the transcript to insert into the composer.
  @ObservationIgnored public var onTranscript: (String) -> Void = { _ in }

  /// The engine's short name and the reason it was chosen, from the session that is running.
  public private(set) var badge: String?
  public private(set) var note: String?

  /// The microphone was asked for: the permission has been given.
  private var askedForMicrophone = false

  @ObservationIgnored private let makeSession: @MainActor () -> DictationSession
  @ObservationIgnored private let schedule: DictationScheduler
  @ObservationIgnored private var recognizer: SpeechRecognizing?
  @ObservationIgnored private var timer: DictationTimer?
  @ObservationIgnored private var session = 0

  /// `makeSession` runs on each tap that starts a dictation, never earlier, so rendering the
  /// composer never touches the Speech framework or the privacy prompts, and a change of engine
  /// takes effect on the next dictation.
  public init(
    makeSession: @escaping @MainActor () -> DictationSession,
    schedule: @escaping DictationScheduler = DictationController.taskScheduler
  ) {
    self.makeSession = makeSession
    self.schedule = schedule
  }

  public convenience init(
    makeRecognizer: @escaping @MainActor () -> SpeechRecognizing,
    schedule: @escaping DictationScheduler = DictationController.taskScheduler
  ) {
    self.init(makeSession: { DictationSession(recognizer: makeRecognizer()) }, schedule: schedule)
  }

  public var isRecording: Bool {
    if case .recording = state { return true }
    return false
  }

  public var isBusy: Bool {
    switch state {
    case .authorizing, .recording, .finishing: true
    case .idle, .failed: false
    }
  }

  /// The person has allowed the microphone and the system is opening it.
  public var isOpeningMicrophone: Bool { state == .authorizing && askedForMicrophone }

  public var failure: String? {
    if case .failed(let message) = state { return message }
    return nil
  }

  /// The mic button: start listening, or stop and insert what was heard. While the microphone
  /// opens nothing has been heard, and while a non-streaming engine waits for its answer the
  /// person may not want to wait, so a press gives the dictation up.
  public func toggle() {
    switch state {
    case .idle, .failed: start()
    case .recording: finish()
    case .authorizing: if isOpeningMicrophone { cancel() }
    case .finishing: if recognizer?.streamsPartials == false { cancel() }
    }
  }

  /// Stops without inserting anything, for example when the pane goes away.
  public func cancel() {
    end()
    state = .idle
  }

  private func end() {
    session += 1
    timer?.cancel()
    timer = nil
    recognizer?.cancel()
    recognizer = nil
  }

  private func start() {
    session += 1
    let current = session
    state = .authorizing
    askedForMicrophone = false
    self.recognizer?.cancel()
    let dictation = makeSession()
    let recognizer = dictation.recognizer
    self.recognizer = recognizer
    badge = dictation.badge
    note = dictation.note
    Task { @MainActor in
      let access = await recognizer.authorize()
      guard current == self.session, self.state == .authorizing else { return }
      switch access {
      case .authorized: await self.listen(recognizer, dictation.options, session: current)
      case .denied(let permission):
        self.end()
        self.state = .failed(permission.refusal(.dictation))
      case .unavailable(let reason):
        self.end()
        self.state = .failed(reason)
      }
    }
  }

  private func listen(
    _ recognizer: SpeechRecognizing, _ options: SpeechSessionOptions, session current: Int
  ) async {
    do {
      try recognizer.start(options) { [weak self] event in
        guard let self, current == self.session else { return }
        self.receive(event)
      }
    } catch {
      end()
      state = .failed(error.localizedDescription)
      return
    }
    askedForMicrophone = true
    // The mic shows that it listens once it does. One that did not open has said why (`receive`).
    guard await recognizer.opened(), current == session, state == .authorizing else { return }
    state = .recording("")
    if recognizer.streamsPartials { arm(Self.noSpeechTimeout) { $0.finish() } }
  }

  private func receive(_ event: SpeechEvent) {
    switch event {
    case .partial(let text):
      switch state {
      case .recording:
        state = .recording(text)
        arm(Self.silenceTimeout) { $0.finish() }
      case .finishing: state = .finishing(text)
      default: break
      }
    case .finishing:
      switch state {
      case .recording(let heard): state = .finishing(heard)
      case .authorizing: state = .finishing("")
      default: break
      }
    case .final(let text): deliver(text)
    case .failed(let message):
      let heard: String? =
        switch state {
        case .recording(let text), .finishing(let text): text
        default: nil
        }
      end()
      state = .failed(message)
      if let transcript = heard?.trimmingCharacters(in: .whitespacesAndNewlines),
        !transcript.isEmpty
      {
        onTranscript(transcript)
      }
    }
  }

  private func finish() {
    guard case .recording(let heard) = state else { return }
    state = .finishing(heard)
    let streamsPartials = recognizer?.streamsPartials ?? true
    recognizer?.finish()
    if streamsPartials, case .finishing = state {
      arm(Self.finishTimeout) { controller in
        if case .finishing(let heard) = controller.state { controller.deliver(heard) }
      }
    }
  }

  private func deliver(_ text: String) {
    guard isBusy else { return }
    end()
    state = .idle
    let transcript = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if !transcript.isEmpty { onTranscript(transcript) }
  }

  private func arm(_ delay: Duration, _ fire: @escaping @MainActor (DictationController) -> Void) {
    timer?.cancel()
    let current = session
    timer = schedule(delay) { [weak self] in
      guard let self, current == self.session else { return }
      fire(self)
    }
  }

  public static let taskScheduler: DictationScheduler = { delay, fire in
    TaskTimer(delay: delay, fire: fire)
  }
}

/// A timer the controller can cancel; tests fire it by hand.
@MainActor public protocol DictationTimer: AnyObject {
  func cancel()
}

public typealias DictationScheduler =
  @MainActor (Duration, @escaping @MainActor () -> Void) -> DictationTimer

private final class TaskTimer: DictationTimer {
  private let task: Task<Void, Never>

  init(delay: Duration, fire: @escaping @MainActor () -> Void) {
    task = Task { @MainActor in
      do { try await Task.sleep(for: delay) } catch { return }
      fire()
    }
  }

  func cancel() { task.cancel() }
}

/// Puts a dictated transcript into the composer text at the cursor, with one space between
/// it and the words around it.
public enum DictationInsertion {
  /// Returns the new text and the cursor offset (in characters) after the inserted words.
  /// `cursor` is a character offset; `nil` or out of range appends at the end.
  public static func insert(
    _ transcript: String, into text: String, at cursor: Int?
  ) -> (text: String, cursor: Int) {
    let offset = min(max(cursor ?? text.count, 0), text.count)
    let index = text.index(text.startIndex, offsetBy: offset)
    let before = text[..<index]
    let after = text[index...]
    let leading = before.last.map { $0.isWhitespace ? "" : " " } ?? ""
    let trailing = after.first.map { $0.isWhitespace || $0.isPunctuation ? "" : " " } ?? ""
    let inserted = leading + transcript + trailing
    return (String(before) + inserted + String(after), offset + leading.count + transcript.count)
  }
}
