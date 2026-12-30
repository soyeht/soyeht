import Foundation
import Observation
import SoyehtProtocol

/// What the claims need of the client: the two requests, and who the engine says holds a size.
@MainActor protocol PaneSizeControl: AnyObject {
  var canClaimPaneSizes: Bool { get }
  func claimPaneSize(_ paneId: String, _ grid: TerminalGrid) async throws
  func releasePaneSize(_ paneId: String) async throws
  /// Another device holds the pane's size.
  func paneSizeHeldElsewhere(_ paneId: String) -> Bool
  /// This device holds the pane's size.
  func paneSizeHeldHere(_ paneId: String) -> Bool
}

/// The terminal panes this paired device sizes to its own screen (contract 28, section 6): a pane is
/// sized while a view shows its terminal, at the grid that screen holds at a readable size, and given
/// back when the last view stops. The engine puts the computer's size back.
///
/// The engine holds one record per pane, and ends it by itself when the person returns to the
/// computer or the device's connection closes. A pane is not taken back from the computer on its
/// own: only what the person does here (`used`, a new grid, a view shown again) asks again.
@MainActor @Observable
public final class PaneSizeClaims: ClientReplica {
  private typealias Retry = (delay: Duration, task: Task<Void, Never>)

  /// The panes another device holds.
  public private(set) var busy: Set<String> = []

  @ObservationIgnored private weak var control: (any PaneSizeControl)?
  @ObservationIgnored private var owners: [String: Set<ObjectIdentifier>] = [:]
  /// The grid each pane's screen holds.
  @ObservationIgnored private var screens: [String: TerminalGrid] = [:]
  /// The grid the engine was last asked to give each pane; a claim whose answer was lost counts,
  /// so it is given back.
  @ObservationIgnored private var claimed: [String: TerminalGrid] = [:]
  @ObservationIgnored private var tasks: [String: (id: UInt64, task: Task<Void, Never>)] = [:]
  @ObservationIgnored private var started: UInt64 = 0
  /// Lets a rotation or a keyboard settle before the pane is asked; a test sets it to zero.
  @ObservationIgnored var settleDelay: Duration = .milliseconds(ClientPolicy.terminalSizeSettleMs)
  /// The first wait before a release that failed is asked again; it doubles up to the reconnect
  /// ceiling.
  @ObservationIgnored var releaseRetryDelay: Duration = .milliseconds(ClientPolicy.reconnectDelayMs)
  /// The release each pane is waiting to ask again, and the wait the next failure takes.
  @ObservationIgnored private var retries: [String: Retry] = [:]

  init(control: any PaneSizeControl) {
    self.control = control
  }

  /// Nothing is being asked of the engine now.
  var isIdle: Bool { tasks.isEmpty }

  // MARK: What the screen says

  /// A view shows the terminal of `paneId`.
  public func hold(_ paneId: String, owner: AnyObject) {
    // A release that failed may or may not have gone through: what is wanted now is claimed anew.
    if stopRetrying(paneId) { claimed.removeValue(forKey: paneId) }
    owners[paneId, default: []].insert(ObjectIdentifier(owner))
    settle(paneId)
  }

  /// A view stopped showing it (another face, another pane, the app in the background).
  public func letGo(_ paneId: String, owner: AnyObject) {
    guard owners[paneId]?.remove(ObjectIdentifier(owner)) != nil else { return }
    if owners[paneId]?.isEmpty == true { owners.removeValue(forKey: paneId) }
    settle(paneId)
  }

  /// The screen of `paneId` holds `grid` at its readable font.
  func report(_ paneId: String, grid: TerminalGrid) {
    guard grid.isUsable else { return }
    screens[paneId] = grid.clamped
    settle(paneId)
  }

  /// The person used the pane here: a size the computer took back is asked for again.
  func used(_ paneId: String) {
    guard owners[paneId] != nil, control?.paneSizeHeldHere(paneId) == false else { return }
    claimed.removeValue(forKey: paneId)
    settle(paneId)
  }

  /// The engine told the pane again: a size another device no longer holds is not busy. It is not
  /// asked for by itself, only at the person's next act.
  func holderChanged(_ paneId: String) {
    guard busy.contains(paneId), control?.paneSizeHeldElsewhere(paneId) == false else { return }
    busy.remove(paneId)
  }

  /// The pane closed: the engine holds no one's size of it.
  func forget(_ paneId: String) {
    stopRetrying(paneId)
    tasks.removeValue(forKey: paneId)?.task.cancel()
    owners.removeValue(forKey: paneId)
    screens.removeValue(forKey: paneId)
    claimed.removeValue(forKey: paneId)
    busy.remove(paneId)
  }

  /// After a connection is made: the engine let every claim go with the last one.
  func resume() {
    for paneId in owners.keys { settle(paneId) }
  }

  // MARK: ClientReplica

  func cancelInFlight() {
    for running in tasks.values { running.task.cancel() }
    tasks.removeAll()
    claimed.removeAll()
    for paneId in Array(retries.keys) { stopRetrying(paneId) }
  }

  func reset() { busy.removeAll() }

  // MARK: Asking

  private func wanted(_ paneId: String) -> TerminalGrid? {
    owners[paneId] == nil ? nil : screens[paneId]
  }

  /// One task per pane asks, so a release is never overtaken by the claim before it.
  private func settle(_ paneId: String) {
    guard tasks[paneId] == nil, control?.canClaimPaneSizes == true else { return }
    started += 1
    let id = started
    tasks[paneId] = (
      id,
      Task { [weak self] in
        await self?.run(paneId)
        if let self, tasks[paneId]?.id == id { tasks.removeValue(forKey: paneId) }
      }
    )
  }

  private func run(_ paneId: String) async {
    while !Task.isCancelled, let control, control.canClaimPaneSizes {
      if wanted(paneId) != nil {
        if claimed[paneId] == wanted(paneId) { return }
        // A sleep throws only when the claim is cancelled.
        do { try await Task.sleep(for: settleDelay) } catch { return }
        guard let grid = wanted(paneId) else { continue }
        claimed[paneId] = grid
        do {
          try await control.claimPaneSize(paneId, grid)
          busy.remove(paneId)
        } catch {
          if Task.isCancelled { return }
          if case ClientFailure.remote(let kind, _, _) = error, kind == ErrorKind.pane_busy.rawValue
          {
            claimed.removeValue(forKey: paneId)
            busy.insert(paneId)
          } else {
            ClientDiagnostics.reportOnce("pane_size_claim_failed", key: paneId, error: error)
          }
          if wanted(paneId) != nil { return }
        }
      } else {
        guard claimed[paneId] != nil else { return }
        if control.paneSizeHeldElsewhere(paneId) {
          claimed.removeValue(forKey: paneId)
          return
        }
        do {
          try await control.releasePaneSize(paneId)
          claimed.removeValue(forKey: paneId)
          stopRetrying(paneId)
        } catch {
          if Task.isCancelled { return }
          ClientDiagnostics.reportOnce("pane_size_release_failed", key: paneId, error: error)
          // A view that came back meanwhile claims anew; else the release is asked again later.
          if wanted(paneId) != nil {
            claimed.removeValue(forKey: paneId)
          } else {
            retryRelease(paneId)
            return
          }
        }
      }
    }
  }

  private func retryRelease(_ paneId: String) {
    let delay = retries.removeValue(forKey: paneId)?.delay ?? releaseRetryDelay
    let ceiling = Duration.milliseconds(ClientPolicy.reconnectCeilingMs)
    let task = Task { [weak self] in
      // A sleep throws only when the retry is cancelled.
      do { try await Task.sleep(for: delay) } catch { return }
      self?.settle(paneId)
    }
    retries[paneId] = (min(delay * 2, ceiling), task)
  }

  /// True when a release was waiting to be asked again.
  @discardableResult
  private func stopRetrying(_ paneId: String) -> Bool {
    guard let retry = retries.removeValue(forKey: paneId) else { return false }
    retry.task.cancel()
    return true
  }
}

extension PaneSizeClaims {
  /// Header chip of a terminal pane while another device holds its size (contract 28, section 6).
  public struct Chip: Equatable, Sendable {
    public let title, help, accessibilityLabel, accessibilityHint: String
    public let releasing: Bool

    public init(device: String, releasing: Bool = false) {
      title = "Sized by \(device)"
      help = "\(device) shows this terminal at its own size. Click to take the size back."
      accessibilityLabel = title
      accessibilityHint = "Takes the size back"
      self.releasing = releasing
    }
  }
}

extension TerminalGrid {
  /// Within what the engine sizes a pane to.
  var clamped: TerminalGrid {
    let most = ProtocolLimits.paneMaxCells
    return TerminalGrid(cols: min(max(cols, 1), most), rows: min(max(rows, 1), most))
  }
}
