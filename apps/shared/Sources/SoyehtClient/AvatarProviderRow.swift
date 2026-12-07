import Foundation
import SoyehtVoice

/// One choice of the avatar screen's hearing list or voice list: a provider of the catalogue, and
/// what the person must know before choosing it (ADR 0166 section 8). The rows are generated from
/// the catalogues; nothing here knows a provider by name.
public struct AvatarProviderRow: Identifiable, Equatable, Sendable {
  public let id: String
  public let name: String
  public let summary: String
  /// Why this device cannot use the provider now (a chip, an operating system, a missing key).
  public let unavailableReason: String?
  /// What leaves the device when the provider is used, for a cloud provider.
  public let disclosure: String?
  /// A plain label when the provider's terms do not allow commercial use, else nil.
  public let licenseLabel: String?

  /// The provider has a model that is not ready: not installed, being installed or loaded, or
  /// failed to load.
  public let needsModel: Bool

  /// The provider can be chosen: it runs here and has what it needs, its model loaded.
  public var isUsable: Bool { unavailableReason == nil && !needsModel }

  public init(
    id: String, name: String, summary: String, unavailableReason: String? = nil,
    needsModel: Bool = false, disclosure: String? = nil, licenseLabel: String? = nil
  ) {
    self.needsModel = needsModel
    self.id = id
    self.name = name
    self.summary = summary
    self.unavailableReason = unavailableReason
    self.disclosure = disclosure
    self.licenseLabel = licenseLabel
  }

  /// The provider a workspace names that this device does not have: a cloud provider set up on
  /// another device, or removed here. It is shown as chosen, and it blocks nothing: the binding
  /// keeps naming it until the person chooses another one here.
  static func elsewhere(id: String) -> AvatarProviderRow {
    AvatarProviderRow(
      id: id, name: "Set up on another device",
      summary:
        "This workspace uses a provider that this device does not have. It keeps working where it "
        + "was set up. Choose another here to change it.",
      unavailableReason: "Not set up on this device.")
  }

  /// What a cloud provider receives, in one sentence the screen shows before the first use.
  static func disclosure(of cloud: CloudProviderInfo) -> String {
    let parts = CloudPayload.allCases.filter(cloud.sends.contains).map { payload in
      switch payload {
      case .audio: "your voice"
      case .vocabulary: "your vocabulary"
      case .text: "the words it speaks or hears"
      }
    }
    let what = parts.joined(separator: ", ")
    let route = cloud.sentUnencrypted ? " It is sent over plain HTTP: others can read it." : ""
    return "Sends \(what) to \(cloud.host).\(route)"
  }

  /// "Research use only" when the terms do not allow commercial use, the label ADR 0166 section 8
  /// asks for before the first use. Terms that are not known say nothing.
  static func licenseLabel(_ licenses: [(name: String, commercialUse: Bool?)]) -> String? {
    licenses.first { $0.commercialUse == false }.map { "Research use only (\($0.name))" }
  }

  /// The voices of the catalogue and the person's own cloud ones, each with the install state of
  /// its model.
  @MainActor static func voices(_ kit: AvatarVoiceKit, platform: DictationPlatform)
    -> [AvatarProviderRow]
  {
    kit.speechProviders.map { provider in
      var licenses: [(name: String, commercialUse: Bool?)] = [
        (provider.license.name, provider.license.commercialUse)
      ]
      if let model = provider.model { licenses.append((model.licenseName, model.commercialUse)) }
      return AvatarProviderRow(
        id: provider.id, name: provider.name, summary: provider.summary,
        unavailableReason: provider.unavailableReason(on: platform),
        needsModel: provider.model != nil && kit.models.store(.voice, provider.id)?.isReady != true,
        disclosure: provider.cloud.map(disclosure(of:)), licenseLabel: licenseLabel(licenses))
    }
  }

  /// The engines of the dictation catalogue, which the avatar hears with too, and the person's
  /// own cloud ones.
  @MainActor static func hearing(_ kit: AvatarVoiceKit, platform: DictationPlatform)
    -> [AvatarProviderRow]
  {
    kit.hearingEngines.map { engine in
      AvatarProviderRow(
        id: engine.id, name: engine.name, summary: engine.summary,
        unavailableReason: engine.unavailableReason(on: platform),
        needsModel: engine.model != nil && kit.recognizers.model(for: engine)?.isReady != true,
        disclosure: engine.cloud.map(disclosure(of:)),
        licenseLabel: engine.model.flatMap {
          licenseLabel([($0.licenseName, $0.commercialUse)])
        })
    }
  }
}
