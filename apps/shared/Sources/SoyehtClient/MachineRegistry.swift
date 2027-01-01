import Foundation
import Observation
import SoyehtProtocol

/// Why a machine could not be added.
public enum MachineError: Error, Equatable, LocalizedError {
  /// The text is not a target of contract 22, section 4.2.
  case notATarget
  /// This build holds nothing that starts `ssh` (the iPhone and iPad app).
  case sshUnavailable
  /// This build keeps no credential for a paired machine.
  case pairingUnavailable
  /// The file of saved machines could not be read: a machine added now would be gone at the next
  /// start, so none is added.
  case listUnreadable
  /// The machine to pair with is an engine this window already reaches. A pairing that was made
  /// before that was known is undone, and leaves this at the machine; one never made leaves nothing.
  case alreadyHere(Removal)
  /// A pairing succeeded and the machine could not be saved: the device was revoked at the machine,
  /// or stays listed there (`Removal.stillListed`).
  case notSaved(Removal)
  /// A move that starts on the machine is not over (`MachineRemoval`).
  case moveOpen

  public var errorDescription: String? {
    switch self {
    case .notATarget: "That is not a host the SSH route can use."
    case .sshUnavailable: "This app cannot reach a machine over SSH."
    case .pairingUnavailable: "This app cannot keep the access of a paired machine."
    case .alreadyHere(let removal): Self.words(ClientPolicy.machineSameEngine, removal)
    case .listUnreadable:
      "\(ClientPolicy.machineNotSaved) \(ClientPolicy.machineListUnreadable)"
    case .notSaved(let removal): Self.words(ClientPolicy.machineNotSaved, removal)
    case .moveOpen: ClientPolicy.machineRemoveMoveOpen
    }
  }

  /// Why a machine is not kept, and what undoing its pairing left behind.
  private static func words(_ why: String, _ removal: Removal) -> String {
    [why, removal.text].compactMap { $0 }.joined(separator: " ")
  }
}

/// Which engine a window shows: this computer's own, or a saved machine.
public enum MachineSelection: Hashable, Sendable {
  case local
  case machine(String)
}

/// One saved machine and the one engine handle that is its own. A new handle's client reuses
/// nothing of the one it replaces.
@MainActor @Observable
public final class MachineHandle: Identifiable {
  public internal(set) var machine: SavedMachine
  public internal(set) var client: EngineClient
  public let id: String
  /// The person dismissed the logout warning of this machine; kept until the app ends.
  public internal(set) var lingerDismissed = false
  /// When "Try again" was last pressed, while that must still show (`tryAgain`).
  var retryPressed: ContinuousClock.Instant?
  @ObservationIgnored var retryFeedback: Task<Void, Never>?

  init(machine: SavedMachine, client: EngineClient) {
    id = machine.id
    self.machine = machine
    self.client = client
  }
}

/// The engines of a window: the local one and one handle for each saved machine, each with its
/// own connection, snapshot, replicas and reconnect (contract 22, rules 2 and 3). A client is
/// reached through its handle, so an id of one machine is only ever sent on that machine's
/// connection; `EngineIdentities` decides which engine a connection may be.
@MainActor @Observable
public final class MachineRegistry {
  public let local: EngineClient
  public internal(set) var handles: [MachineHandle] = []
  public private(set) var selection = MachineSelection.local
  /// Observed: the first answer of an engine gives a move one more computer (`moveRoute(from:)`).
  var identities = EngineIdentities()
  /// Saved machines whose removal is in flight.
  public private(set) var removing: Set<String> = []
  @ObservationIgnored private let store: any MachineStore
  /// The file of saved machines could not be read: the window starts with none, and nothing is
  /// written over the file.
  public private(set) var loadFailed = false
  @ObservationIgnored private let launcher: (any ProgramLauncher)?
  /// Machines of a route this build cannot dial, kept in the file for the build that can.
  @ObservationIgnored private var unreachable: [SavedMachine] = []
  @ObservationIgnored let makeId: () -> String
  /// The credential of each paired machine; nil in a build that keeps none.
  @ObservationIgnored let vault: (any MachineVault)?
  /// The client of a connection that only takes this computer's device off a machine's list.
  @ObservationIgnored var revoker: (DeviceCredential) -> EngineClient = {
    EngineClient(credential: $0)
  }
  /// How long a machine is asked to take this computer's device off its list.
  @ObservationIgnored var revokeWait = ReconnectBackoff.liveProbe.deadline
  /// What says that the system woke or its network path changed; nil in a build that watches none.
  @ObservationIgnored private let wakeSignals: (any WakeSignals)?
  @ObservationIgnored private var unwatch: (@Sendable () -> Void)?
  @ObservationIgnored private let settler = WakeSettler()

  /// `launcher` starts the program of an `ssh` route; a build that holds none (the iPhone and iPad
  /// app) passes `nil`, and takes no `ssh` machine.
  public init(
    local: EngineClient, store: any MachineStore, launcher: (any ProgramLauncher)?,
    vault: (any MachineVault)? = nil, wake: (any WakeSignals)? = nil,
    makeId: @escaping () -> String = { UUID().uuidString }
  ) {
    self.local = local
    self.wakeSignals = wake
    self.vault = vault
    self.store = store
    self.launcher = launcher
    self.makeId = makeId
    // The local engine's id is learned when it first answers. A machine that answers first with
    // that id is admitted until then, and `admit` closes it when the local engine says the same id
    // (`closes`), so the verdict does not depend on which of the two connects first.
    identities.add(.local, route: .local, recorded: nil)
    local.identityGate = { [weak self] id in self?.admit(id, holder: .local) ?? .admitted }
    local.moveRoute = { [weak self] in self?.moveRoute(from: .local) }
    let saved: [SavedMachine]
    do { saved = try store.load() } catch {
      clientLogger.error("machines_load_failed")
      (saved, loadFailed) = ([], true)
    }
    for machine in saved {
      if let handle = makeHandle(machine) {
        handles.append(handle)
      } else {
        unreachable.append(machine)
      }
    }
  }

  /// The local engine's client and each machine's.
  public var clients: [EngineClient] { [local] + handles.map(\.client) }

  /// The engine the window shows. A machine that was removed leaves the window on the local one.
  public var active: EngineClient {
    machineInView?.client ?? local
  }

  public func select(_ selection: MachineSelection) {
    if case .machine(let id) = selection, !handles.contains(where: { $0.id == id }) { return }
    self.selection = selection
  }

  /// Dials every saved machine and watches for the system's wakes. The local engine is the app's
  /// own, and its route does not depend on the network.
  public func start() {
    for handle in handles { handle.client.start() }
    guard unwatch == nil, let wakeSignals else { return }
    unwatch = wakeSignals.watch { [weak self] in
      Task { @MainActor in self?.woke() }
    }
  }

  public func stop() {
    unwatch?()
    unwatch = nil
    settler.cancel()
    for handle in handles { handle.client.stop() }
  }

  private func woke() {
    // A signal on its way when `stop` ran wakes nothing.
    guard unwatch != nil else { return }
    settler.signal { [weak self] in
      for handle in self?.handles ?? [] { handle.client.systemWoke() }
    }
  }

  /// Saves a machine reached by `ssh` and dials it.
  @discardableResult
  public func add(name: String, target text: String) throws -> MachineHandle {
    guard launcher != nil else { throw MachineError.sshUnavailable }
    guard !loadFailed else { throw MachineError.listUnreadable }
    guard let target = SSHTarget(parsing: text) else { throw MachineError.notATarget }
    let machine = SavedMachine(
      id: makeId(), name: name.isEmpty ? target.text : name, route: .ssh(target), engineId: nil)
    guard let handle = makeHandle(machine) else { throw MachineError.sshUnavailable }
    try append(handle)
    handle.client.start()
    return handle
  }

  /// Shows a new machine and saves it. Nothing is half added: a machine that was not saved is not
  /// shown and not dialled.
  func append(_ handle: MachineHandle) throws {
    handles.append(handle)
    do { try persist() } catch {
      handles.removeAll { $0.id == handle.id }
      identities.remove(.machine(handle.id))
      throw error
    }
  }

  /// Forgets a machine: its connection ends, and so does everything kept for it. A paired machine
  /// is first asked to revoke this computer's own device, for no longer than `machineProbeMs`
  /// (`PairedRemoval`); one that cannot be reached is forgotten all the same, and the answer says
  /// that this computer stays in its list of devices (`machineRemoveStillListed`). One that an open
  /// move starts from is kept (`MachineRemoval`), unless it is away and the person was told so and
  /// confirmed: `leavingMoveOpen`.
  @discardableResult
  public func remove(_ id: String, leavingMoveOpen: Bool = false) async throws -> Removal {
    guard removing.insert(id).inserted else { return .removed }
    defer { removing.remove(id) }
    // What was typed there goes first: the client that holds it goes with the machine.
    await EngineClient.sendUnsentEdits(of: handles.filter { $0.id == id }.map(\.client))
    guard let index = handles.firstIndex(where: { $0.id == id }) else { return .removed }
    try keepForAMove(id, leavingMoveOpen: leavingMoveOpen)
    var removal = Removal.removed
    if handles[index].machine.route == .paired {
      removal = await revokeOwnDevice(of: handles[index])
      // A move may have opened, or the machine come back, while it was asked. Once it has revoked
      // this computer's device nothing can be decided there any more, and the machine goes.
      if removal == .stillListed { try keepForAMove(id, leavingMoveOpen: leavingMoveOpen) }
    }
    try forget(id)
    return removal
  }

  /// Drops the machine from the file and from the list, with everything kept for it.
  func forget(_ id: String) throws {
    guard let index = handles.firstIndex(where: { $0.id == id }) else { return }
    // The file is written first, so a write that fails leaves the machine where it was.
    try persist(without: id)
    handles[index].client.stop()
    handles.remove(at: index)
    identities.remove(.machine(id))
    if selection == .machine(id) { selection = .local }
    retrySameEngine()
    try vault?.forget(machineId: id)
  }

  /// The person confirms that the engine which answered is the machine (`machineEngineChanged`):
  /// the new id is written first, then recorded and a new handle's client starts with nothing of
  /// the old engine's. When the disk refuses, nothing changes in memory and the old client stays.
  public func confirmChange(of id: String) throws {
    guard let handle = handles.first(where: { $0.id == id }),
      case .engine(.changed(let engineId)) = handle.client.routeProblem
    else { return }
    if identities.engines(in: [.local] + handles.map { .machine($0.id) }).contains(where: {
      $0.0 != .machine(id) && $0.1 == engineId
    }) {
      handle.client.endRoute(with: .engine(.sameEngine))
      throw MachineError.alreadyHere(.removed)
    }
    var updated = handle.machine
    updated.engineId = engineId
    guard let fresh = makeClient(updated) else { return }
    guard !loadFailed else { throw MachineError.listUnreadable }
    try store.save(handles.map { $0.id == id ? updated : $0.machine } + unreachable)
    handle.client.stop()
    identities.replace(.machine(id), with: engineId)
    handle.machine = updated
    handle.lingerDismissed = false
    handle.client = fresh
    fresh.start()
    retrySameEngine()
  }

  /// Dials again the machines held back because another one had their engine, once that changes.
  /// A paired one is held back only by this computer's own engine, which stays.
  private func retrySameEngine() {
    for handle in handles where handle.machine.route != .paired {
      if case .engine(.sameEngine) = handle.client.routeProblem { handle.client.retry() }
    }
  }

  func makeHandle(_ machine: SavedMachine) -> MachineHandle? {
    guard let client = makeClient(machine) else { return nil }
    identities.add(
      .machine(machine.id), route: machine.route == .paired ? .paired : .ssh,
      recorded: machine.engineId)
    return MachineHandle(machine: machine, client: client)
  }

  func makeClient(_ machine: SavedMachine) -> EngineClient? {
    let client: EngineClient
    switch machine.route {
    case .ssh(let target):
      guard let launcher else { return nil }
      client = EngineClient(ssh: target, launcher: launcher)
    case .paired:
      // The credential is what the saved machine is: with none, the machine is kept for a build
      // that has it, and not shown as one that will connect.
      let credential: DeviceCredential?
      do { credential = try vault?.load(machineId: machine.id) } catch {
        clientLogger.error("machine_credential_unreadable")
        return nil
      }
      guard let credential else { return nil }
      client = EngineClient(credential: credential)
    }
    // Everything this client keeps is kept for this machine, and goes with it.
    client.remote = RemoteMachineState(scope: machine.id)
    keepApart(client)
    let holder = EngineIdentities.Holder.machine(machine.id)
    client.moveRoute = { [weak self] in self?.moveRoute(from: holder) }
    if machine.route != .paired {
      client.identityGate = { [weak self] id in self?.admit(id, holder: holder) ?? .admitted }
    }
    return client
  }

  /// What a client of a saved machine's engine keeps is kept for that machine: the packages of this
  /// computer's avatars and what is typed and not sent here are never pruned to another engine's
  /// list.
  func keepApart(_ client: EngineClient) {
    client.avatarPackages.isLocal = false
    client.drafts = AgentPromptDrafts()
  }

  private func admit(_ engineId: String, holder: EngineIdentities.Holder) -> EngineAdmission {
    let verdict = identities.admit(engineId, holder: holder)
    guard verdict.admission == .admitted else { return verdict.admission }
    if case .machine(let id) = holder, let handle = handles.first(where: { $0.id == id }),
      handle.machine.engineId == nil
    {
      handle.machine.engineId = engineId
      do { try persist() } catch { clientLogger.error("machines_save_failed") }
    }
    for case .machine(let id) in verdict.closes {
      handles.first { $0.id == id }?.client.endRoute(with: .engine(.sameEngine))
    }
    return .admitted
  }

  func persist(without id: String? = nil) throws {
    // Nothing is written over a file that could not be read.
    guard !loadFailed else { throw MachineError.listUnreadable }
    try store.save(handles.filter { $0.id != id }.map(\.machine) + unreachable)
  }
}
