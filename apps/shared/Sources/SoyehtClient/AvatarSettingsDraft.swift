import Foundation
import SoyehtProtocol

/// Why the avatar screen's Save button is off. One rule for the Mac and the phone.
public enum AvatarSettingsBlocker: Equatable, Sendable {
  case noAvatar
  case noAgent
  case agentNotReady
  case nameBlank
  case nameTooLong
  case personaTooLong
  case hearingNotReady
  case voiceNotReady

  public var explanation: String {
    switch self {
    case .noAvatar: "Choose an avatar, or upload a picture."
    case .noAgent: "Choose the agent the avatar thinks with."
    case .agentNotReady: "This agent is not ready. Choose another or check it again."
    case .nameBlank: "Give the avatar a name."
    case .nameTooLong: "A name takes at most \(ProtocolLimits.avatarNameChars) characters."
    case .personaTooLong:
      "The persona takes at most \(ProtocolLimits.avatarPersonaChars) characters."
    case .hearingNotReady: "The chosen hearing is not ready. Install it or choose another."
    case .voiceNotReady: "The chosen voice is not ready. Install it or choose another."
    }
  }
}

/// The words the screen offers.
public enum AvatarSettingsText {
  /// How an avatar speaks, which the engine does not add (ADR 0166 section 1): plain text the
  /// person can keep, change or clear. It asks for nothing a person would not ask of a speaker.
  public static let personaSuggestion =
    "Speak the way a person talks in a conversation: one to three short sentences, no Markdown "
    + "and no lists. When something is easier to see than to hear, open a pane in this project "
    + "to show it."

  /// Said instead of speaking when the voice test has no voice that is ready.
  public static let voiceTestNotReady = "Choose a voice that is ready first."

  /// Under each list of choices: the lists show what works now.
  public static let moreChoices =
    "Only what works on this device is listed. Install a model or add a cloud provider below for more."

  public static let modelsIntro =
    "Optional. Nothing is downloaded until you press Install. Without them the avatar hears with "
    + "Apple's speech, speaks with the device's voice and takes a pause for the end of your turn."

  public static let cloudIntro =
    "Your own account at a speech provider that follows the common audio endpoints. What is "
    + "heard or spoken is sent to its address."

  public static let addressStored =
    "The address is kept on this device as typed, with any query it has: put a secret in the key "
    + "field only."

  public static let keyStays =
    "The key is kept in this device's keychain. It is never sent to your Soyeht engine."

  /// A chosen provider whose model is not loaded.
  public static let modelNotReady = "Its model is not ready. Install it below, or choose another."

  /// Shown when another device updated the binding while this screen was open.
  public static let staleVersion =
    "This workspace's avatar was changed elsewhere; the new settings were loaded and your "
    + "changes were kept, so you can save again."

  /// What the test button says, in the avatar's own name when it has one.
  public static func sample(name: String) -> String {
    name.isEmpty
      ? "Hello. This is how I sound."
      : "Hello, I am \(name). This is how I sound."
  }
}

/// What the person has chosen on the avatar screen for one workspace, as plain strings: the empty
/// string is "not chosen", which the wire leaves out. It is what the screen compares with the
/// last saved state to know whether there is anything to save.
struct AvatarSettingsDraft: Equatable, Sendable {
  var avatarId = ""
  /// The name typed over the avatar's own, or nil while the person left it alone.
  var editedName: String?
  var harness = ""
  var model = ""
  var effort = ""
  var hearingProvider = ""
  /// A language of the hearing provider's list: `system`, `auto` or a BCP-47 tag.
  var hearingLanguage = DictationLanguage.system.id
  var voiceProvider = ""
  var voiceId = ""
  var persona = ""

  init() {}

  /// The draft that says what `binding` says.
  init(binding: AvatarBinding) {
    avatarId = binding.avatarId
    harness = binding.harness
    model = binding.model ?? ""
    effort = binding.effort ?? ""
    hearingProvider = binding.hearing?.providerId ?? ""
    hearingLanguage = binding.hearing?.language ?? DictationLanguage.system.id
    voiceProvider = binding.voice?.providerId ?? ""
    voiceId = binding.voice?.voiceId ?? ""
    persona = binding.persona
  }

  /// Choosing another harness drops the model and effort of the previous one.
  mutating func chooseHarness(_ id: String) {
    guard id != harness else { return }
    harness = id
    model = ""
    effort = ""
  }

  /// Keeps every field changed from `base`, and takes `remote` for every field left alone.
  /// Coupled fields stay together when their provider changed.
  func merged(base: Self, remote: Self) -> Self {
    var result = remote
    if avatarId != base.avatarId {
      result.avatarId = avatarId
      result.editedName = editedName
    } else if editedName != base.editedName, remote.avatarId == base.avatarId {
      result.editedName = editedName
    }
    if harness != base.harness {
      result.harness = harness
      result.model = model
      result.effort = effort
    } else if remote.harness == base.harness {
      if model != base.model { result.model = model }
      if effort != base.effort { result.effort = effort }
    }
    if hearingProvider != base.hearingProvider {
      result.hearingProvider = hearingProvider
      result.hearingLanguage = hearingLanguage
    } else if hearingLanguage != base.hearingLanguage,
      remote.hearingProvider == base.hearingProvider
    {
      result.hearingLanguage = hearingLanguage
    }
    if voiceProvider != base.voiceProvider {
      result.voiceProvider = voiceProvider
      result.voiceId = voiceId
    } else if voiceId != base.voiceId, remote.voiceProvider == base.voiceProvider {
      result.voiceId = voiceId
    }
    if persona != base.persona { result.persona = persona }
    return result
  }

  /// The call `avatar.assign` takes for `workspaceId`, with `languageTag` as the hearing language
  /// the chosen engine gives for the draft's selection.
  func assignment(workspaceId: String, languageTag: String?) -> AvatarAssignment {
    AvatarAssignment(
      workspaceId: workspaceId, avatarId: avatarId, harness: harness,
      model: model.isEmpty ? nil : model, effort: effort.isEmpty ? nil : effort,
      hearing: hearingProvider.isEmpty
        ? nil : AvatarHearing(providerId: hearingProvider, language: languageTag),
      voice: voiceProvider.isEmpty || voiceId.isEmpty
        ? nil : AvatarVoice(providerId: voiceProvider, voiceId: voiceId),
      persona: persona)
  }
}
