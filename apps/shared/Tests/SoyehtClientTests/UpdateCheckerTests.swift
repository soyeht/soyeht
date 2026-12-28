import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let offer = UpdateOffer(
  version: "0.2.0", required: false,
  notesURL: "https://github.com/soyeht/soyeht/releases/tag/v0.2.0",
  package: UpdatePackage(
    url: "https://github.com/soyeht/soyeht/releases/download/v0.2.0/soyeht.dmg",
    sha256: String(repeating: "a", count: 64), size: 1))

/// The cases of `contracts/vectors/update-status.json`, which the desktop client passes as well.
@Test func everySharedCaseSaysTheSameSentences() throws {
  let cases = ContractVector.cases(try ContractVector.load("update-status"), "cases")
  #expect(cases.count >= 8)
  for item in cases {
    let name = item["name"].string ?? ""
    let status = item["status"]
    let state: UpdateStatus
    switch status["kind"].string {
    case "unknown": state = .unknown
    case "checking": state = .checking
    case "upToDate": state = .upToDate
    case "available":
      state = .available(
        UpdateOffer(
          version: status["version"].string ?? "", required: status["required"].bool ?? false,
          notesURL: "", package: offer.package))
    default:
      state = .failed(try #require(UpdateFailure(rawValue: status["failure"].string ?? "")))
    }
    let made = UpdatePresentation.make(
      enabled: item["enabled"].bool ?? false, status: state, running: item["running"].string ?? "")
    let expected = item["expected"]
    #expect(made.headline == expected["headline"].string, "\(name)")
    #expect(made.warning == expected["warning"].string, "\(name)")
    #expect(made.download == expected["download"].string, "\(name)")
    #expect(made.badge == expected["badge"].bool, "\(name)")
  }
}

@MainActor private func checker(
  keys: [UpdatePublicKey] = [UpdatePublicKey(id: "k", key: "")],
  preferences: MemoryPreferenceStore = MemoryPreferenceStore(),
  fetch: @escaping UpdateFetch
) -> UpdateChecker {
  UpdateChecker(
    build: updateTestBuild("0.1.0"), keys: keys, preferences: preferences, fetch: fetch,
    interval: .seconds(86400))
}

@Test @MainActor func aBuildWithNoKeyAsksNobody() async {
  let asked = AskedCounter()
  let updates = checker(keys: []) { _ in
    await asked.add()
    return .failure(.unreachable)
  }
  await updates.checkNow()
  #expect(updates.status == .failed(.notConfigured))
  #expect(await asked.count == 0)
}

@Test @MainActor func aFetchThatFailsIsAFailureAndTextThatIsNoManifestIsRefused() async {
  let unreachable = checker { _ in .failure(.unreachable) }
  await unreachable.checkNow()
  #expect(unreachable.status == .failed(.unreachable))
  #expect(unreachable.offer == nil)
  let portal = checker { _ in .success("<html>captive portal</html>") }
  await portal.checkNow()
  #expect(portal.status == .failed(.badEnvelope))
}

@Test @MainActor func theAddressAskedIsTheContractsAndTheCheckIsOnUntilTurnedOff() async throws {
  let store = MemoryPreferenceStore()
  let asked = AskedCounter()
  let updates = checker(preferences: store) { address in
    await asked.add(address.absoluteString)
    return .failure(.unreachable)
  }
  #expect(updates.enabled)
  await updates.checkNow()
  #expect(await asked.addresses == [UpdatePolicy.manifestURL])
  updates.setEnabled(false)
  #expect(store.values[UpdateChecker.enabledKey] == false)
  await updates.checkNow()
  #expect(await asked.count == 1)
  #expect(updates.status == .unknown)
  #expect(updates.presentation.headline == UpdateText.off)
  #expect(!updates.presentation.badge)
}

@Test @MainActor func theChoiceOfTheLastLaunchIsKept() {
  let store = MemoryPreferenceStore()
  store.set(false, forKey: UpdateChecker.enabledKey)
  #expect(!checker(preferences: store) { _ in .failure(.unreachable) }.enabled)
}

@Test @MainActor func turningTheCheckOffAndOnWhileOneRunsKeepsItOneCheck() async {
  let gate = HeldGate()
  let asked = AskedCounter()
  let updates = checker { _ in
    await asked.add()
    await gate.wait()
    return .failure(.unreachable)
  }
  let first = Task { await updates.checkNow() }
  while await asked.count == 0 { await Task.yield() }
  updates.setEnabled(false)
  updates.setEnabled(true)
  for _ in 0..<20 { await Task.yield() }
  #expect(updates.status == .checking)
  await gate.open()
  await first.value
  for _ in 0..<20 { await Task.yield() }
  #expect(await asked.count == 1)
  #expect(updates.status == .failed(.unreachable))
}

@Test @MainActor func aBuildWithNoComparableVersionEndsAsUnknownBuild() async {
  let updates = UpdateChecker(
    build: nil, keys: [UpdatePublicKey(id: "k", key: "")], preferences: MemoryPreferenceStore(),
    fetch: { _ in .failure(.unreachable) }, interval: .seconds(86400))
  await updates.checkNow()
  #expect(updates.status == .failed(.unknownBuild))
}

@Test @MainActor func theHighestSequenceReadIsKeptAndAnOlderManifestIsRefused() async throws {
  let sample = try firstUpdateCase()
  let store = MemoryPreferenceStore()
  func updates(now: @escaping @Sendable () -> Date = { sample.at }) -> UpdateChecker {
    UpdateChecker(
      build: updateTestBuild("0.1.0"), keys: [sample.key], preferences: store,
      fetch: { _ in .success(sample.text) }, interval: .seconds(86400), now: now)
  }
  let first = updates()
  await first.checkNow()
  #expect(first.offer?.version == "0.2.0")
  #expect(store.integers[UpdateChecker.sequenceKey] == sample.sequence)
  store.integers[UpdateChecker.sequenceKey] = sample.sequence + 1
  let later = updates()
  await later.checkNow()
  #expect(later.status == .failed(.staleManifest))
  #expect(later.offer == nil)
  #expect(store.integers[UpdateChecker.sequenceKey] == sample.sequence + 1)
}

@Test @MainActor func aManifestPastItsExpiryIsRefusedWhateverItOffers() async throws {
  let sample = try firstUpdateCase()
  let updates = UpdateChecker(
    build: updateTestBuild("0.1.0"), keys: [sample.key],
    preferences: MemoryPreferenceStore(), fetch: { _ in .success(sample.text) },
    interval: .seconds(86400))  // the real clock: the vector was signed in 1970
  await updates.checkNow()
  #expect(updates.status == .failed(.expired))
  #expect(updates.offer == nil)
}

private func firstUpdateCase() throws -> (
  text: String, key: UpdatePublicKey, sequence: Int, at: Date
) {
  let vector = try ContractVector.load("update")
  let item = try #require(vector["cases"].array?.first)
  let text = item["manifest"].string ?? ""
  let sequence = try #require(item["expected"]["sequence"].int)
  let at = Date(timeIntervalSince1970: TimeInterval(try #require(item["now"].int)))
  return (text, updateTestKey(vector, "first"), sequence, at)
}

@Test @MainActor func aFailedCheckLeavesAnAvailableOfferUntilReplacedOrTurnedOff() async throws {
  let sample = try firstUpdateCase()
  let asked = AskedCounter()
  let gate = HeldGate()
  let updates = UpdateChecker(
    build: updateTestBuild("0.1.0"), keys: [sample.key], preferences: MemoryPreferenceStore(),
    fetch: { _ in
      await asked.add()
      if await asked.count == 1 { return .success(sample.text) }
      await gate.wait()
      return .failure(.unreachable)
    }, interval: .seconds(86400), now: { sample.at })
  await updates.checkNow()
  #expect(updates.offer?.version == "0.2.0")
  let second = Task { await updates.checkNow() }
  while await asked.count < 2 { await Task.yield() }
  #expect(updates.offer?.version == "0.2.0")
  await gate.open()
  await second.value
  #expect(updates.offer?.version == "0.2.0")
  updates.setEnabled(false)
  #expect(updates.status == .unknown && updates.offer == nil)
}

@Test @MainActor func aFailedCheckRetriesSoonerEvenWhileKeepingAnOffer() async throws {
  let sample = try firstUpdateCase()
  let asked = AskedCounter()
  let updates = UpdateChecker(
    build: updateTestBuild("0.1.0"), keys: [sample.key], preferences: MemoryPreferenceStore(),
    fetch: { _ in
      await asked.add()
      return await asked.count == 2 ? .failure(.unreachable) : .success(sample.text)
    }, interval: .seconds(3600), retry: .milliseconds(10), now: { sample.at })
  await updates.checkNow()
  #expect(updates.offer?.version == "0.2.0")
  updates.start()
  let deadline = ContinuousClock.now + .seconds(30)
  while await asked.count < 3 && ContinuousClock.now < deadline {
    try await Task.sleep(for: .milliseconds(5))
  }
  #expect(await asked.count >= 3)
  #expect(updates.offer?.version == "0.2.0")
}

private actor AskedCounter {
  private(set) var addresses: [String] = []
  var count: Int { addresses.count }
  func add(_ address: String = "") { addresses.append(address) }
}
