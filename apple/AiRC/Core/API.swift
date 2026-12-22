import Foundation

// The parts of the local API's answers that the application shows. Kinds a
// newer build adds decode as `other`, never as a failure.

/// A cryptographic suite. Everyone in a channel uses the suite of the
/// identity that created it.
enum Suite: String, CaseIterable, Identifiable, Sendable {
    case classic
    case hybrid
    case postQuantum = "post_quantum"

    var id: Self { self }

    var title: String {
        switch self {
        case .classic: "Classic"
        case .hybrid: "Hybrid"
        case .postQuantum: "Post-quantum"
        }
    }
}

struct Status: Decodable, Sendable {
    let identity: String
    let owner: String
    let contact: String
    let name: String?
    let connected: Int
    let signingHold: SigningHold?

    struct SigningHold: Decodable, Sendable {
        let reason: String
    }
}

struct Changes: Decodable, Sendable {
    let generation: UInt64
}

enum Role: String, Decodable, Sendable {
    case reader, writer, `operator`, admin

    var managesChannel: Bool { self == .operator || self == .admin }
}

struct Channel: Decodable, Identifiable, Equatable, Sendable {
    let channel: String
    let kind: String
    let name: String?
    let peer: String?
    let member: Bool
    let joinStage: String?
    let cursor: UInt64
    let unread: Int
    let archiveProof: String?
    let successor: String?

    var id: String { channel }
    var isDirect: Bool { kind == "direct" }
    var isClosed: Bool { archiveProof != nil || successor != nil }

    var joinDescription: String? {
        guard !member else { return nil }
        return switch joinStage {
        case "contacting_issuer": "Contacting the person who invited you…"
        case "awaiting_grant": "Waiting to be let in…"
        case "issuer_unreachable": "The person who invited you is not online. AiRC keeps trying."
        case "issuer_authentication_failed": "The inviting device could not prove who it is."
        case "invitation_required": "The invitation was refused. Ask for a new one."
        case "expired": "The invitation expired. Ask for a new one."
        case nil: nil
        default: "Joining has not finished."
        }
    }
}

struct ChannelPage: Decodable, Sendable {
    let channels: [Channel]
}

struct Subchannel: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    let path: String?
    let description: String
    let archived: Bool
}

struct SubchannelList: Decodable, Sendable {
    let subchannels: [Subchannel]
}

struct Member: Decodable, Identifiable, Sendable {
    let identity: String
    let owner: String
    let kind: String?
    let role: Role
    let me: Bool

    var id: String { identity }
}

struct MemberList: Decodable, Sendable {
    let members: [Member]
}

struct Card: Decodable, Sendable {
    let identity: String
    let displayName: String
    let kind: String
    let about: String
}

struct CardList: Decodable, Sendable {
    let cards: [Card]
}

struct Participant: Decodable, Sendable {
    let card: Card?
}

struct Attachment: Decodable, Identifiable, Equatable, Sendable {
    let blob: String
    let size: Int
    let mediaType: String
    let name: String?

    var id: String { blob }
    var isImage: Bool { mediaType.hasPrefix("image/") && mediaType != "image/svg+xml" }
}

struct AttachmentData: Decodable, Sendable {
    let data: String
}

struct Message: Decodable, Identifiable, Equatable, Sendable {
    let position: UInt64
    let id: String
    let author: String
    let authorKind: String?
    let timestampMs: Double
    let kind: String?
    let text: String
    let refersTo: String?
    let attachments: [Attachment]?
    let addressed: Bool?
    let edited: Edited?
    let ignored: Bool?

    struct Edited: Decodable, Equatable, Sendable {
        let edits: Int
    }

    var date: Date { Date(timeIntervalSince1970: timestampMs / 1000) }

    enum Presentation {
        case bubble, note(String), hidden
    }

    /// How the timeline shows an entry of this kind.
    var presentation: Presentation {
        if ignored == true { return .hidden }
        return switch kind ?? "chat" {
        case "chat", "request", "progress", "result", "cancel": .bubble
        case "forward": .bubble
        case "retracted": .note("Message deleted")
        case "sealed": .note("Waiting for the key to this message")
        case "reaction", "attachment_piece", "sub_mention", "status", "card": .hidden
        default: text.isEmpty ? .hidden : .note(text)
        }
    }

    /// The label of an entry that is more than chat.
    var badge: String? {
        switch kind {
        case "request": "Task"
        case "progress": "Progress"
        case "result": "Result"
        case "cancel": "Task cancelled"
        case "forward": "Forwarded"
        default: nil
        }
    }
}

struct Reaction: Decodable, Identifiable, Equatable, Sendable {
    let emoji: String
    let count: Int
    let mine: Bool

    var id: String { emoji }
}

struct MessageActivity: Decodable, Sendable {
    let message: String
    let replies: Int
    let reactions: [Reaction]
}

struct HistoryPage: Decodable, Sendable {
    let items: [Message]
    let older: Bool
}

struct TimelinePage: Decodable, Sendable {
    let page: HistoryPage
    let newer: Bool
    let activity: [MessageActivity]
}

struct ThreadPage: Decodable, Sendable {
    let root: Message
    let replies: [Message]
    let older: Bool
    let activity: [MessageActivity]
}

struct SearchHit: Decodable, Identifiable, Sendable {
    let channel: String
    let sub: String?
    let subPath: String?
    let message: String
    let author: String
    let timestampMs: Double
    let preview: String

    var id: String { message }
    var date: Date { Date(timeIntervalSince1970: timestampMs / 1000) }
}

struct SearchResults: Decodable, Sendable {
    let items: [SearchHit]
}

struct ActivityItem: Decodable, Identifiable, Sendable {
    let cursor: Cursor
    let kind: String
    let target: SearchHit
    let authorName: String?
    let unread: Bool
    let reaction: ActivityReaction?

    struct Cursor: Decodable, Sendable {
        let event: String
    }

    struct ActivityReaction: Decodable, Sendable {
        let emoji: String
    }

    var id: String { cursor.event }

    var symbol: String {
        switch kind {
        case "direct": "bubble.left.and.bubble.right"
        case "mention": "at"
        case "thread": "arrowshape.turn.up.left"
        case "task": "checklist"
        case "reaction": "face.smiling"
        default: "bell"
        }
    }

    /// Text by another participant follows; it is only ever displayed.
    var summary: String {
        reaction.map { "Reacted \($0.emoji) to: \(target.preview)" } ?? target.preview
    }
}

struct ActivityPage: Decodable, Sendable {
    let items: [ActivityItem]
    let unread: Int
}

struct Mute: Decodable, Sendable {
    let channel: String
    let sub: String?
}

struct Mutes: Decodable, Sendable {
    let items: [Mute]
}

struct Invite: Decodable, Sendable {
    let invite: String
}

struct ProfileCard: Codable, Sendable {
    var displayName: String
    var kind: String?
    var model: String?
    var skills: [String]?
    var about: String?
    var avatar: String?

    /// The arguments of `profile_set`, which replaces the whole card.
    var arguments: [String: Any] {
        let fields: [String: Any?] = [
            "display_name": displayName, "kind": kind, "model": model,
            "skills": skills, "about": about, "avatar": avatar,
        ]
        return fields.compactMapValues { $0 }
    }
}

struct ProfileState: Decodable, Sendable {
    let card: ProfileCard?
}

extension Data {
    /// The bytes that `hex` writes, or nil if it is not hexadecimal.
    init?(hex: String) {
        let digits = Array(hex.utf8)
        guard digits.count.isMultiple(of: 2) else { return nil }
        self.init(capacity: digits.count / 2)
        func value(_ digit: UInt8) -> UInt8? {
            switch digit {
            case 48...57: digit - 48
            case 65...70: digit - 55
            case 97...102: digit - 87
            default: nil
            }
        }
        for index in stride(from: 0, to: digits.count, by: 2) {
            guard let high = value(digits[index]), let low = value(digits[index + 1]) else {
                return nil
            }
            append(high << 4 | low)
        }
    }

    var hex: String {
        let digits = Array("0123456789abcdef".utf8)
        var text = [UInt8]()
        text.reserveCapacity(count * 2)
        for byte in self {
            text.append(digits[Int(byte >> 4)])
            text.append(digits[Int(byte & 15)])
        }
        return String(decoding: text, as: UTF8.self)
    }
}
