import SoyehtProtocol

/// The address and title a web host may report in `web.host.navigated`, within the contract's
/// byte limits. A long title is cut to fit; an address over the limit cannot be sent.
public struct WebNavigationReport: Equatable, Sendable {
  public let url: String
  public let title: String

  public init?(url: String, title: String) {
    guard url.utf8.count <= ProtocolLimits.webFieldBytes else { return nil }
    self.url = url
    self.title = title.utf8Prefix(ProtocolLimits.webTitleBytes)
  }
}

extension EngineClient {
  public func reportWebNavigation(
    paneId: String, navigationGeneration: String, url: String, title: String,
    idempotencyKey: String
  ) async throws {
    try refuseOnRemote()
    _ = try await mutation(
      .webHostNavigated,
      WebHostNavigatedParams(
        paneId: paneId, navigationGeneration: navigationGeneration, url: url, title: title,
        idempotencyKey: idempotencyKey)
    )
    .decoded(WebHostNavigatedResult.self)
  }

  public func reportWebConsoleCounts(
    paneId: String, warnings: UInt32, errors: UInt32, idempotencyKey: String
  ) async throws {
    try refuseOnRemote()
    _ = try await mutation(
      .webHostConsoleCounts,
      WebHostConsoleCountsParams(
        paneId: paneId, warnings: warnings, errors: errors, idempotencyKey: idempotencyKey)
    )
    .decoded(WebHostConsoleCountsResult.self)
  }
}
