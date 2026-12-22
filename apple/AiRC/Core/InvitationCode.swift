import CoreImage.CIFilterBuiltins
import CryptoKit
import Foundation

/// An invitation as QR codes.
///
/// A compact invitation fits in one code, which holds its plain text. The
/// others are several thousand characters, more than a camera reads at once
/// from another screen, so they are cut into parts that take turns. Each part
/// is `AIRC1:<sum>:<index>:<count>:<text>`, with an index from 1, the
/// invitation in capitals, and the start of its SHA-256 as the sum.
enum InvitationCode {
    static let prefix = "invite:"
    /// How long each part is shown. Slower than three changes a second, the
    /// limit for people who are sensitive to flashing.
    static let interval: TimeInterval = 0.4

    private static let marker = "AIRC1"
    private static let longestPlain = 1024
    private static let partLength = 600
    fileprivate static let mostParts = 64

    /// The text of each code, or none if the invitation can't be written so.
    static func parts(of invitation: String) -> [String] {
        guard invitation.hasPrefix(prefix) else { return [] }
        if invitation.utf8.count <= longestPlain { return [invitation] }
        // Capitals take a denser code. The long forms are hexadecimal, so
        // reading can undo them.
        guard invitation == invitation.lowercased() else { return [] }
        let text = Array(invitation.uppercased())
        let count = (text.count + partLength - 1) / partLength
        guard count <= mostParts else { return [] }
        let sum = sum(of: invitation)
        return (0..<count).map { index in
            let part = text[(index * partLength)..<min((index + 1) * partLength, text.count)]
            return "\(marker):\(sum):\(index + 1):\(count):\(String(part))"
        }
    }

    /// The code for `text`, one pixel for each module.
    static func image(of text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "L"
        guard let output = filter.outputImage else { return nil }
        return CIContext().createCGImage(output, from: output.extent)
    }

    fileprivate static func sum(of invitation: String) -> String {
        SHA256.hash(data: Data(invitation.utf8)).prefix(6)
            .map { String(format: "%02X", $0) }.joined()
    }

    fileprivate static func part(from text: String) -> (sum: String, index: Int, count: Int, text: String)? {
        let fields = text.split(separator: ":", maxSplits: 4, omittingEmptySubsequences: false)
        guard fields.count == 5, fields[0] == marker, fields[1].count == 12, fields[4].count <= partLength,
            let index = Int(fields[2]), let count = Int(fields[3]),
            (2...mostParts).contains(count), (1...count).contains(index)
        else { return nil }
        return (String(fields[1]), index, count, String(fields[4]))
    }
}

/// Puts an invitation together from the codes that a camera reads.
struct InvitationReader {
    enum Outcome: Equatable {
        case invitation(String)
        /// A part was read, and others are missing.
        case partial(read: Int, of: Int)
        case unrelated
    }

    private var sum = ""
    private var count = 0
    private var parts: [Int: String] = [:]

    mutating func read(_ text: String) -> Outcome {
        if text.hasPrefix(InvitationCode.prefix) { return .invitation(text) }
        guard let part = InvitationCode.part(from: text) else { return .unrelated }
        if part.sum != sum || part.count != count {
            // The camera moved on to another invitation.
            (sum, count, parts) = (part.sum, part.count, [:])
        }
        parts[part.index] = part.text
        guard parts.count == count else { return .partial(read: parts.count, of: count) }
        let invitation = (1...count).compactMap { parts[$0] }.joined().lowercased()
        guard invitation.hasPrefix(InvitationCode.prefix), InvitationCode.sum(of: invitation) == sum else {
            self = InvitationReader()
            return .unrelated
        }
        return .invitation(invitation)
    }
}
