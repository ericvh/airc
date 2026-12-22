import QuickLook
import SwiftUI
import UIKit

struct MessageRow: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let message: Message
    let startsGroup: Bool
    let openThread: ((Message) -> Void)?
    let edit: (Message) -> Void

    @State private var confirmsDelete = false

    private static let quick = ["👍", "❤️", "😂", "🎉", "👀", "✅"]

    private var activity: MessageActivity? { conversation.activity[message.id] }
    private var isMine: Bool { message.author == app.me }
    /// What the owner states, or else what the participant's card claims.
    private var isAgent: Bool {
        message.authorKind.map { $0 == "agent" } ?? app.isAgent(message.author)
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Group {
                if startsGroup {
                    Avatar(
                        identity: message.author, name: app.name(of: message.author),
                        isAgent: isAgent)
                } else {
                    Color.clear.frame(height: 1)
                }
            }
            .frame(width: 36)
            VStack(alignment: .leading, spacing: 4) {
                if startsGroup { header }
                if let badge = message.badge {
                    Text(badge)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color.brand)
                }
                if !message.text.isEmpty { MessageText(text: message.text) }
                ForEach(message.attachments ?? []) { attachment in
                    AttachmentView(
                        conversation: conversation, message: message, attachment: attachment)
                }
                if message.edited != nil {
                    Text("Edited").font(.caption2).foregroundStyle(.secondary)
                }
                reactions
                replies
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.top, startsGroup ? 10 : 3)
        .padding(.bottom, 1)
        .padding(.horizontal, 6)
        .background(
            message.addressed == true ? Color.brand.opacity(0.10) : .clear, in: .rect(cornerRadius: 10)
        )
        .contentShape(.rect)
        .contextMenu { menu }
        .confirmationDialog("Delete this message?", isPresented: $confirmsDelete) {
            Button("Delete", role: .destructive) {
                Task { await conversation.delete(message) }
            }
        } message: {
            Text("It disappears for everyone who has not copied it.")
        }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(verbatim: app.name(of: message.author)).font(.subheadline.weight(.semibold))
            if isAgent {
                Text("Agent")
                    .font(.caption2.weight(.medium))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .background(.quaternary, in: .capsule)
            }
            Text(message.date, format: .dateTime.hour().minute())
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var reactions: some View {
        if let found = activity?.reactions, !found.isEmpty {
            HStack(spacing: 6) {
                ForEach(found.prefix(8)) { reaction in
                    Button {
                        react(reaction.emoji)
                    } label: {
                        Text(verbatim: "\(reaction.emoji) \(reaction.count)")
                            .font(.caption)
                            .monospacedDigit()
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(
                                reaction.mine ? Color.brand.opacity(0.25) : Color.secondary.opacity(0.15),
                                in: .capsule)
                    }
                    .buttonStyle(.plain)
                    .highlightsOnHover()
                    .accessibilityLabel("\(reaction.emoji), \(reaction.count)")
                    .accessibilityAddTraits(reaction.mine ? .isSelected : [])
                }
            }
        }
    }

    @ViewBuilder
    private var replies: some View {
        if let openThread, let count = activity?.replies, count > 0 {
            Button(count == 1 ? "1 reply" : "\(count) replies", systemImage: "arrowshape.turn.up.left") {
                openThread(message)
            }
            .font(.caption.weight(.semibold))
            .buttonStyle(.borderless)
        }
    }

    @ViewBuilder
    private var menu: some View {
        if conversation.canWrite {
            ControlGroup {
                ForEach(Self.quick, id: \.self) { emoji in
                    Button(emoji) { react(emoji) }
                }
            }
            .controlGroupStyle(.palette)
            if let openThread {
                Button("Reply in Thread", systemImage: "arrowshape.turn.up.left") {
                    openThread(message)
                }
            }
        }
        Button("Copy Text", systemImage: "doc.on.doc") {
            UIPasteboard.general.string = message.text
        }
        if conversation.canWrite, conversation.canEdit(message) {
            Button("Edit", systemImage: "pencil") { edit(message) }
        }
        if conversation.canWrite, isMine {
            Button("Delete", systemImage: "trash", role: .destructive) { confirmsDelete = true }
        }
    }

    private func react(_ emoji: String) {
        Task { await conversation.react(emoji, to: message) }
    }
}

/// A message's Markdown. The text is another participant's: only web links
/// can be opened, and nothing it names is loaded.
struct MessageText: View {
    let text: String

    private struct Block: Identifiable {
        let id: Int
        let text: String
        let isCode: Bool
    }

    private var blocks: [Block] {
        var blocks: [Block] = []
        var lines: [Substring] = []
        var isCode = false
        func finish() {
            let text = lines.joined(separator: "\n")
            if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                blocks.append(Block(id: blocks.count, text: text, isCode: isCode))
            }
            lines = []
        }
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                finish()
                isCode.toggle()
            } else {
                lines.append(line)
            }
        }
        finish()
        return blocks
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(blocks) { block in
                if block.isCode {
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(verbatim: block.text)
                            .font(.callout.monospaced())
                            .textSelection(.enabled)
                            // Otherwise the scroll view offers the height
                            // of one line, and the rest is cut off.
                            .fixedSize()
                            .padding(10)
                    }
                    .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 8))
                } else {
                    Text(Self.formatted(block.text))
                        .textSelection(.enabled)
                }
            }
        }
        .environment(
            \.openURL,
            OpenURLAction { url in
                ["http", "https"].contains(url.scheme?.lowercased()) ? .systemAction : .discarded
            })
    }

    /// The text on one line without its Markdown, for lists.
    static func preview(_ text: String) -> String {
        let lines = text.split(separator: "\n").filter {
            !$0.trimmingCharacters(in: .whitespaces).hasPrefix("```")
        }
        return String(formatted(lines.joined(separator: " ")).characters)
    }

    private static func formatted(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace,
            failurePolicy: .returnPartiallyParsedIfPossible)
        return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    }
}

private struct AttachmentView: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let message: Message
    let attachment: Attachment

    @State private var picture: UIImage?
    @State private var preview: URL?
    @State private var loading = false

    var body: some View {
        Button(action: open) {
            if let picture {
                Image(uiImage: picture)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: 320, maxHeight: 320, alignment: .leading)
                    .clipShape(.rect(cornerRadius: 12))
            } else {
                HStack {
                    Image(systemName: attachment.isImage ? "photo" : "doc")
                    VStack(alignment: .leading) {
                        Text(verbatim: attachment.name ?? "Attachment")
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Text(Int64(attachment.size), format: .byteCount(style: .file))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    if loading { ProgressView().padding(.leading, 4) }
                }
                .padding(10)
                .background(.quaternary.opacity(0.5), in: .rect(cornerRadius: 10))
            }
        }
        .buttonStyle(.plain)
        .highlightsOnHover()
        .accessibilityLabel(Text(verbatim: attachment.name ?? "Attachment"))
        .quickLookPreview($preview)
        .task(id: attachment.blob) {
            guard attachment.isImage, picture == nil,
                let data = try? await conversation.data(of: attachment, in: message)
            else { return }
            picture = Pictures.thumbnail(data, side: 960)
        }
    }

    private func open() {
        guard !loading else { return }
        loading = true
        Task {
            defer { loading = false }
            do {
                let data = try await conversation.data(of: attachment, in: message)
                preview = try Received.write(data, name: attachment.name)
            } catch {
                app.report(error)
            }
        }
    }
}
