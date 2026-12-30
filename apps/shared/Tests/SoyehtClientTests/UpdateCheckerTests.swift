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

/// A checker whose every check finds the first release, but for the ones `fails` names by number.
@MainActor private func offeringChecker(
  asked: AskedCounter, fails: @escaping @Sendable (Int) -> Bool, interval: Duration,
  retry: Duration,
  sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
) throws -> UpdateChecker {
  let sample = try firstUpdateCase()
  return UpdateChecker(
    build: updateTestBuild("0.1.0"), keys: [sample.key], preferences: MemoryPreferenceStore(),
    fetch: { _ in
      await asked.add()
      return fails(await asked.count) ? .failure(.unreachable) : .success(sample.text)
    }, interval: interval, retry: retry, now: { sample.at }, sleep: sleep)
}

@Test @MainActor func aFailedCheckRetriesSoonerEvenWhileKeepingAnOffer() async throws {
  let asked = AskedCounter()
  let updates = try offeringChecker(
    asked: asked, fails: { $0 == 2 }, interval: .seconds(3600), retry: .milliseconds(10))
  await updates.checkNow()
  #expect(updates.offer?.version == "0.2.0")
  updates.start()
  while await asked.count < 3 { try await Task.sleep(for: .milliseconds(5)) }
  #expect(updates.offer?.version == "0.2.0")
}

@Test @MainActor func aFailedManualOrReenabledCheckRestartsTheLoopWithRetryDelay() async throws {
  let asked = AskedCounter()
  let sleeper = FakeSleeper()
  let updates = try offeringChecker(
    asked: asked, fails: { $0 > 1 }, interval: .seconds(86400), retry: .seconds(3600),
    sleep: { try await sleeper.sleep($0) })
  updates.start()
  while await sleeper.delays.count < 1 { await Task.yield() }
  #expect(await sleeper.delays == [.seconds(86400)])
  await updates.checkNow()
  while await sleeper.delays.count < 2 { await Task.yield() }
  #expect(await sleeper.delays == [.seconds(86400), .seconds(3600)])
  updates.setEnabled(false)
  await updates.checkNow()
  for _ in 0..<20 { await Task.yield() }
  #expect(await asked.count == 2)
  #expect(await sleeper.delays.count == 2)
  updates.setEnabled(true)
  while await sleeper.delays.count < 3 { await Task.yield() }
  #expect(await sleeper.delays == [.seconds(86400), .seconds(3600), .seconds(3600)])
}

private actor AskedCounter {
  private(set) var addresses: [String] = []
  var count: Int { addresses.count }
  func add(_ address: String = "") { addresses.append(address) }
}

private actor FakeSleeper {
  private(set) var delays: [Duration] = []
  private var waiting: [UUID: CheckedContinuation<Void, any Error>] = [:]

  func sleep(_ delay: Duration) async throws {
    let id = UUID()
    delays.append(delay)
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation {
        (continuation: CheckedContinuation<Void, any Error>) in
        if Task.isCancelled {
          continuation.resume(throwing: CancellationError())
        } else {
          waiting[id] = continuation
        }
      }
    } onCancel: {
      Task { await self.cancel(id) }
    }
  }

  private func cancel(_ id: UUID) {
    waiting.removeValue(forKey: id)?.resume(throwing: CancellationError())
  }
}
