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
  /// The download the provider needs before it can run, as its size ("about 333 MB"), or nil when
  /// it needs none or has it.
  public let installSize: String?
  /// What leaves the device when the provider is used, for a cloud provider.
  public let disclosure: String?
  /// A plain label when the provider's terms do not allow commercial use, else nil.
  public let licenseLabel: String?

  /// The provider can be chosen: it runs here and has what it needs.
  public var isUsable: Bool { unavailableReason == nil && installSize == nil }

  public init(
    id: String, name: String, summary: String, unavailableReason: String? = nil,
    installSize: String? = nil, disclosure: String? = nil, licenseLabel: String? = nil
  ) {
    self.id = id
    self.name = name
    self.summary = summary
    self.unavailableReason = unavailableReason
    self.installSize = installSize
    self.disclosure = disclosure
    self.licenseLabel = licenseLabel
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

  /// The voices of the catalogue. `models` holds the install state of each provider that has a
  /// model.
  @MainActor static func voices(
    _ registry: SpeechSynthesisRegistry, models: [String: DictationModelStore],
    platform: DictationPlatform
  ) -> [AvatarProviderRow] {
    registry.providers.map { provider in
      let reason = provider.unavailableReason(on: platform)
      let missing = reason == nil && models[provider.id]?.isInstalled == false
      var licenses: [(name: String, commercialUse: Bool?)] = [
        (provider.license.name, provider.license.commercialUse)
      ]
      if let model = provider.model { licenses.append((model.licenseName, model.commercialUse)) }
      return AvatarProviderRow(
        id: provider.id, name: provider.name, summary: provider.summary,
        unavailableReason: reason, installSize: missing ? provider.model?.sizeDescription : nil,
        disclosure: provider.cloud.map(disclosure(of:)), licenseLabel: licenseLabel(licenses))
    }
  }

  /// The engines of the dictation catalogue, which the avatar hears with too.
  @MainActor static func hearing(_ store: DictationEngineStore) -> [AvatarProviderRow] {
    store.choices.map { choice in
      let engine = choice.engine
      return AvatarProviderRow(
        id: engine.id, name: engine.name, summary: engine.summary,
        unavailableReason: choice.unavailableReason,
        installSize: choice.needsInstall ? engine.model?.sizeDescription : nil,
        disclosure: engine.cloud.map(disclosure(of:)),
        licenseLabel: engine.model.flatMap {
          licenseLabel([($0.licenseName, $0.commercialUse)])
        })
    }
  }
}
