import SwiftUI

struct ChannelList: View {
    @Environment(AppModel.self) private var app
    @Environment(\.openWindow) private var openWindow
    @Environment(\.supportsMultipleWindows) private var supportsMultipleWindows
    var selection: Binding<ConversationID?>?
    /// Opens a pane from rows above the conversations, where the keyboard
    /// does not cover them. Nil where tabs do this.
    var show: ((Pane) -> Void)?
    /// Opens a conversation created or joined here.
    let open: (ConversationID) -> Void

    @State private var filter = ""
    @State private var sheet: NewConversation.Kind?

    init(
        selection: Binding<ConversationID?>? = nil, show: ((Pane) -> Void)? = nil,
        open: @escaping (ConversationID) -> Void
    ) {
        self.selection = selection
        self.show = show
        self.open = open
    }

    private func matching(_ choose: (Channel) -> Bool) -> [Channel] {
        app.channels
            .filter { choose($0) && (filter.isEmpty || app.title(of: $0).localizedStandardContains(filter)) }
            .sorted { app.title(of: $0).localizedStandardCompare(app.title(of: $1)) == .orderedAscending }
    }

    var body: some View {
        Group {
            // A list with a selection takes the taps on its links, so they
            // would not open anything on iPhone.
            if let selection {
                List(selection: selection) { sections }
            } else {
                List { sections }
            }
        }
        .searchable(text: $filter, prompt: "Filter")
        .overlay {
            if app.channels.isEmpty, show == nil { empty }
        }
        .navigationTitle("AiRC")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu("New", systemImage: "plus") {
                    Button("Join with an Invitation", systemImage: "ticket") { sheet = .join }
                    Button("New Channel", systemImage: "number") { sheet = .channel }
                    Button("New Direct Message", systemImage: "person") { sheet = .direct }
                }
            }
        }
        .sheet(item: $sheet) { kind in
            NewConversation(kind: kind) { id in
                sheet = nil
                open(id)
            }
            .reportsProblems(of: app)
        }
    }

    private var empty: some View {
        ContentUnavailableView {
            Label("No conversations yet", systemImage: "bubble.left.and.bubble.right")
        } description: {
            Text("Paste an invitation from someone, or start a channel and invite them.")
        } actions: {
            Button("Join with an Invitation") { sheet = .join }
                .mainAction()
            Button("New Channel") { sheet = .channel }
                .buttonStyle(.bordered)
        }
    }

    @ViewBuilder
    private var sections: some View {
        if let show {
            Section {
                ForEach(Pane.allCases) { pane in
                    Button {
                        show(pane)
                    } label: {
                        HStack {
                            Label(pane.title, systemImage: pane.symbol)
                            Spacer()
                            if pane == .activity { CountBadge(count: app.unreadActivity) }
                        }
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        // Below the panes, not over them.
        if app.channels.isEmpty, show != nil {
            Section { empty }
                .listRowBackground(Color.clear)
        }
        section("Channels", matching { !$0.isDirect && !$0.isClosed })
        section("Direct Messages", matching(\.isDirect))
        section("Archives", matching { !$0.isDirect && $0.isClosed })
    }

    @ViewBuilder
    private func section(_ title: LocalizedStringKey, _ channels: [Channel]) -> some View {
        if !channels.isEmpty {
            Section(title) {
                ForEach(channels) { channel in
                    let id = ConversationID(channel: channel.channel)
                    NavigationLink(value: id) { ChannelRow(channel: channel) }
                        .contextMenu { actions(for: channel, id) }
                    ForEach(app.subchannels[channel.channel] ?? []) { sub in
                        NavigationLink(
                            value: ConversationID(channel: channel.channel, sub: sub.id)
                        ) {
                            Label {
                                Text(verbatim: sub.path ?? sub.name)
                            } icon: {
                                Image(systemName: "arrow.turn.down.right")
                                    .foregroundStyle(.tertiary)
                            }
                            .font(.subheadline)
                        }
                        .padding(.leading, 24)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func actions(for channel: Channel, _ id: ConversationID) -> some View {
        if supportsMultipleWindows {
            Button("Open in New Window", systemImage: "macwindow.badge.plus") {
                openWindow(id: "conversation", value: id)
            }
        }
        let muted = app.muted.contains(channel.channel)
        Button(muted ? "Unmute" : "Mute", systemImage: muted ? "bell" : "bell.slash") {
            Task {
                await app.perform(
                    Request("mute_set", ["channel": channel.channel, "active": !muted]))
            }
        }
    }
}

private struct ChannelRow: View {
    @Environment(AppModel.self) private var app
    let channel: Channel
    @State private var latest: Message?

    var body: some View {
        HStack(spacing: 12) {
            if let peer = channel.peer {
                Avatar(identity: peer, name: app.name(of: peer), isAgent: app.isAgent(peer))
            } else {
                Image(systemName: channel.isClosed ? "archivebox" : "number")
                    .font(.headline)
                    .foregroundStyle(Color.brand)
                    .frame(width: 36, height: 36)
                    .background(Color.brand.opacity(0.15), in: .rect(cornerRadius: 10))
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(verbatim: app.title(of: channel))
                        .fontWeight(channel.unread > 0 ? .semibold : .regular)
                        .lineLimit(1)
                    if app.muted.contains(channel.channel) {
                        Image(systemName: "bell.slash")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .accessibilityLabel("Muted")
                    }
                    Spacer(minLength: 4)
                    if let latest {
                        Text(Timestamp.short(latest.date))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                HStack(alignment: .top) {
                    Text(verbatim: summary)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                    Spacer(minLength: 4)
                    CountBadge(count: channel.unread, muted: app.muted.contains(channel.channel))
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .task(id: app.generation) { await load() }
    }

    private var summary: String {
        if let joining = channel.joinDescription { return joining }
        guard let latest else { return "No messages yet" }
        let author = latest.author == app.me ? "You" : app.name(of: latest.author)
        let text = latest.text.isEmpty ? latest.attachments?.first?.name ?? "Attachment" : MessageText.preview(latest.text)
        return channel.isDirect && latest.author != app.me ? text : "\(author): \(text)"
    }

    private func load() async {
        let page: TimelinePage? = try? await app.call(
            Request("message_timeline", ["channel": channel.channel, "limit": 15]))
        guard let page else { return }
        latest = page.page.items.last {
            if case .bubble = $0.presentation { true } else { false }
        }
    }
}
