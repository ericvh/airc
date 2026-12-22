import Foundation
import Observation

/// One open conversation or thread and what was read of it.
@MainActor
@Observable
final class Conversation {
    let id: ConversationID
    /// The first message of the thread shown, or nil for the main timeline.
    let root: String?

    private(set) var messages: [Message] = []
    private(set) var activity: [String: MessageActivity] = [:]
    private(set) var members: [Member] = []
    private(set) var hasOlder = false
    private(set) var loaded = false
    private(set) var sending = false
    var draft = ""

    private let app: AppModel
    private var loadingOlder = false
    private var markedRead: UInt64 = 0

    init(_ id: ConversationID, root: String? = nil, app: AppModel) {
        self.id = id
        self.root = root
        self.app = app
    }

    var myRole: Role? { members.first(where: \.me)?.role }

    var canWrite: Bool {
        guard let channel = app.channel(id.channel), channel.member, !channel.isClosed else {
            return false
        }
        return myRole != .reader
    }

    func reload() async {
        do {
            // Everything shown is read again, since edits, deletions, and
            // reactions change earlier messages.
            let limit = min(max(messages.count + 10, 50), 100)
            let page = try await page(before: nil, limit: limit)
            if let oldest = page.messages.first?.position,
                let first = messages.first?.position, first < oldest
            {
                let kept = messages.filter { $0.position < oldest && $0.id != root }
                merge(page, keeping: kept)
            } else {
                merge(page, keeping: [])
                hasOlder = page.older
            }
            let list: MemberList = try await app.call(
                Request("channel_members", ["channel": id.channel]))
            members = list.members
            loaded = true
        } catch {
            if !loaded { app.report(error) }
        }
    }

    func loadOlder() async {
        let first = messages.first { $0.id != root }
        guard hasOlder, !loadingOlder, let first else { return }
        loadingOlder = true
        defer { loadingOlder = false }
        do {
            let page = try await page(before: first.position, limit: 50)
            merge(page, keeping: messages.filter { $0.id != root })
            hasOlder = page.older
        } catch {
            app.report(error)
        }
    }

    private struct Page {
        var root: Message?
        var messages: [Message]
        var older: Bool
        var activity: [MessageActivity]
    }

    private func page(before: UInt64?, limit: Int) async throws -> Page {
        if let root {
            let page: ThreadPage = try await app.call(
                Request(
                    "message_thread",
                    ["channel": id.channel, "message": root, "before": before, "limit": limit]))
            return Page(
                root: page.root, messages: page.replies, older: page.older, activity: page.activity)
        }
        let page: TimelinePage = try await app.call(
            Request(
                "message_timeline",
                ["channel": id.channel, "sub": id.sub, "before": before, "limit": limit]))
        return Page(messages: page.page.items, older: page.page.older, activity: page.activity)
    }

    private func merge(_ page: Page, keeping kept: [Message]) {
        let fresh = Set(page.messages.map(\.id))
        let all = kept.filter { !fresh.contains($0.id) } + page.messages
        messages = (page.root.map { [$0] } ?? []) + all.sorted { $0.position < $1.position }
        for item in page.activity { activity[item.message] = item }
    }

    /// Moves the read cursor to the newest message shown.
    func markRead() async {
        guard root == nil, let last = messages.last else { return }
        let cursor = id.sub == nil ? app.channel(id.channel)?.cursor ?? 0 : 0
        guard last.position > max(cursor, markedRead) else { return }
        markedRead = last.position
        let ack = Request(
            "message_ack", ["channel": id.channel, "sub": id.sub, "position": last.position])
        _ = try? await app.call(ack, as: Ignored.self)
    }

    func send() async {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !sending else { return }
        sending = true
        defer { sending = false }
        let sent = await app.perform(
            Request(
                "message_send",
                [
                    "channel": id.channel, "sub": id.sub, "text": text,
                    "mentions": app.mentions(in: text, among: members), "reply_to": root,
                ]))
        guard sent else { return }
        draft = ""
        await reload()
    }

    func attach(_ file: OutgoingFile) async {
        guard !sending else { return }
        sending = true
        defer { sending = false }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let sent = await app.perform(
            Request(
                "message_attach",
                [
                    "channel": id.channel, "sub": id.sub, "text": text, "reply_to": root,
                    "data": file.data.hex, "media_type": file.mediaType, "name": file.name,
                ]))
        guard sent else { return }
        draft = ""
        await reload()
    }

    func react(_ emoji: String, to message: Message) async {
        let mine = activity[message.id]?.reactions.first { $0.emoji == emoji }?.mine ?? false
        await app.perform(
            Request(
                "message_react",
                ["channel": id.channel, "message": message.id, "emoji": emoji, "active": !mine]))
        await reload()
    }

    /// Authors may edit for five minutes.
    func canEdit(_ message: Message) -> Bool {
        message.author == app.me && message.badge == nil
            && message.date.timeIntervalSinceNow > -300
    }

    func edit(_ message: Message, to text: String) async {
        await app.perform(
            Request(
                "message_edit",
                [
                    "channel": id.channel, "message": message.id, "text": text,
                    "mentions": app.mentions(in: text, among: members),
                ]))
        await reload()
    }

    func delete(_ message: Message) async {
        await app.perform(
            Request("message_retract", ["channel": id.channel, "message": message.id]))
        await reload()
    }

    func data(of attachment: Attachment, in message: Message) async throws -> Data {
        let found: AttachmentData = try await app.call(
            Request(
                "attachment_get",
                [
                    "channel": id.channel, "message": message.id, "blob": attachment.blob,
                    "wait_ms": 20_000,
                ]))
        guard let data = Data(hex: found.data) else {
            throw AircError(code: "protocol", message: "unexpected attachment", retryable: false)
        }
        return data
    }
}
