import CryptoKit
import Foundation

/// One file of a package listing, as `AvatarPackageFile` of the wire says it.
public struct AvatarPackageEntry: Sendable, Equatable {
  public var path: String
  public var bytes: UInt64
  public var sha256: String

  public init(path: String, bytes: UInt64, sha256: String) {
    self.path = path
    self.bytes = bytes
    self.sha256 = sha256
  }

  /// An entry from the wire's strings: `bytes` is a decimal with no sign and no leading zero.
  public init(path: String, wireBytes: String, sha256: String) throws {
    let canonical =
      !wireBytes.isEmpty && wireBytes.utf8.allSatisfy { (0x30...0x39).contains($0) }
      && (wireBytes == "0" || !wireBytes.hasPrefix("0"))
    guard canonical, let bytes = UInt64(wireBytes) else { throw AvatarPackageFetchError.badEntry }
    self.init(path: path, bytes: bytes, sha256: sha256)
  }
}

/// Why a listing or a file was not taken: the kinds of `avatar-package-fetch.json`.
public enum AvatarPackageFetchError: String, Error, Sendable, Equatable {
  /// More files than the format allows (its pictures and the document).
  case tooManyFiles = "too_many_files"
  /// A hash or a size that is not what the wire writes, an empty file, a path no package has, or
  /// a path already listed (a name that differs only in case is the same file on some systems).
  case badEntry = "bad_entry"
  case noDocument = "no_document"
  case fileOverLimit = "file_over_limit"
  case packageTooLarge = "package_too_large"
  /// The listing is not the package named by `packageHash`.
  case hashMismatch = "hash_mismatch"
  /// A file that was read is not the size or the hash its entry says.
  case fileMismatch = "file_mismatch"
}

/// What a client checks before it keeps a package it fetched (contract 19 section 8): the listing
/// of the engine and each file it read. `soyeht-avatar` has the same rules and passes the same
/// cases. A watch that is handed a package by the phone checks it the same way.
public enum AvatarPackageFetch {
  /// The path of the document, the one file of a package that is not a picture.
  public static let document = "avatar.json"

  /// Whether `path` can be a file of a package: the document, or a plain picture path of the format.
  public static func isPackagePath(_ path: String) -> Bool {
    AvatarPackageValidator.sameBytes(path, document) || AvatarPackageValidator.isPlainPngPath(path)
  }

  /// The SHA-256 of `bytes` as lowercase hexadecimal.
  public static func sha256(of bytes: Data) -> String {
    SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
  }

  /// The hash of a package: the SHA-256 of the lines `path`, then the SHA-256 of the file, of every
  /// file in the order of their paths.
  public static func packageHash(of files: [AvatarPackageEntry]) -> String {
    let ordered = files.sorted { left, right in
      left.path.utf8.lexicographicallyPrecedes(right.path.utf8)
    }
    let listing = ordered.map { "\($0.path)\n\($0.sha256)\n" }.joined()
    return sha256(of: Data(listing.utf8))
  }

  private static func isSha256(_ text: String) -> Bool {
    text.utf8.count == 64
      && text.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x61...0x66).contains($0) }
  }

  /// Whether `files` list the package `wanted` names, within the format's limits. The checks run in
  /// the order of the vector file and the first that fails is the answer.
  public static func check(packageHash wanted: String, files: [AvatarPackageEntry]) throws {
    guard files.count <= AvatarPackageLimits.files + 1 else {
      throw AvatarPackageFetchError.tooManyFiles
    }
    var seen = Set<String>()
    var pictures: UInt64 = 0
    for file in files {
      let isDocument = AvatarPackageValidator.sameBytes(file.path, document)
      guard isSha256(file.sha256), file.bytes > 0,
        isPackagePath(file.path),
        seen.insert(AvatarPackageValidator.asciiLowercased(file.path)).inserted
      else { throw AvatarPackageFetchError.badEntry }
      let limit =
        isDocument ? UInt64(AvatarPackageLimits.documentBytes) : AvatarPackageLimits.fileBytes
      guard file.bytes <= limit else { throw AvatarPackageFetchError.fileOverLimit }
      if !isDocument { pictures += file.bytes }
    }
    // A name is a file or a folder: `a.png` and `a.png/b.png` cannot both be on a disk.
    let folderIsAFile = seen.contains { path in
      path.indices.contains { path[$0] == "/" && seen.contains(String(path[..<$0])) }
    }
    guard !folderIsAFile else { throw AvatarPackageFetchError.badEntry }
    guard files.contains(where: { AvatarPackageValidator.sameBytes($0.path, document) }) else {
      throw AvatarPackageFetchError.noDocument
    }
    guard pictures <= AvatarPackageLimits.totalBytes else {
      throw AvatarPackageFetchError.packageTooLarge
    }
    guard packageHash(of: files) == wanted else { throw AvatarPackageFetchError.hashMismatch }
  }

  /// Whether `data` is the file `entry` lists: its size and its SHA-256.
  public static func check(_ entry: AvatarPackageEntry, data: Data) throws {
    guard UInt64(data.count) == entry.bytes, sha256(of: data) == entry.sha256 else {
      throw AvatarPackageFetchError.fileMismatch
    }
  }
}
