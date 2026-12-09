import CryptoKit
import Foundation
import SoyehtProtocol

/// One file of a face package: its path inside the package folder and its bytes.
public struct WatchFaceFile: Equatable, Sendable {
  public var path: String
  public var bytes: Data

  public init(path: String, bytes: Data) {
    self.path = path
    self.bytes = bytes
  }
}

/// The files of an avatar's package folder as one file, which is what travels to the watch and
/// what its hash names (contract 21 section 7). Two phones that pack the same files make the same
/// bytes: the files go in the order of their paths.
///
///     "SYWF"  count (u16)  then, for each file:  path length (u16)  path (UTF-8)  size (u32)  bytes
///
/// Numbers are big-endian. The package's own rules (what `avatar.json` must hold) are the
/// avatar loader's, which reads the folder the watch unpacks.
public enum WatchFaceBundle {
  static let magic = Data("SYWF".utf8)

  /// The id of a bundle: the lowercase hexadecimal SHA-256 of its bytes.
  public static func id(of bundle: Data) -> String {
    SHA256.hash(data: bundle).map { String(format: "%02x", $0) }.joined()
  }

  public static func pack(_ files: [WatchFaceFile]) throws -> Data {
    guard files.count <= ClientPolicy.watchFaceFilesMax else {
      throw WatchRelayError.malformed("too many files")
    }
    var out = magic
    out.append(bigEndian: UInt16(files.count))
    var seen = Set<String>()
    for file in files.sorted(by: { Array($0.path.utf8).lexicographicallyPrecedes($1.path.utf8) }) {
      guard validPath(file.path), seen.insert(file.path).inserted else {
        throw WatchRelayError.malformed("path")
      }
      let path = Data(file.path.utf8)
      out.append(bigEndian: UInt16(path.count))
      out.append(path)
      out.append(bigEndian: UInt32(truncatingIfNeeded: file.bytes.count))
      out.append(file.bytes)
      guard out.count <= ClientPolicy.watchFaceBytes else {
        throw WatchRelayError.malformed("too many bytes")
      }
    }
    return out
  }

  /// The files of a bundle. Anything the format does not say, or that is past a limit, fails the
  /// whole bundle: a package is whole or it is not used.
  public static func unpack(_ bundle: Data) throws -> [WatchFaceFile] {
    guard bundle.count <= ClientPolicy.watchFaceBytes, bundle.starts(with: magic) else {
      throw WatchRelayError.malformed("not a bundle")
    }
    var reader = Reader(data: bundle, offset: magic.count)
    let count = Int(try reader.u16())
    guard count <= ClientPolicy.watchFaceFilesMax else {
      throw WatchRelayError.malformed("too many files")
    }
    var files: [WatchFaceFile] = []
    var previous: [UInt8]?
    for _ in 0..<count {
      let path = try reader.take(Int(try reader.u16()))
      // A size that does not fit an `Int` (a 32-bit watch) is a size no bundle has.
      guard let size = Int(exactly: try reader.u32()) else {
        throw WatchRelayError.malformed("size")
      }
      let bytes = try reader.take(size)
      guard let name = String(data: path, encoding: .utf8), validPath(name) else {
        throw WatchRelayError.malformed("path")
      }
      let key = Array(path)
      guard previous.map({ $0.lexicographicallyPrecedes(key) }) ?? true else {
        throw WatchRelayError.malformed("order")
      }
      previous = key
      files.append(WatchFaceFile(path: name, bytes: bytes))
    }
    guard reader.offset == bundle.count else { throw WatchRelayError.malformed("trailing bytes") }
    return files
  }

  /// A path inside the package: relative, with segments that are names (no empty one, `.` or
  /// `..`), no backslash and no control character.
  public static func validPath(_ path: String) -> Bool {
    guard !path.isEmpty, path.utf8.count <= ClientPolicy.watchFacePathBytes,
      !path.unicodeScalars.contains(where: { $0.value < 0x20 || $0.value == 0x7F || $0 == "\\" })
    else { return false }
    return path.split(separator: "/", omittingEmptySubsequences: false)
      .allSatisfy { !$0.isEmpty && $0 != "." && $0 != ".." }
  }

  private struct Reader {
    let data: Data
    var offset: Int

    mutating func take(_ count: Int) throws -> Data {
      guard count >= 0, count <= data.count - offset else {
        throw WatchRelayError.malformed("truncated")
      }
      defer { offset += count }
      return data.subdata(in: data.startIndex + offset..<data.startIndex + offset + count)
    }

    mutating func u16() throws -> UInt16 {
      try take(2).reduce(0) { $0 << 8 | UInt16($1) }
    }

    mutating func u32() throws -> UInt32 {
      try take(4).reduce(0) { $0 << 8 | UInt32($1) }
    }
  }
}

extension Data {
  fileprivate mutating func append<Value: FixedWidthInteger>(bigEndian value: Value) {
    Swift.withUnsafeBytes(of: value.bigEndian) { append(contentsOf: $0) }
  }
}
