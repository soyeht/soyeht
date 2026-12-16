import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtAvatar
@testable import SoyehtClient

/// The cases of `contracts/vectors/avatar-package-fetch.json`, which `soyeht-avatar` passes as
/// well: what a client checks of the listing of a package and of each file it reads.
@Suite struct AvatarPackageFetchVectorTests {
  private func entry(_ value: JsonValue) throws -> AvatarPackageEntry {
    try AvatarPackageEntry(
      path: value["path"].string ?? "", wireBytes: value["bytes"].string ?? "",
      sha256: value["sha256"].string ?? "")
  }

  private func outcome(_ work: () throws -> Void) -> String {
    do {
      try work()
      return "ok"
    } catch let error as AvatarPackageFetchError {
      return error.rawValue
    } catch {
      return "unexpected"
    }
  }

  @Test func theListingCasesAreTheRulesOfTheSwiftClients() throws {
    let file = try ContractVector.load("avatar-package-fetch")
    let cases = try #require(file["listing"].array)
    #expect(!cases.isEmpty)
    for item in cases {
      let got = outcome {
        let files = try (item["files"].array ?? []).map(entry)
        try AvatarPackageFetch.check(packageHash: item["packageHash"].string ?? "", files: files)
      }
      #expect(got == item["expect"].string, "\(item["name"].string ?? "?")")
    }
  }

  @Test func theFileCasesAreTheRulesOfTheSwiftClients() throws {
    let file = try ContractVector.load("avatar-package-fetch")
    let cases = try #require(file["file"].array)
    #expect(!cases.isEmpty)
    for item in cases {
      let got = outcome {
        try AvatarPackageFetch.check(
          try entry(item["entry"]), data: Data((item["data"].string ?? "").utf8))
      }
      #expect(got == item["expect"].string, "\(item["name"].string ?? "?")")
    }
  }

  @Test func theLimitsAreTheFormatsOwn() throws {
    let limits = try ContractVector.load("avatar-package-fetch")["limits"]
    #expect(limits["files"].int == AvatarPackageLimits.files + 1)
    #expect(limits["fileBytes"].int == Int(AvatarPackageLimits.fileBytes))
    #expect(limits["documentBytes"].int == AvatarPackageLimits.documentBytes)
    #expect(limits["pictureBytes"].int == Int(AvatarPackageLimits.totalBytes))
  }
}
