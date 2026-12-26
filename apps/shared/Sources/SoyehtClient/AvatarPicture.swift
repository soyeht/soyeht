import CoreGraphics
import Foundation
import ImageIO
import SoyehtProtocol
import UniformTypeIdentifiers

/// Why a picture cannot become an avatar's source picture.
public enum AvatarPictureFailure: Error, Equatable, Sendable {
  /// The file is larger than the client reads at all.
  case fileTooLarge
  /// The bytes are not a picture the system can read.
  case unreadable
  /// The picture could not be written as a PNG small enough for the engine.
  case tooLarge
}

extension AvatarPictureFailure {
  public var message: String {
    switch self {
    case .fileTooLarge: "That file is too large to be a picture of a face."
    case .unreadable: "That file is not a picture Soyeht can read."
    case .tooLarge: "That picture is too large, even after Soyeht made it smaller."
    }
  }
}

/// The source picture of an avatar, ready for `avatar.create`: a PNG within the engine's limits
/// (contract 19 section 2).
public struct AvatarPicture: Equatable, Sendable {
  public let png: Data
  public let width: Int
  public let height: Int

  /// A file larger than this is not read: a picture of a face never needs it, and a PNG that
  /// fits the engine's limit is a fraction of it.
  public static let maxFileBytes = 4 * ProtocolLimits.avatarPictureBytes

  /// The PNG header's size when `data` is a PNG the engine accepts as it is: the signature, then
  /// the `IHDR` chunk, declaring neither a width nor a height of zero or over the dimension
  /// limit, in at most the byte limit. The engine reads the header and nothing more.
  static func acceptedPNGSize(_ data: Data) -> (width: Int, height: Int)? {
    let signature: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    guard data.count >= 24, data.count <= ProtocolLimits.avatarPictureBytes else { return nil }
    let head = [UInt8](data.prefix(24))
    guard Array(head[0..<8]) == signature, Array(head[12..<16]) == Array("IHDR".utf8) else {
      return nil
    }
    func value(_ at: Int) -> Int {
      head[at..<at + 4].reduce(0) { $0 << 8 | Int($1) }
    }
    let (width, height) = (value(16), value(20))
    let limit = ProtocolLimits.avatarPictureDimension
    guard (1...limit).contains(width), (1...limit).contains(height) else { return nil }
    return (width, height)
  }

  /// The picture in `data` as an avatar's source picture. A PNG the engine accepts is kept as it
  /// is. Any other picture the system reads (JPEG, HEIC, a larger PNG) is turned the right way
  /// up, shrunk to the dimension limit and written as a PNG, and shrunk further, a step at a
  /// time, until it fits the byte limit.
  public static func prepare(from data: Data) throws(AvatarPictureFailure) -> AvatarPicture {
    guard data.count <= maxFileBytes else { throw .fileTooLarge }
    if let size = acceptedPNGSize(data), readableUpright(data) {
      return AvatarPicture(png: data, width: size.width, height: size.height)
    }
    guard let source = CGImageSourceCreateWithData(data as CFData, nil),
      CGImageSourceGetCount(source) > 0
    else { throw .unreadable }
    var longest = ProtocolLimits.avatarPictureDimension
    for _ in 0..<8 {
      guard let image = thumbnail(of: source, longestSide: longest) else { throw .unreadable }
      guard let png = encode(image) else { throw .unreadable }
      if png.count <= ProtocolLimits.avatarPictureBytes {
        return AvatarPicture(png: png, width: image.width, height: image.height)
      }
      longest = max(1, min(longest, max(image.width, image.height)) * 4 / 5)
    }
    throw .tooLarge
  }

  /// A small PNG of `png` for the picker of this device: the longest side is `longestSide`.
  static func thumbnail(of png: Data, longestSide: Int) -> Data? {
    guard let source = CGImageSourceCreateWithData(png as CFData, nil),
      let image = thumbnail(of: source, longestSide: longestSide)
    else { return nil }
    return encode(image)
  }

  /// Whether the system can decode the whole PNG and its metadata does not turn it: a header the
  /// engine takes says nothing about the rest, and a rotated PNG must be written upright.
  private static func readableUpright(_ png: Data) -> Bool {
    guard let source = CGImageSourceCreateWithData(png as CFData, nil) else { return false }
    let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
    if let orientation = properties?[kCGImagePropertyOrientation] as? Int,
      orientation != Int(CGImagePropertyOrientation.up.rawValue)
    {
      return false
    }
    return CGImageSourceCreateImageAtIndex(source, 0, nil) != nil
  }

  /// The picture turned the right way up, no larger than `longestSide` and never enlarged.
  private static func thumbnail(of source: CGImageSource, longestSide: Int) -> CGImage? {
    let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
    let pixels = [kCGImagePropertyPixelWidth, kCGImagePropertyPixelHeight]
      .compactMap { properties?[$0] as? Int }
    let side = min(longestSide, pixels.max() ?? longestSide)
    return CGImageSourceCreateThumbnailAtIndex(
      source, 0,
      [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: side,
      ] as CFDictionary)
  }

  private static func encode(_ image: CGImage) -> Data? {
    let output = NSMutableData()
    guard
      let destination = CGImageDestinationCreateWithData(
        output as CFMutableData, UTType.png.identifier as CFString, 1, nil)
    else { return nil }
    CGImageDestinationAddImage(destination, image, nil)
    return CGImageDestinationFinalize(destination) ? output as Data : nil
  }
}

extension AvatarPicture {
  /// The picture as an image to draw, no larger than `longestSide`.
  public func face(longestSide: Int) -> CGImage? {
    guard let source = CGImageSourceCreateWithData(png as CFData, nil) else { return nil }
    return Self.thumbnail(of: source, longestSide: longestSide)
  }
}
