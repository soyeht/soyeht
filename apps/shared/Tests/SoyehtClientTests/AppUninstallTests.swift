#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import os
  import Testing

  @testable import SoyehtClient

  /// Stands in for the bundled command line: it records what was asked and runs nothing.
  private final class ScriptedUninstall: ServiceCommandRunning, Sendable {
    private let calls = OSAllocatedUnfairLock<[[String]]>(initialState: [])
    private let failure: OSAllocatedUnfairLock<ServiceCommandError?>

    init(failing: ServiceCommandError? = nil) {
      failure = OSAllocatedUnfairLock(initialState: failing)
    }

    var asked: [[String]] { calls.withLock { $0 } }

    func succeedFromNowOn() { failure.withLock { $0 = nil } }

    func run(_ executable: URL, arguments: [String]) async throws -> Data {
      calls.withLock { $0.append(arguments) }
      if let error = failure.withLock({ $0 }) { throw error }
      return Data()
    }
  }

  private let data = URL(fileURLWithPath: "/Users/person/Library/Application Support/Soyeht.next")

  private final class Quits: @unchecked Sendable {
    var count = 0
  }

  @MainActor private func flow(_ runner: ScriptedUninstall?, _ quits: Quits) -> AppUninstall {
    AppUninstall(
      command: runner.map {
        BundledEngineService(
          command: URL(fileURLWithPath: "/Applications/Soyeht Next.app/Contents/MacOS/soyeht"),
          profile: .prod, dataDirectory: data, runner: $0)
      },
      window: 4321, quit: { quits.count += 1 })
  }

  private func arguments(_ extra: [String]) -> [String] {
    ["--profile", "prod", "--data-dir", data.path, "uninstall"] + extra
      + ["--remove-app", "--detach", "--after", "4321"]
  }

  @MainActor @Test func keepingTheDataAsksForNoDeletionAndQuitsTheApp() async {
    let (runner, quits) = (ScriptedUninstall(), Quits())
    let uninstall = flow(runner, quits)
    uninstall.ask()
    #expect(uninstall.isPresented)
    #expect(uninstall.message == nil)

    await uninstall.uninstall(deletingData: false)

    #expect(runner.asked == [arguments([])])
    #expect(quits.count == 1)
    #expect(uninstall.message == ClientPolicy.uninstallWorking)
    uninstall.cancel()
    #expect(uninstall.isPresented, "an uninstall under way is not closed")
  }

  @MainActor @Test func deletingTheDataIsSaidToTheCommandLineWithItsYes() async {
    let (runner, quits) = (ScriptedUninstall(), Quits())
    let uninstall = flow(runner, quits)
    uninstall.ask()
    await uninstall.uninstall(deletingData: true)
    #expect(runner.asked == [arguments(["--delete-data", "--yes"])])
  }

  @MainActor @Test func aRefusalKeepsTheAppOpenAndCanBeTriedAgain() async {
    let (runner, quits) = (ScriptedUninstall(failing: .failed(status: 1, detail: "no")), Quits())
    let uninstall = flow(runner, quits)
    uninstall.ask()

    await uninstall.uninstall(deletingData: false)
    #expect(quits.count == 0)
    #expect(uninstall.message == ClientPolicy.uninstallNotStarted)

    runner.succeedFromNowOn()
    await uninstall.uninstall(deletingData: false)
    #expect(quits.count == 1)
  }

  @MainActor @Test func nothingRunsWithoutAQuestionOrAfterItWasClosed() async {
    let (runner, quits) = (ScriptedUninstall(), Quits())
    let uninstall = flow(runner, quits)
    await uninstall.uninstall(deletingData: true)
    uninstall.ask()
    uninstall.cancel()
    await uninstall.uninstall(deletingData: true)
    #expect(runner.asked.isEmpty)
    #expect(!uninstall.isPresented)
  }

  @MainActor @Test func aCopyWithNoCommandLineOffersNothing() {
    let uninstall = flow(nil, Quits())
    #expect(!uninstall.isAvailable)
    uninstall.ask()
    #expect(!uninstall.isPresented)
  }
#endif
