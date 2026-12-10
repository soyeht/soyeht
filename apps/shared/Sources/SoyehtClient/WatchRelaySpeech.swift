import Foundation
import SoyehtProtocol
import SoyehtVoice
import SoyehtWatchRelay

/// Renders the sentences of a watch's queue and sends them, as many as the watch has room for
/// (contract 21 section 7).
extension WatchRelay {
  func pump(_ session: String) {
    guard peers[session]?.speech.pumping == false else { return }
    peers[session]?.speech.pumping = true
    Task { await run(session) }
  }

  private func run(_ session: String) async {
    while let (n, sentence) = peers[session]?.speech.reserve() {
      // A watch that cannot be reached is not rendered for: a voice costs, and nothing would hear it.
      guard transport.isReachable else {
        peers[session]?.speech.abandon(n)
        continue
      }
      var audio: SynthesizedSpeech?
      do {
        audio = try await speech.speak(sentence.text, workspaceId: sentence.workspaceId)
      } catch {
        // The sentence goes as text, with no sound.
        WatchLog.failure("watch_speech_failed", error)
      }
      // The person may have stopped the avatar, or the watch gone, while it was rendered.
      guard peers[session]?.speech.isLive(n) == true else { continue }
      let file = audio.flatMap(WatchSpeechAudio.file(for:))
        .flatMap { $0.count <= ClientPolicy.watchSpeechBytes ? $0 : nil }
      let announced = file.map { file in
        WatchSpeech(
          codec: WatchCodec.wav, sampleRate: ClientPolicy.watchSpeechSampleRate, bytes: file.count,
          chunks: WatchSpeechChunks.count(for: file.count),
          timings: audio.flatMap(WatchSpeechAudio.timings(of:)))
      }
      let sent = await send(
        .sentence(
          WatchSentence(
            workspaceId: sentence.workspaceId, replyId: sentence.replyId, n: n,
            text: sentence.text, speech: announced)), to: session)
      guard sent else {
        // A watch that cannot be reached is owed nothing: the sentence is let go, and so is what
        // waits behind it, so the flow does not stall for good.
        peers[session]?.speech.abandon(n)
        continue
      }
      guard let file else { continue }
      for (index, part) in WatchSpeechChunks.split(file).enumerated() {
        guard peers[session]?.speech.isLive(n) == true else { break }
        let delivered = await send(
          .speechChunk(WatchSpeechChunk(n: n, index: index, bytes: part)), to: session)
        if !delivered {
          peers[session]?.speech.abandon(n)
          break
        }
      }
    }
    peers[session]?.speech.pumping = false
  }
}

/// The voice of the avatar of a workspace, from the voice providers the phone has.
@MainActor final class KitWatchSpeech: WatchSpeechSource {
  weak var client: EngineClient?

  func speak(_ sentence: String, workspaceId: String) async throws -> SynthesizedSpeech {
    let binding = client?.avatars.binding(for: workspaceId)
    let voice = binding?.voice ?? binding.flatMap { client?.avatars.avatar($0.avatarId)?.voice }
    let (provider, options) = AvatarVoiceKit.installed.speech(binding: binding, voice: voice)
    return try await provider.synthesize(sentence, options: options)
  }
}
