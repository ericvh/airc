import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

/// A file ready to send.
struct OutgoingFile: Sendable {
    /// The largest attachment AiRC accepts.
    static let limit = 4 * 1024 * 1024

    let data: Data
    let mediaType: String
    let name: String

    private static func tooLarge() -> AircError {
        AircError(code: "too_large", message: "files can be up to 4 MB", retryable: false)
    }

    /// A picture from the photo library, redrawn: the original may state
    /// where it was taken.
    static func photo(_ data: Data) throws -> OutgoingFile {
        guard let image = Pictures.thumbnail(data, side: 2048) else {
            throw AircError(code: "image", message: "this picture cannot be read", retryable: false)
        }
        for quality in [0.85, 0.6, 0.4] {
            if let jpeg = image.jpegData(compressionQuality: quality), jpeg.count <= limit {
                return OutgoingFile(data: jpeg, mediaType: "image/jpeg", name: "Photo.jpg")
            }
        }
        throw tooLarge()
    }

    static func file(at url: URL) throws -> OutgoingFile {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let values = try url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
        guard values.fileSize ?? 0 <= limit else { throw tooLarge() }
        let data = try Data(contentsOf: url)
        guard data.count <= limit else { throw tooLarge() }
        return OutgoingFile(
            data: data,
            mediaType: values.contentType?.preferredMIMEType ?? "application/octet-stream",
            name: url.lastPathComponent)
    }
}

enum Pictures {
    /// Decodes no more than `side` pixels, whatever size the file states.
    static func thumbnail(_ data: Data, side: Int) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
            .map(UIImage.init(cgImage:))
    }
}

enum Received {
    /// Writes a received attachment where the system can preview it. The
    /// name is another participant's text, so only its last component and
    /// no leading dot is used.
    static func write(_ data: Data, name: String?) throws -> URL {
        let directory = FileManager.default.temporaryDirectory
            .appending(path: UUID().uuidString, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let last = (name ?? "").split(whereSeparator: { "/\\:\0".contains($0) }).last.map(String.init)
        let safe = String((last ?? "").drop { $0 == "." }.suffix(120))
        let url = directory.appending(path: safe.isEmpty ? "Attachment" : safe)
        try data.write(to: url)
        return url
    }
}
