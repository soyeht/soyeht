import Foundation
import SoyehtProtocol

/// The last `avatar.build.progress` heard for an avatar: what the job is doing, and how far.
struct AvatarBuildStep: Equatable, Sendable {
  let stage: String
  let done: Int
  let total: Int
}

/// What a client says of the face of an avatar while it is made and when it was not (contract 19
/// sections 7 and 10): the sentence of each failure kind, how a step of the build reads, and the
/// line an avatar pane shows in place of a face. The words are
/// `contracts/vectors/avatar-build.json`, which the Windows and Linux app passes too.
enum AvatarBuildText {
  /// The line of a pane whose engine does not build faces, or knows nothing of this avatar.
  static let noPicture = "This avatar has no picture on this device yet"
  static let noFace = "This avatar has no face yet."
  static let making = "Making the face"
  static let onItsWay = "The face is on its way to this device."
  static let fetchFailed = "The face could not be brought to this device."
  /// The kind that any failure kind this client does not know is.
  private static let genericKind = "build_failed"

  /// What each stage of the job is called: `generate` is the frames being made (section 10), the
  /// rest are the build's own (section 7).
  static let stages: [(stage: String, label: String)] = [
    ("generate", "Making the pictures"), ("source", "Reading the picture"),
    ("frame", "Reading the pictures"), ("landmarks", "Finding the face"),
    ("mesh", "Shaping the mouth"), ("package", "Putting the face together"),
  ]

  /// The sentence of each failure kind, in the order of the contract.
  static let failures: [(kind: String, sentence: String)] = [
    ("missing_frame", "One of the face's pictures is missing. Make the face again."),
    ("frame_size", "A picture of the face is not the size of the original. Make the face again."),
    (
      "no_face",
      "No face was found in the picture. Choose a picture with one face that looks at the camera."
    ),
    ("face_too_small", "The face in the picture is too small. Choose a closer picture."),
    (
      "face_too_large",
      "The face fills too much of the picture. Choose a picture with more room around it."
    ),
    ("lips_outside", "The mouth opens wider than the face can show. Make the face again."),
    (
      "face_near_edge",
      "The face is too close to the edge of the picture. Choose a picture with more room around it."
    ),
    ("out_not_empty", "The place for the face was not empty. Try again."),
    ("model_missing", "The face models are not installed. Install them, then try again."),
    (
      "model_checksum",
      "A face model on the engine's computer is not the one expected. Install the face models again."
    ),
    (
      "model_download",
      "The face models could not be downloaded. Check the connection and try again."
    ),
    ("package", "The face that was made did not check out. Try again."),
    ("picture", "This picture cannot be used. Choose another."),
    ("runtime", "The face models could not start on the engine's computer."),
    ("unsupported", "Making a face is not available on the engine's system yet."),
    (
      "io",
      "The face could not be saved on the engine's computer. Check the free space and try again."
    ),
    ("build_program_missing", "The program that makes the face is not installed with the engine."),
    ("build_failed", "The face could not be made. Try again."),
    ("timed_out", "Making the face took too long. Try again."),
    ("interrupted", "The engine stopped while the face was being made. Try again."),
    ("provider_unknown", "That image service is not one of the engine's. Choose another."),
    (
      "provider_settings",
      "The image service's address or model is not usable. Check it and try again."
    ),
    (
      "provider_key",
      "The image service needs a key that is not stored on the engine's computer, or it refused the key."
    ),
    (
      "provider_unreachable",
      "The image service could not be reached. Check that it is running and try again."
    ),
    ("provider_failed", "The image service did not make the pictures. Try again."),
    (
      "picture_size",
      "The image service needs a picture whose sides are a multiple of 16 pixels. Choose another picture."
    ),
  ]

  static func failure(_ kind: String) -> String {
    let named = { (wanted: String) in failures.first { $0.kind == wanted }?.sentence }
    return named(kind) ?? named(genericKind) ?? making
  }

  /// "Reading the pictures (4 of 28)"; a stage this client does not know is "Making the face", and
  /// a step with no total says no count.
  static func progress(_ step: AvatarBuildStep) -> String {
    let label = label(of: step.stage)
    return step.total == 0 ? label : "\(label) (\(step.done) of \(step.total))"
  }

  /// The stage `remake:<frame>` is a picture the build refused being made again (section 10).
  private static let remakePrefix = "remake:"

  private static func label(of stage: String) -> String {
    if stage.hasPrefix(remakePrefix), stage.count > remakePrefix.count {
      return "Making picture \(stage.dropFirst(remakePrefix.count)) again"
    }
    return stages.first { $0.stage == stage }?.label ?? making
  }

  /// What a pane says in place of a face the device does not have, from what the engine says of the
  /// avatar's build (nil for an engine that does not build) and the last step it reported.
  static func caption(build: AvatarBuild?, step: AvatarBuildStep?) -> String {
    guard let build else { return noPicture }
    switch build.state {
    case "none": return noFace
    case "building": return step.map(progress) ?? making
    case "ready": return onItsWay
    // `failed`, and any state this client does not know: an open string reads as a failure.
    default: return failure(build.failure ?? genericKind)
    }
  }
}
