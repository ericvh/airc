import SwiftUI

struct ActivityList: View {
    @Environment(AppModel.self) private var app
    let open: (ConversationID) -> Void
    @State private var items: [ActivityItem] = []
    @State private var loaded = false

    var body: some View {
        List(items) { item in
            Button {
                Task {
                    await app.perform(Request("activity_read", ["event": item.id]))
                }
                open(ConversationID(channel: item.target.channel, sub: item.target.sub))
            } label: {
                HitRow(
                    hit: item.target, author: item.authorName, text: MessageText.preview(item.summary),
                    symbol: item.symbol, unread: item.unread)
            }
            .buttonStyle(.plain)
        }
        .overlay {
            if loaded, items.isEmpty {
                ContentUnavailableView(
                    "Nothing yet", systemImage: "bell",
                    description: Text("Mentions, replies, direct messages, and reactions appear here."))
            }
        }
        .navigationTitle("Activity")
        .task(id: app.generation) {
            let page: ActivityPage? = try? await app.call(Request("activity_list", ["limit": 50]))
            if let page { items = page.items }
            loaded = true
        }
    }
}

struct SearchView: View {
    @Environment(AppModel.self) private var app
    let open: (ConversationID) -> Void
    @State private var query = ""
    @State private var hits: [SearchHit] = []
    @State private var searched = ""

    var body: some View {
        List(hits) { hit in
            Button {
                open(ConversationID(channel: hit.channel, sub: hit.sub))
            } label: {
                HitRow(hit: hit, author: nil, text: MessageText.preview(hit.preview), symbol: nil, unread: false)
            }
            .buttonStyle(.plain)
        }
        .overlay {
            if !searched.isEmpty, hits.isEmpty {
                ContentUnavailableView.search(text: searched)
            } else if searched.isEmpty {
                ContentUnavailableView(
                    "Search messages", systemImage: "magnifyingglass",
                    description: Text("Finds messages stored on this device."))
            }
        }
        .navigationTitle("Search")
        .searchable(text: $query, prompt: "Messages")
        .task(id: query) {
            let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !words.isEmpty else {
                hits = []
                searched = ""
                return
            }
            do {
                try await Task.sleep(for: .milliseconds(250))
                let found: SearchResults = try await app.call(
                    Request("message_search", ["query": words, "limit": 50]))
                hits = found.items
                searched = words
            } catch {
                app.report(error)
            }
        }
    }
}

private struct HitRow: View {
    @Environment(AppModel.self) private var app
    let hit: SearchHit
    let author: String?
    let text: String
    let symbol: String?
    let unread: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Avatar(
                identity: hit.author, name: author ?? app.name(of: hit.author),
                isAgent: app.isAgent(hit.author))
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(verbatim: author ?? app.name(of: hit.author)).font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(Timestamp.short(hit.date)).font(.caption).foregroundStyle(.secondary)
                }
                Text(verbatim: text).lineLimit(3)
                HStack(spacing: 4) {
                    if let symbol { Image(systemName: symbol) }
                    Text(verbatim: hit.subPath ?? app.title(of: ConversationID(channel: hit.channel)))
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }
            if unread {
                Circle()
                    .fill(Color.brand)
                    .frame(width: 8, height: 8)
                    .padding(.top, 6)
                    .accessibilityLabel("Unread")
            }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }
}
