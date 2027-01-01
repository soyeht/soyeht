#if os(macOS)
  import AppKit
  import Foundation
  import SoyehtProtocol
  import SoyehtTheme
  import SwiftUI
  import Testing
  import os

  @testable import SoyehtClient

  /// Stands in for the bundled command line: it records what was asked and runs nothing.
  private final class ScriptedUninstall: ServiceCommandRunning, Sendable {
    private let calls = OSAllocatedUnfairLock<[[String]]>(initialState: [])
    private let failure: OSAllocatedUnfairLock<ServiceCommandError?>
    private let report: Data

    init(failing: ServiceCommandError? = nil, report: String = #"{"projects":null}"#) {
      failure = OSAllocatedUnfairLock(initialState: failing)
      self.report = Data(report.utf8)
    }

    var asked: [[String]] { calls.withLock { $0 } }

    func succeedFromNowOn() { failure.withLock { $0 = nil } }

    func run(_ executable: URL, arguments: [String]) async throws -> Data {
      calls.withLock { $0.append(arguments) }
      if let error = failure.withLock({ $0 }) { throw error }
      return arguments.contains("--list-projects") ? report : Data()
    }
  }

  private let data = URL(fileURLWithPath: "/Users/person/Library/Application Support/Soyeht.next")

  private final class Quits: @unchecked Sendable {
    var count = 0
  }

  @MainActor private func flow(
    _ runner: ScriptedUninstall?, _ quits: Quits,
    otherCopy: @escaping @MainActor () -> Int32? = { nil }, rule: QuitRule? = nil
  ) -> AppUninstall {
    AppUninstall(
      command: runner.map {
        BundledEngineService(
          command: URL(fileURLWithPath: "/Applications/Soyeht Next.app/Contents/MacOS/soyeht"),
          profile: .prod, dataDirectory: data, runner: $0)
      },
      window: 4321, quit: { quits.count += 1 }, otherCopy: otherCopy, rule: rule)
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

  @MainActor private final class Answers {
    var next = QuestionPresentation.Answer.dismiss
    var asked = 0
    var replies: [Bool] = []
  }

  @MainActor @Test func typedTextIsAskedAboutBeforeTheCommandWhichCannotBeCalledOff() async throws {
    let engine = try await FakeFileEngine.typedOffline()
    let (runner, quits, answers) = (
      ScriptedUninstall(failing: .failed(status: 1, detail: "no")),
      Quits(), Answers()
    )
    let rule = QuitRule(
      clients: { [engine.client] }, bound: .milliseconds(20),
      ask: { _ in
        answers.asked += 1
        return answers.next
      })
    let uninstall = flow(runner, quits, rule: rule)
    uninstall.ask()

    await uninstall.uninstall(deletingData: true)
    #expect(runner.asked.isEmpty && quits.count == 0, "kept: nothing is started")
    #expect(uninstall.message == nil)
    uninstall.cancel()
    #expect(!uninstall.isPresented)

    // The command refuses after a yes: a later quit asks again.
    answers.next = .confirm
    uninstall.ask()
    await uninstall.uninstall(deletingData: false)
    #expect(uninstall.message == ClientPolicy.uninstallNotStarted)
    #expect(rule.quitRequested { answers.replies.append($0) } == .later)
    try await waitUntil { answers.replies == [true] }
    #expect(answers.asked == 3)

    runner.succeedFromNowOn()
    await uninstall.uninstall(deletingData: false)
    #expect(quits.count == 1 && answers.asked == 4)
    #expect(rule.quitRequested { answers.replies.append($0) } == .now, "agreed to just before")
  }

  @MainActor private final class Copies {
    var running: Int32? = 999
  }

  @MainActor @Test func anotherRunningCopyIsNamedAndNothingIsStarted() async {
    let (runner, quits, copies) = (ScriptedUninstall(), Quits(), Copies())
    let uninstall = flow(runner, quits) { copies.running }
    uninstall.ask()

    await uninstall.uninstall(deletingData: true)
    #expect(runner.asked.isEmpty && quits.count == 0)
    #expect(uninstall.message == "\(ClientPolicy.uninstallOtherWindow) 999")

    copies.running = nil
    await uninstall.uninstall(deletingData: false)
    #expect(runner.asked == [arguments([])])
    #expect(quits.count == 1)
  }

  @MainActor @Test func aCopyOpenedWhileAnsweringStopsTheUninstallAndKeepsTheQuitRule()
    async throws
  {
    let engine = try await FakeFileEngine.typedOffline()
    let (runner, quits, answers, copies) = (ScriptedUninstall(), Quits(), Answers(), Copies())
    copies.running = nil
    var left = 0
    let rule = QuitRule(
      clients: { [engine.client] }, bound: .milliseconds(20),
      ask: { _ in
        copies.running = 999
        answers.asked += 1
        return .confirm
      })
    let uninstall = flow(runner, quits, otherCopy: { copies.running }, rule: rule)
    uninstall.ask()

    await uninstall.uninstall(deletingData: true, leaving: { left += 1 })
    #expect(runner.asked.isEmpty && quits.count == 0 && left == 0)
    #expect(uninstall.message == "\(ClientPolicy.uninstallOtherWindow) 999")
    try #require(rule.quitRequested { answers.replies.append($0) } == .later)
    try await waitUntil { answers.replies == [true] }
    #expect(answers.asked == 2)
  }

  @MainActor @Test func theTerminalsAndAgentsStillRunningAreCounted() {
    func pane(_ id: String, _ mode: PaneMode, exitCode: Int64? = nil) -> Pane {
      Pane(
        paneId: id, workspaceId: "w", name: id, cwd: "/tmp", mode: mode, state: .idle,
        source: .none, confidence: 1, phrase: "", generation: 1, cols: 80, rows: 24,
        record: false, exitCode: exitCode)
    }
    let panes = [
      pane("a", .terminal), pane("b", .agent), pane("c", .terminal, exitCode: 0),
      pane("d", .editor), pane("e", .web),
    ]
    #expect(AppUninstall.openSessions(panes) == 2)
  }

  @MainActor @Test func onlyADeletionThatStartedTakesThisComputerOffItsMachines() async {
    let (runner, quits) = (ScriptedUninstall(failing: .timedOut), Quits())
    let uninstall = flow(runner, quits)
    // How many times the app had quit, each time it was asked to leave its machines.
    let left = OSAllocatedUnfairLock<[Int]>(initialState: [])
    let leaving: @MainActor @Sendable () async -> Void = {
      let quitted = quits.count
      left.withLock { $0.append(quitted) }
    }
    uninstall.ask()
    // The command line did not start: nothing was changed, here or on another machine.
    await uninstall.uninstall(deletingData: true, leaving: leaving)
    #expect(left.withLock { $0 }.isEmpty)
    runner.succeedFromNowOn()
    await uninstall.uninstall(deletingData: true, leaving: leaving)
    // Once, and before the app quits.
    #expect(left.withLock { $0 } == [0] && quits.count == 1)
    let kept = flow(ScriptedUninstall(), quits)
    kept.ask()
    await kept.uninstall(deletingData: false, leaving: leaving)
    #expect(left.withLock { $0 } == [0])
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

  private let projectsReport =
    #"{"projects":{"path":"/Users/person/Library/Application Support/Soyeht.next/projects","folders":2}}"#

  @MainActor @Test func projectFoldersAreOfferedAndGoOnlyWhenThePersonTicksThem() async {
    let (runner, quits) = (ScriptedUninstall(report: projectsReport), Quits())
    let uninstall = flow(runner, quits)
    uninstall.ask()
    uninstall.toggleProjects()
    #expect(!uninstall.deletesProjects, "there is nothing to choose yet")
    await uninstall.listProjects()
    #expect(uninstall.projects?.folders == 2)
    #expect(!uninstall.deletesProjects)

    uninstall.toggleProjects()
    await uninstall.uninstall(deletingData: true)
    #expect(
      runner.asked.last == arguments(["--delete-data", "--yes", "--delete-projects"]))

    // Keeping the data keeps the projects whatever was ticked, and a new question starts clean.
    let keeping = flow(ScriptedUninstall(report: projectsReport), Quits())
    keeping.ask()
    await keeping.listProjects()
    keeping.toggleProjects()
    keeping.cancel()
    keeping.ask()
    #expect(keeping.projects == nil && !keeping.deletesProjects)
  }

  @MainActor @Test func keepingTheDataNeverSaysToDeleteTheProjects() async {
    let runner = ScriptedUninstall(report: projectsReport)
    let uninstall = flow(runner, Quits())
    uninstall.ask()
    await uninstall.listProjects()
    uninstall.toggleProjects()
    await uninstall.uninstall(deletingData: false)
    #expect(runner.asked.last == arguments([]))
  }

  @MainActor @Test func anUnreadableListingOffersNoChoice() async {
    let uninstall = flow(ScriptedUninstall(report: "soyeht: unknown option"), Quits())
    uninstall.ask()
    await uninstall.listProjects()
    #expect(uninstall.projects == nil)
  }

  @MainActor @Test func escapeClosesTheQuestionAndNotAnUninstallUnderWay() async throws {
    let uninstall = flow(ScriptedUninstall(), Quits())
    let window = hiddenWindow(width: DesignTokens.Sheet.width, height: 600)
    defer { window.close() }
    window.contentView = NSHostingView(rootView: UninstallSheetView(uninstall: uninstall))
    window.contentView?.layoutSubtreeIfNeeded()
    let escape = try keyPress("\u{1b}", code: 53, in: window)
    uninstall.ask()
    #expect(
      await settles(within: 10000) {
        window.sendEvent(escape)
        return !uninstall.isPresented
      })
    uninstall.ask()
    await uninstall.uninstall(deletingData: false)
    window.sendEvent(escape)
    #expect(uninstall.isPresented)
  }

  /// The sheet lays out with and without the choice, in the palette only.
  @MainActor @Test func theSheetGrowsWithTheProjectsChoiceAndDrawsNoWhite() async throws {
    PaneInteriorRendering.registerFonts()
    let plain = flow(ScriptedUninstall(), Quits())
    plain.ask()
    let offered = flow(ScriptedUninstall(report: projectsReport), Quits())
    offered.ask()
    await offered.listProjects()

    func height(_ uninstall: AppUninstall) -> CGFloat {
      let view = UninstallSheetView(uninstall: uninstall).frame(width: DesignTokens.Sheet.width)
      return NSHostingView(rootView: view).fittingSize.height
    }
    let without = height(plain)
    let unticked = height(offered)
    offered.toggleProjects()
    let ticked = height(offered)
    #expect(unticked > without, "the choice is drawn")
    #expect(ticked > unticked, "ticking it says it cannot be undone")

    let size = CGSize(width: DesignTokens.Sheet.width, height: ticked)
    let view = UninstallSheetView(uninstall: offered).background(SoyehtThemeColors.active.face)
    let bitmap = try #require(PaneInteriorRendering.bitmap(view, size: size))
    let pixels = PaneInteriorRendering.histogram(bitmap)
    #expect(PaneInteriorRendering.share(of: "#FFFFFF", in: pixels) == 0)
  }
#endif
