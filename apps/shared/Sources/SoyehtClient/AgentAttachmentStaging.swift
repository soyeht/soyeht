import Foundation
import ImageIO
import SoyehtProtocol
import UniformTypeIdentifiers

/// Turns picked, dropped and pasted content into attachment drafts. Images are
/// prepared so the agent can see them: a type the agents do not accept inline,
/// such as TIFF or HEIC, or an image too large for one ACP message, is re-encoded
/// as PNG or JPEG. Other files are linked on the engine's Mac, or sent as bytes
/// from a paired device.
public enum AgentAttachmentStaging {
  /// Image types every pinned agent takes inline, from the contract.
  static let inlineImageTypes = ClientPolicy.inlineImageTypes.compactMap { UTType(mimeType: $0) }
  /// Providers downscale larger images anyway, and the limit keeps an image
  /// inside the one-line ACP message once encoded as base64.
  static let maximumImagePixels = 2_048
  static let maximumImageBytes = 700 * 1_024
  /// Maximum decoded pixel count (width × height) read from an image header before decoding.
  static let maximumDecodePixels = 50_000_000
  static let thumbnailPixels = 160
  static let fallbackImageName = "Pasted image"
  /// The longest sides an image is scaled to, the largest that fits first.
  static let scalePixels = [maximumImagePixels, 1_600, 1_280, 1_024, 768]
  /// The JPEG qualities tried at each scale, the best first.
  static let jpegQualities = [0.85, 0.7, 0.55, 0.4]
  /// The preview's longest side and JPEG quality, tried in turn until one fits the budget.
  static let thumbnailAttempts = [(thumbnailPixels, 0.7), (thumbnailPixels, 0.45), (96, 0.45)]

  /// Whether an image goes to the agent as it is: a type every agent takes inline, small enough
  /// in bytes and in pixels.
  static func keepsOriginal(type: UTType, byteCount: Int, width: Int, height: Int) -> Bool {
    inlineImageTypes.contains(type) && byteCount <= maximumImageBytes
      && max(width, height) <= maximumImagePixels
  }

  /// The name an image is attached under: its own name without the extension, or
  /// "Pasted image", with the extension of the type it is sent as.
  static func imageFileName(_ name: String?, type: UTType) -> String {
    let base = (name.map { ($0 as NSString).deletingPathExtension } ?? "").trimmingCharacters(
      in: .whitespacesAndNewlines)
    return "\(base.isEmpty ? fallbackImageName : base).\(type.preferredFilenameExtension ?? "png")"
  }

  public static func kind(of type: UTType) -> PromptAttachmentKind {
    if type.conforms(to: .image) { return .image }
    if type.conforms(to: .audio) {
      return type.preferredMIMEType?.hasPrefix("audio/") == true ? .audio : .file
    }
    if type.conforms(to: .text) { return .text }
    return .file
  }

  static func mimeType(of type: UTType, kind: PromptAttachmentKind) -> String {
    type.preferredMIMEType ?? (kind == .text ? "text/plain" : "application/octet-stream")
  }

  /// A file picked or dropped. Images are always sent as prepared bytes; another
  /// file is linked in place when this client runs on the engine's Mac.
  public static func file(at url: URL, linkHostFiles: Bool) throws(AgentAttachmentRejection)
    -> AgentAttachmentDraft
  {
    let accessed = (url as NSURL).filePathURL ?? url
    let name = accessed.lastPathComponent
    let scoped = accessed.startAccessingSecurityScopedResource()
    defer { if scoped { accessed.stopAccessingSecurityScopedResource() } }
    var resolved = accessed.resolvingSymlinksInPath()
    var values = try resourceValues(at: resolved, name: name)
    #if os(macOS)
      if values.isAliasFile == true, values.isSymbolicLink != true {
        do {
          resolved = try URL(
            resolvingAliasFileAt: resolved, options: [.withoutUI, .withoutMounting]
          ).resolvingSymlinksInPath()
        } catch {
          throw .unreadable(name: name)
        }
        values = try resourceValues(at: resolved, name: name)
      }
    #endif
    if values.isDirectory == true { throw .folder(name: name) }
    // Never open a pipe, socket or device: check that it is a regular file first.
    guard values.isRegularFile == true else { throw .unreadable(name: name) }
    let type = values.contentType ?? UTType(filenameExtension: resolved.pathExtension) ?? .data
    let size = values.fileSize ?? 0
    guard size > 0 else { throw .empty(name: name) }
    let handle: FileHandle
    do {
      handle = try FileHandle(forReadingFrom: resolved)
    } catch {
      throw .unreadable(name: name)
    }
    defer {
      // ignored: closing a read-only handle after staging cannot affect the result.
      try? handle.close()
    }
    var kind = kind(of: type)
    if kind == .image {
      if let draft = try prepareImageFile(at: resolved, handle: handle, size: size, name: name) {
        return draft
      }
      // A file named as an image that cannot be decoded goes as an ordinary file.
      kind = .file
    }
    if linkHostFiles {
      return AgentAttachmentDraft(
        kind: kind, name: name, mimeType: mimeType(of: type, kind: kind), byteCount: size,
        source: .hostFile(resolved.standardizedFileURL.path))
    }
    guard size <= ProtocolLimits.promptAttachmentBytes else { throw .tooLarge(name: name) }
    let data = try readWithinLimit(from: handle, name: name)
    guard !data.isEmpty else { throw .empty(name: name) }
    return plain(data, name: name, type: type, kind: kind)
  }

  private static func resourceValues(at url: URL, name: String)
    throws(AgentAttachmentRejection) -> URLResourceValues
  {
    do {
      return try url.resourceValues(forKeys: [
        .isDirectoryKey, .isRegularFileKey, .isAliasFileKey, .isSymbolicLinkKey,
        .fileSizeKey, .contentTypeKey,
      ])
    } catch {
      throw .unreadable(name: name)
    }
  }

  private static func plain(_ data: Data, name: String, type: UTType, kind: PromptAttachmentKind)
    -> AgentAttachmentDraft
  {
    AgentAttachmentDraft(
      kind: kind, name: name, mimeType: mimeType(of: type, kind: kind), byteCount: data.count,
      source: .bytes(data))
  }

  /// Bytes with a known type, such as a file a device app provides by value.
  public static func bytes(_ data: Data, name: String, type: UTType)
    throws(AgentAttachmentRejection) -> AgentAttachmentDraft
  {
    var kind = kind(of: type)
    if kind == .image {
      if let draft = try prepareImageData(data, name: name) { return draft }
      kind = .file
    }
    return plain(data, name: name, type: type, kind: kind)
  }

  /// An image from the pasteboard or the photo library, prepared for the agent with a thumbnail.
  static func stageImage(_ data: Data, name: String?) throws(AgentAttachmentRejection)
    -> AgentAttachmentDraft
  {
    guard let draft = try prepareImageData(data, name: name) else {
      throw .unreadable(name: name ?? fallbackImageName)
    }
    return draft
  }

  /// Nil when the bytes are not an image that can be read.
  static func prepareImageData(_ data: Data, name: String?) throws(AgentAttachmentRejection)
    -> AgentAttachmentDraft?
  {
    try prepared(CGImageSourceCreateWithData(data as CFData, nil), original: data, name: name)
  }

  private static func prepareImageFile(
    at url: URL, handle: FileHandle, size: Int, name: String
  ) throws(AgentAttachmentRejection) -> AgentAttachmentDraft? {
    if size <= maximumImageBytes {
      let data: Data
      do {
        data = try handle.read(upToCount: maximumImageBytes + 1) ?? Data()
        try handle.seek(toOffset: 0)
      } catch {
        throw .unreadable(name: name)
      }
      if data.count <= maximumImageBytes { return try prepareImageData(data, name: name) }
    }
    return try prepared(CGImageSourceCreateWithURL(url as CFURL, nil), original: nil, name: name)
  }

  /// The image of `source`, as its `original` bytes when an agent takes them as they are. Its type
  /// is what the bytes say, not its name, and its pixels are counted before any is decoded.
  private static func prepared(_ source: CGImageSource?, original: Data?, name: String?)
    throws(AgentAttachmentRejection) -> AgentAttachmentDraft?
  {
    guard let source, CGImageSourceGetCount(source) > 0 else { return nil }
    let (width, height) = pixelDimensions(of: source)
    guard Int64(width) * Int64(height) <= Int64(maximumDecodePixels) else {
      throw .tooLarge(name: name ?? fallbackImageName)
    }
    let image: (Data, UTType)?
    if let original, let type = detectedType(of: source),
      keepsOriginal(type: type, byteCount: original.count, width: width, height: height),
      scaled(source, maximumPixels: thumbnailPixels) != nil
    {
      image = (original, type)
    } else {
      image = reencodedImage(source: source)
    }
    guard let (bytes, type) = image else { return nil }
    return AgentAttachmentDraft(
      kind: .image, name: imageFileName(name, type: type),
      mimeType: mimeType(of: type, kind: .image),
      byteCount: bytes.count, source: .bytes(bytes), thumbnail: thumbnail(source))
  }

  private static func detectedType(of source: CGImageSource) -> UTType? {
    (CGImageSourceGetType(source) as String?).flatMap(UTType.init)
  }

  private static func readWithinLimit(from handle: FileHandle, name: String)
    throws(AgentAttachmentRejection) -> Data
  {
    let limit = ProtocolLimits.promptAttachmentBytes
    let data: Data
    do {
      data = try handle.read(upToCount: limit + 1) ?? Data()
    } catch {
      throw .unreadable(name: name)
    }
    guard data.count <= limit else { throw .tooLarge(name: name) }
    return data
  }

  private static func pixelDimensions(of source: CGImageSource) -> (Int, Int) {
    let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
    let width = properties?[kCGImagePropertyPixelWidth] as? Int ?? 0
    let height = properties?[kCGImagePropertyPixelHeight] as? Int ?? 0
    return (width, height)
  }

  private static func reencodedImage(source: CGImageSource) -> (Data, UTType)? {
    var smallest: Data?
    for pixels in scalePixels {
      guard let image = scaled(source, maximumPixels: pixels) else { return nil }
      let opaque = [.none, .noneSkipFirst, .noneSkipLast].contains(image.alphaInfo)
      if !opaque, let png = encoded(image, as: .png), png.count <= maximumImageBytes {
        return (png, .png)
      }
      for quality in jpegQualities {
        let jpeg = encoded(image, as: .jpeg, quality: quality)
        if let jpeg, jpeg.count <= maximumImageBytes { return (jpeg, .jpeg) }
        smallest = jpeg ?? smallest
      }
    }
    // Still large: the engine links it instead of sending it inline.
    return smallest.map { ($0, .jpeg) }
  }

  /// A preview within the protocol's thumbnail budget, or nil.
  static func thumbnail(_ source: CGImageSource) -> Data? {
    for (pixels, quality) in thumbnailAttempts {
      if let image = scaled(source, maximumPixels: pixels),
        let jpeg = encoded(image, as: .jpeg, quality: quality),
        jpeg.count <= ProtocolLimits.promptAttachmentThumbnailBytes
      {
        return jpeg
      }
    }
    return nil
  }

  private static func scaled(_ source: CGImageSource, maximumPixels: Int) -> CGImage? {
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: maximumPixels,
    ]
    return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
  }

  private static func encoded(_ image: CGImage, as type: UTType, quality: Double = 1) -> Data? {
    let output = NSMutableData()
    guard
      let destination = CGImageDestinationCreateWithData(
        output, type.identifier as CFString, 1, nil)
    else { return nil }
    let options = [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary
    CGImageDestinationAddImage(destination, image, options)
    return CGImageDestinationFinalize(destination) ? output as Data : nil
  }
}
