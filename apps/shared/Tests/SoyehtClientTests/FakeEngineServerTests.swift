#if os(macOS)
  import Darwin
  import Foundation
  import SoyehtProtocol
  import Testing
  import os

  @testable import SoyehtClient

  /// The open descriptors of this process bound to `path`: a server's listener and the connection
  /// it accepted. The path is the server's own, so the sockets of other tests never count, whatever
  /// numbers they take.
  private func descriptors(boundTo path: String) -> Int {
    // Descriptors take the lowest free number, and the limit can be set to no limit at all.
    (0..<min(getdtablesize(), 65_536)).count { fd in
      var address = sockaddr_un()
      var size = socklen_t(MemoryLayout<sockaddr_un>.size)
      let named = withUnsafeMutablePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &size) }
      }
      guard named == 0, address.sun_family == sa_family_t(AF_UNIX) else { return false }
      return withUnsafeBytes(of: &address.sun_path) {
        String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) == path
      }
    }
  }

  /// An answer that holds the server's thread until the test lets it go.
  private final class HeldAnswer: Sendable {
    private let state = OSAllocatedUnfairLock(initialState: (reached: false, left: false))
    private let held = DispatchSemaphore(value: 0)

    var reached: Bool { state.withLock { $0.reached } }
    var left: Bool { state.withLock { $0.left } }

    func hold() {
      state.withLock { $0.reached = true }
      held.wait()
      state.withLock { $0.left = true }
    }

    func release() { held.signal() }
  }

  /// A server whose thread is in the middle of an answer, and the wire that asked.
  @MainActor private func serverHeld(by answer: HeldAnswer) async throws -> (
    FakeEngineServer, Wire
  ) {
    let server = try FakeEngineServer(answer: { _ in
      answer.hold()
      return nil
    })
    let wire = try await server.openedWire()
    try await wire.send(.object(["id": .string("1"), "method": .string("test")]))
    try await waitUntil { answer.reached }
    // The listener, and the connection it accepted.
    #expect(descriptors(boundTo: server.path) == 2)
    return (server, wire)
  }

  /// A stopped server has no thread that could read a descriptor another test's socket now has.
  /// Its thread is in the middle of an answer when it is stopped, and `stop()` waits for it.
  @MainActor @Test func aStoppedFakeEngineHasNoThreadAndNoDescriptor() async throws {
    let answer = HeldAnswer()
    let (server, wire) = try await serverHeld(by: answer)
    DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(200)) { answer.release() }
    server.stop()
    #expect(answer.left, "stop() returned with the server's thread still answering")
    #expect(descriptors(boundTo: server.path) == 0)
    wire.close()
  }

  /// A server no client came to waits in `accept`: it leaves too, and a second stop is nothing.
  @Test func aFakeEngineNoClientCameToStops() throws {
    let server = try FakeEngineServer()
    #expect(descriptors(boundTo: server.path) == 1)
    server.stop()
    server.stop()
    #expect(descriptors(boundTo: server.path) == 0)
  }

  /// A thread that never leaves fails the test that stops it, and keeps the descriptors it may
  /// still read.
  @MainActor @Test func aFakeEngineThatCannotStopSaysSo() async throws {
    let answer = HeldAnswer()
    let (server, wire) = try await serverHeld(by: answer)
    await withKnownIssue { server.stop(within: .zero) }
    #expect(descriptors(boundTo: server.path) == 2)
    answer.release()
    server.stop()
    #expect(descriptors(boundTo: server.path) == 0)
    wire.close()
  }
#endif
