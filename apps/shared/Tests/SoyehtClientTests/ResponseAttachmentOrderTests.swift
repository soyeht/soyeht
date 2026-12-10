#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The engine's writer serves the control queue before the terminal one, so the answer to a plain
  /// request can come between the frames of an attachment and the answer that names them. The
  /// client's receive path, fed by hand in that order, still gives the download its bytes.
  @MainActor @Test func aPlainAnswerBetweenAnAttachmentAndItsAnswerLeavesTheDownloadIntact()
    async throws
  {
    let client = EngineClient(socket: "")
    let server = try FakeEngineServer(answer: { _ in nil })
    let wire = Wire(socket: server.path)
    defer {
      wire.close()
      server.stop()
    }
    try await wire.open(greetingTimeout: .seconds(60))
    _ = try await wire.next()
    client.channel.attach(wire)

    let download = Task { @MainActor in
      try await client.requestResponse(
        .avatarPackageRead,
        .encoded(
          AvatarPackageReadParams(
            avatarId: "a1", packageHash: String(repeating: "a", count: 64), path: "base.png",
            offset: "0", length: "3")))
    }
    let plain = Task { @MainActor in
      try await client.request(.usageList, .encoded(UsageListParams()))
    }
    try await until { server.requests.count == 2 }
    func entry(_ method: RequestMethod) throws -> PendingRequests.Entry {
      let id = try #require(server.requests.first { $0.method == method.rawValue }?.id)
      return try #require(client.channel.pending.answer(id))
    }
    func answer(_ entry: PendingRequests.Entry, _ result: JsonValue) -> Incoming {
      .reply(entry, .object(["jsonrpc": .string("2.0"), "id": .string(""), "result": result]))
    }

    let uuid = UUID()
    let reference = AttachmentRef(
      attachmentId: uuid.uuidString.lowercased(), mimeType: "image/png", name: "base.png",
      bytes: "3")
    let header = withUnsafeBytes(of: uuid.uuid) { Data($0) }
    try client.receive(
      .other(Frame(kind: FrameKind.attachment, header: header, payload: Data([1, 2, 3]))))
    try client.receive(answer(try entry(.usageList), .object(["providers": .array([])])))
    try client.receive(
      answer(
        try entry(.avatarPackageRead),
        .object([
          "avatarId": .string("a1"), "packageHash": .string(String(repeating: "a", count: 64)),
          "path": .string("base.png"), "offset": .string("0"), "size": .string("3"),
          "data": try .encoded(reference),
        ])))
    #expect(try await download.value.attachment?.bytes == Data([1, 2, 3]))
    _ = try await plain.value
  }
#endif
