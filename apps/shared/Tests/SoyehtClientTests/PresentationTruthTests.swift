import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func topBarConnectionNoticeDistinguishesReconnectingFromDisconnected() {
  #expect(TopBarConnectionNotice(connected: true, stopped: false) == nil)
  #expect(TopBarConnectionNotice(connected: true, stopped: true) == nil)
  let trying = TopBarConnectionNotice(connected: false, stopped: false)
  #expect(trying == .reconnecting)
  #expect(trying?.label == "Reconnecting")
  let stopped = TopBarConnectionNotice(connected: false, stopped: true)
  #expect(stopped == .disconnected)
  #expect(stopped?.label == "Disconnected")
}

@Test @MainActor func dockBadgeFollowsTheNotificationSwitchAndOpenCount() {
  let settings = AgentAttentionNotificationSettings(preferences: MemoryPreferenceStore())
  #expect(settings.dockBadgeLabel(waitingCount: 0) == nil)
  #expect(settings.dockBadgeLabel(waitingCount: 3) == "3")
  settings.setEnabled(false)
  #expect(settings.dockBadgeLabel(waitingCount: 3) == nil)
  settings.setEnabled(true)
  #expect(settings.dockBadgeLabel(waitingCount: 2) == "2")
}

@Test func usageDetailAdvancesRelativeTimesWithNow() {
  let fetched = UsageTimestamp.date(from: "2026-09-12T12:00:00Z")!
  let reading = UsageReading(
    provider: .codex, state: .ok, unavailableReason: nil,
    primary: UsageWindow(used: 0.4, resetsAt: "2026-09-12T14:00:00Z", label: "Weekly"),
    secondary: nil, source: .codex_app_server, fetchedAt: "2026-09-12T12:00:00Z")
  let initial = UsageDetailModel(reading, onThisMac: true, now: fetched)
  #expect(initial.footer.hasSuffix("updated just now"))
  #expect(initial.reset == "Resets in 2h")

  let later = UsageDetailModel(
    reading, onThisMac: true, now: fetched.addingTimeInterval(300))
  #expect(later.footer.hasSuffix("updated 5m ago"))
  #expect(later.reset == "Resets in 1h 55m")
}

@Test func taskDetailPlaceholderMatchesConnectionState() {
  #expect(TaskPresentation.detailPlaceholder(connected: true) == "Loading…")
  #expect(
    TaskPresentation.detailPlaceholder(connected: false)
      == ClientFailure.disconnected.localizedDescription)
}

@Test func workspaceOverflowLabelUsesSingularAtOne() {
  let one = WorkspaceTabStripPlan(
    fullyVisibleWorkspaceIds: [], hiddenWorkspaceIds: ["w1"], sticky: nil)
  let two = WorkspaceTabStripPlan(
    fullyVisibleWorkspaceIds: [], hiddenWorkspaceIds: ["w1", "w2"], sticky: nil)
  #expect(one.moreWorkspacesLabel == "1 more workspace")
  #expect(two.moreWorkspacesLabel == "2 more workspaces")
}
