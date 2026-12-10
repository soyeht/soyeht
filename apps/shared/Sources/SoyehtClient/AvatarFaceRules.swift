import Foundation
import SoyehtProtocol

/// What the face section of the avatar screen knows: the avatar, the engine's build of it, the face
/// models on the engine's computer and the image provider chosen (contract 19 sections 9 to 11).
struct AvatarFaceFacts {
  /// The face models of the engine's computer, as `avatar.models.status` says.
  struct Models: Equatable {
    var known = false
    var installed = false
    var installing = false
    /// The kind the last install failed with, or the reason a model cannot be installed here.
    var failure: String?
    var step: AvatarBuildStep?
    /// What the models not installed weigh together.
    var bytes: Int = 0
  }

  /// The provider the person chose, and whether the engine holds its key for the address.
  struct Provider: Equatable {
    var needsKey: Bool
    var keyForAddress: Bool
  }

  /// The avatar is saved in the library.
  var avatar = false
  /// What the engine says of the avatar's build; nil for an engine that does not build faces.
  var build: AvatarBuild?
  var step: AvatarBuildStep?
  var models = Models()
  /// Nil until a provider is chosen.
  var provider: Provider?
  /// A call of this screen is in flight.
  var busy = false
}

/// What the face section says and offers, from the facts: one line, at most one action, and how far
/// a job has gone. The rules are `contracts/vectors/avatar-face.json`, which the Windows and Linux
/// app passes too.
struct AvatarFaceState: Equatable {
  enum Action: String, Equatable {
    case none, installModels, makeFace, tryAgain
  }

  var caption: String
  var action = Action.none
  var button: String?
  var enabled = false
  var progress: AvatarBuildStep?

  static let chooseAPicture = "Add or choose a picture first."
  static let cannotBuild = "This engine cannot make a face yet."
  static let installingModels = "Installing the face models"
  static let modelsMissing = "The face models are not installed on the engine's computer."
  static let chooseAProvider = "Choose an image service."
  static let needsKey =
    "This image service needs your key. It is kept on the engine's computer, and only there."
  static let made = "The face is made."
  /// The words of the provider's rows (`labels` of the vector), which both clients draw.
  static let imageService = "Image service"
  static let keyStored = "Your key is stored on the engine's computer."
  static let keyAsked = "Your key"
  static let saveKey = "Save the key"
  static let removeKey = "Remove the key"
  static let advanced = "Advanced"
  static let address = "Address"
  static let model = "Model"
  static let installButton = "Install the face models"
  static let makeButton = "Make the face"
  static let makeAgainButton = "Make the face again"
  static let tryAgainButton = "Try again"
  /// The kind that says the engine's system has no runtime to make a face with.
  private static let unsupported = "unsupported"

  /// What a provider receives and its terms, which the screen names before the first use.
  static func disclosure(sends: [String], license: String, commercialUse: Bool?) -> String {
    var parts = [String]()
    if sends.isEmpty {
      parts.append("Nothing leaves your computers.")
    } else {
      let what = sends.contains("picture") ? "the picture and the instructions" : "the instructions"
      parts.append("This service receives \(what).")
    }
    parts.append("Terms: \(license).")
    if commercialUse == false { parts.append("Research use only.") }
    return parts.joined(separator: " ")
  }

  /// "about 29 MB", "less than 1 MB", and nothing for nothing: the download of the models.
  static func size(_ bytes: Int) -> String {
    guard bytes > 0 else { return "" }
    let megabytes = Int((Double(bytes) / 1_000_000).rounded())
    return megabytes < 1 ? "less than 1 MB" : "about \(megabytes) MB"
  }

  init(caption: String) { self.caption = caption }

  init(_ facts: AvatarFaceFacts) {
    self.init(caption: Self.chooseAPicture)
    guard facts.avatar else { return }
    guard let build = facts.build else {
      caption = Self.cannotBuild
      return
    }
    if build.state == "building" {
      caption = AvatarBuildText.caption(build: build, step: facts.step)
      progress = facts.step
      return
    }
    if facts.models.installing {
      let step = facts.models.step
      caption =
        step.map { "\(Self.installingModels) (\($0.done) of \($0.total))" }
        ?? Self.installingModels
      progress = step
      return
    }
    if facts.models.known, !facts.models.installed {
      offerModels(facts)
      return
    }
    let keyed = facts.provider.map { !$0.needsKey || $0.keyForAddress } ?? false
    if build.state == "ready" {
      caption = Self.made
      guard facts.provider != nil else { return }
      offer(.makeFace, Self.makeAgainButton, enabled: keyed && !facts.busy)
    } else if facts.provider == nil {
      caption = Self.chooseAProvider
    } else if !keyed {
      caption = Self.needsKey
      offer(.makeFace, Self.makeButton, enabled: false)
    } else if build.state == "none" {
      caption = AvatarBuildText.caption(build: build, step: nil)
      offer(.makeFace, Self.makeButton, enabled: !facts.busy)
    } else {
      caption = AvatarBuildText.caption(build: build, step: nil)
      offer(.tryAgain, Self.tryAgainButton, enabled: !facts.busy)
    }
  }

  private mutating func offerModels(_ facts: AvatarFaceFacts) {
    let failure = facts.models.failure
    if failure == Self.unsupported {
      caption = AvatarBuildText.failure(Self.unsupported)
      return
    }
    if let failure {
      caption = AvatarBuildText.failure(failure)
    } else {
      let size = Self.size(facts.models.bytes)
      caption = size.isEmpty ? Self.modelsMissing : "\(Self.modelsMissing) They are \(size)."
    }
    offer(.installModels, Self.installButton, enabled: !facts.busy)
  }

  private mutating func offer(_ action: Action, _ button: String, enabled: Bool) {
    self.action = action
    self.button = button
    self.enabled = enabled
  }
}
