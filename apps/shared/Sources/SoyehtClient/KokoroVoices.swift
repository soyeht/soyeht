import Foundation
import SoyehtProtocol

/// The English voices of Kokoro and the pace of its text, as every client names them: the Apple
/// bundle (`KokoroEngine`, in `apps/dictation`) and the Windows and Linux app's ONNX model offer these
/// 28 voices, in this order, and `contracts/vectors/voice-providers.json` holds the list both pass.
public enum KokoroVoices {
  /// The silence between two pieces of one text, in seconds.
  public static let pieceGapSeconds = ClientPolicy.voiceKokoroGapSeconds

  /// `a` is American and `b` British, `f` female and `m` male.
  private static let ids = [
    "af_heart", "af_alloy", "af_aoede", "af_bella", "af_jessica", "af_kore", "af_nicole",
    "af_nova", "af_river", "af_sarah", "af_sky", "am_adam", "am_echo", "am_eric", "am_fenrir",
    "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa", "bf_alice", "bf_emma",
    "bf_isabella", "bf_lily", "bm_daniel", "bm_fable", "bm_george", "bm_lewis",
  ]

  public static let all: [SpeechVoice] = ids.map { id in
    SpeechVoice(id: id, name: displayName(id), language: id.hasPrefix("b") ? "en-GB" : "en-US")
  }

  /// `af_heart` is "Heart", `bm_george` is "George".
  private static func displayName(_ id: String) -> String {
    id.split(separator: "_").last.map { $0.prefix(1).uppercased() + $0.dropFirst() } ?? id
  }
}
