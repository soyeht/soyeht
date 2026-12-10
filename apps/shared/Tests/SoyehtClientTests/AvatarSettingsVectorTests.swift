import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// `contracts/vectors/avatar-settings.json`: the words of the avatar screen and what a provider
/// shows before it is chosen, which the Windows and Linux app passes too.
private func blocker(named name: String) throws -> AvatarSettingsBlocker {
  switch name {
  case "noAvatar": .noAvatar
  case "noAgent": .noAgent
  case "agentNotReady": .agentNotReady
  case "nameBlank": .nameBlank
  case "nameTooLong": .nameTooLong
  case "personaTooLong": .personaTooLong
  case "hearingNotReady": .hearingNotReady
  case "voiceNotReady": .voiceNotReady
  default: throw ContractVectorError(description: "a blocker the contract does not have: \(name)")
  }
}

@Test func whatStopsSaveIsSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  for entry in ContractVector.cases(vector, "blockers") {
    let found = try blocker(named: try need(entry["blocker"].string, "blocker"))
    #expect(found.explanation == entry["text"].string, "\(entry["blocker"].string ?? "")")
  }
}

@Test func theSuggestedPersonaAndTheSampleLineAreSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  #expect(AvatarSettingsText.personaSuggestion == vector["persona"].string)
  for entry in ContractVector.cases(vector, "samples") {
    let name = try need(entry["name"].string, "name")
    #expect(AvatarSettingsText.sample(name: name) == entry["text"].string, "\(name)")
  }
}

@Test func whatACloudProviderReceivesIsSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  for entry in ContractVector.cases(vector, "disclosures") {
    let sends = Set(
      try ContractVector.strings(entry["sends"], "sends").compactMap(CloudPayload.init))
    let cloud = CloudProviderInfo(
      host: try need(entry["host"].string, "host"), sends: sends,
      sentUnencrypted: try need(entry["sentUnencrypted"].bool, "sentUnencrypted"))
    #expect(AvatarProviderRow.disclosure(of: cloud) == entry["text"].string)
  }
}

@Test func aRestrictedLicenseIsLabeledAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  for entry in ContractVector.cases(vector, "licenseLabels") {
    let licenses = try (entry["licenses"].array ?? []).map {
      (name: try need($0["name"].string, "name"), commercialUse: $0["commercialUse"].bool)
    }
    #expect(AvatarProviderRow.licenseLabel(licenses) == entry["label"].string)
  }
}

@Test func aProviderOfAnotherDeviceIsSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  let expected = vector["elsewhere"]
  let row = AvatarProviderRow.elsewhere(id: try need(expected["id"].string, "id"))
  #expect(row.name == expected["name"].string)
  #expect(row.summary == expected["summary"].string)
  #expect(row.unavailableReason == expected["reason"].string)
  #expect(!row.isUsable)
}

@Test func theVoiceTestRefusalIsSaidAsInTheSharedVector() throws {
  let vector = try ContractVector.load("avatar-settings")
  #expect(AvatarSettingsText.voiceTestNotReady == vector["voiceTestNotReady"].string)
}

/// The Windows and Linux app has no system locale to ask, so it shows each hearing language in its
/// own words from the table of the vector. Apple's own data says the same for the same tags.
@Test func theNamesOfTheHearingLanguagesAreThoseAppleGivesEachInItsOwnTag() throws {
  let vector = try ContractVector.load("avatar-settings")
  for entry in ContractVector.cases(vector, "languageNames") {
    let tag = try need(entry["tag"].string, "tag")
    let apple = Locale(identifier: tag).localizedString(forIdentifier: tag) ?? tag
    let capitalized = apple.prefix(1).uppercased() + apple.dropFirst()
    #expect(capitalized == entry["name"].string, "\(tag)")
  }
}
