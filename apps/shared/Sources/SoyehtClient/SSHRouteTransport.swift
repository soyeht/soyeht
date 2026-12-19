import Foundation
import SoyehtProtocol
import os

/// The frames of an engine on another machine, carried by `ssh` running `soyeht connect` there
/// (contract 22, section 4). It starts the program through a `ProgramLauncher`, reads standard
/// output until the bridge's greeting, and from then on hands the bytes to the connection. When
/// the route cannot be made it throws `ClientFailure.route` with the one reason of section 4.5.
final class SSHRouteTransport: ByteTransport {
  private struct State {
    var pipe: (any ProgramPipe)?
    var closed = false
    /// What followed the greeting's line in the read that found it.
    var leftover = Data()
  }

  private let target: SSHTarget
  private let launcher: any ProgramLauncher
  private let greetingWait: Duration
  private let state = OSAllocatedUnfairLock(initialState: State())

  init(
    target: SSHTarget, launcher: any ProgramLauncher,
    greetingWait: Duration = .milliseconds(ClientPolicy.bridgeGreetingMs)
  ) {
    self.target = target
    self.launcher = launcher
    self.greetingWait = greetingWait
  }

  func open() async throws {
    let pipe: any ProgramPipe
    do { pipe = try launcher.launch(arguments: target.arguments) } catch {
      throw ClientFailure.route(.sshUnusable)
    }
    let closedMeanwhile = state.withLock { state in
      state.pipe = pipe
      return state.closed
    }
    if closedMeanwhile { pipe.terminate() }
    // No greeting in time ends the route as unreachable: the time holds the connection, the
    // sign-in and the wait of `--start`.
    let timedOut = OSAllocatedUnfairLock(initialState: false)
    let deadline = Task {
      do { try await Task.sleep(for: greetingWait) } catch {
        return
      }
      timedOut.withLock { $0 = true }
      pipe.terminate()
    }
    defer { deadline.cancel() }
    var reader = BridgeGreetingReader()
    while true {
      let chunk: Data?
      do { chunk = try await pipe.read() } catch { chunk = nil }
      guard let chunk else {
        let status = await pipe.finished()
        let ended = RouteOutcome(
          afterGreeting: false, spawned: true, status: timedOut.withLock { $0 } ? nil : status,
          standardError: pipe.standardError)
        throw ClientFailure.route(ended.reason, kind: ended.bridgeKind)
      }
      switch reader.read(chunk) {
      case .waiting: continue
      case .bridge(let frames):
        state.withLock { $0.leftover = frames }
        return
      case .version:
        pipe.terminate()
        throw ClientFailure.route(.version)
      case .notSoyeht:
        pipe.terminate()
        throw ClientFailure.route(.notSoyeht)
      }
    }
  }

  func read() async throws -> Data {
    let (pipe, leftover) = state.withLock { state in
      defer { state.leftover = Data() }
      return (state.pipe, state.leftover)
    }
    if !leftover.isEmpty { return leftover }
    guard let pipe else { throw ClientFailure.disconnected }
    // After the greeting every end is the same one: the machine is shown as not reachable.
    do {
      if let chunk = try await pipe.read(), !chunk.isEmpty { return chunk }
    } catch {
      // A read that fails ends the route as the end of the output does.
    }
    throw ClientFailure.disconnected
  }

  func write(_ data: Data) async throws {
    guard let pipe = state.withLock({ $0.pipe }) else { throw ClientFailure.disconnected }
    do { try await pipe.write(data) } catch { throw ClientFailure.disconnected }
  }

  func close() {
    let pipe = state.withLock { state in
      state.closed = true
      return state.pipe
    }
    pipe?.terminate()
  }
}
