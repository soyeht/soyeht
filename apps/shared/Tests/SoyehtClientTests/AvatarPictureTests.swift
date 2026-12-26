import CoreGraphics
import Foundation
import ImageIO
import SoyehtProtocol
import Testing
import UniformTypeIdentifiers

@testable import SoyehtClient

/// A picture of `width` by `height` in the given format, drawn by the system.
func encodedImage(
  width: Int, height: Int, as type: UTType = .png, orientation: CGImagePropertyOrientation? = nil
) -> Data {
  let context = CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
    space: CGColorSpaceCreateDeviceRGB(),
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
  context.setFillColor(CGColor(red: 0.8, green: 0.5, blue: 0.3, alpha: 1))
  context.fill(CGRect(x: 0, y: 0, width: width, height: height))
  let output = NSMutableData()
  let destination = CGImageDestinationCreateWithData(
    output as CFMutableData, type.identifier as CFString, 1, nil)!
  let properties = orientation.map { [kCGImagePropertyOrientation: $0.rawValue] as CFDictionary }
  CGImageDestinationAddImage(destination, context.makeImage()!, properties)
  CGImageDestinationFinalize(destination)
  return output as Data
}

@Test func aPNGTheEngineTakesIsKeptAsItIs() throws {
  let png = encodedImage(width: 64, height: 48)
  let picture = try AvatarPicture.prepare(from: png)
  #expect(picture.png == png)
  #expect((picture.width, picture.height) == (64, 48))
}

@Test func aPNGTurnedByMetadataIsStoredUpright() throws {
  let rotated = encodedImage(width: 64, height: 48, orientation: .right)
  #expect(AvatarPicture.acceptedPNGSize(rotated)! == (64, 48))
  let picture = try AvatarPicture.prepare(from: rotated)
  #expect(picture.png != rotated)
  #expect((picture.width, picture.height) == (48, 64))
  #expect(AvatarPicture.acceptedPNGSize(picture.png)! == (48, 64))
}

@Test func aJPEGBecomesAPNGTheEngineTakes() throws {
  let jpeg = encodedImage(width: 40, height: 30, as: .jpeg)
  let picture = try AvatarPicture.prepare(from: jpeg)
  #expect(picture.png != jpeg)
  #expect(AvatarPicture.acceptedPNGSize(picture.png)! == (40, 30))
}

@Test func aPictureOverTheDimensionLimitIsShrunkToIt() throws {
  let wide = encodedImage(width: ProtocolLimits.avatarPictureDimension + 100, height: 20)
  #expect(AvatarPicture.acceptedPNGSize(wide) == nil)
  let picture = try AvatarPicture.prepare(from: wide)
  #expect(picture.width == ProtocolLimits.avatarPictureDimension)
  #expect((1...20).contains(picture.height))
  #expect(AvatarPicture.acceptedPNGSize(picture.png) != nil)
}

@Test func theEnginesHeaderRuleIsTheClientsRule() {
  let png = encodedImage(width: 8, height: 8)
  #expect(AvatarPicture.acceptedPNGSize(png)! == (8, 8))
  #expect(AvatarPicture.acceptedPNGSize(Data(png.prefix(23))) == nil)
  var zeroWidth = png
  zeroWidth.replaceSubrange(16..<20, with: [0, 0, 0, 0])
  #expect(AvatarPicture.acceptedPNGSize(zeroWidth) == nil)
  var notHeader = png
  notHeader.replaceSubrange(12..<16, with: Array("IDAT".utf8))
  #expect(AvatarPicture.acceptedPNGSize(notHeader) == nil)
}

@Test func aFileThatIsNotAPictureOrIsFarTooLargeIsRefusedWithAReason() {
  #expect(throws: AvatarPictureFailure.unreadable) {
    try AvatarPicture.prepare(from: Data("not a picture".utf8))
  }
  #expect(throws: AvatarPictureFailure.unreadable) { try AvatarPicture.prepare(from: Data()) }
  #expect(throws: AvatarPictureFailure.fileTooLarge) {
    try AvatarPicture.prepare(from: Data(count: AvatarPicture.maxFileBytes + 1))
  }
  for failure in [AvatarPictureFailure.unreadable, .fileTooLarge, .tooLarge] {
    #expect(!failure.message.isEmpty)
  }
}

@Test func aSmallCopyOfAKeptFaceIsDrawnFromTheCacheOfThisDevice() throws {
  let root = FileManager.default.temporaryDirectory.appending(path: "faces-\(UUID().uuidString)")
  defer { try? FileManager.default.removeItem(at: root) }
  let cache = AvatarPictureCache(root: root)
  let picture = try AvatarPicture.prepare(from: encodedImage(width: 600, height: 400))
  #expect(cache.face(for: "a1") == nil)
  try cache.keep(picture, for: "a1")
  let face = try #require(cache.face(for: "a1"))
  #expect(max(face.width, face.height) == AvatarPictureCache.longestSide)
  #expect(cache.face(for: "other") == nil)
}
