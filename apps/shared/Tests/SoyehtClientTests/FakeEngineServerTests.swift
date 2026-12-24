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

  /// A stopped server has no thread that could read a descriptor another test's socket now has.
  /// Its thread is in the middle of an answer when it is stopped, and `stop()` waits for it.
  @MainActor @Test func aStoppedFakeEngineHasNoThreadAndNoDescriptor() async throws {
    let (reached, held) = (AsyncStream.makeStream(of: Void.self), DispatchSemaphore(value: 0))
    let left = OSAllocatedUnfairLock(initialState: false)
    let server = try FakeEngineServer(answer: { _ in
      reached.continuation.yield()
      held.wait()
      left.withLock { $0 = true }
      return .object([:])
    })
    let wire = try await server.openedWire()
    #expect(descriptors(boundTo: server.path) == 2)
    try await wire.send(.object(["id": .string("1"), "method": .string("test")]))
    for await _ in reached.stream { break }
    DispatchQueue.global().asyncAfter(deadline: .now() + .milliseconds(200)) { held.signal() }
    server.stop()
    #expect(left.withLock { $0 }, "stop() returned with the server's thread still answering")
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
    let (reached, held) = (AsyncStream.makeStream(of: Void.self), DispatchSemaphore(value: 0))
    let server = try FakeEngineServer(answer: { _ in
      reached.continuation.yield()
      held.wait()
      return nil
    })
    let wire = try await server.openedWire()
    try await wire.send(.object(["id": .string("1"), "method": .string("test")]))
    for await _ in reached.stream { break }
    withKnownIssue { server.stop(within: .zero) }
    #expect(descriptors(boundTo: server.path) == 2)
    held.signal()
    server.stop()
    #expect(descriptors(boundTo: server.path) == 0)
    wire.close()
  }
#endif
