import SwiftUI

struct ConversationView: View {
    @Environment(AppModel.self) private var app
    let id: ConversationID
    /// Whether the conversation has a window of its own.
    var standalone = false

    @State private var conversation: Conversation?
    @State private var thread: Message?
    @State private var showsDetails = false

    var body: some View {
        Group {
            if let conversation {
                Timeline(conversation: conversation, openThread: { thread = $0 })
                    .safeAreaInset(edge: .bottom, spacing: 0) { footer(conversation) }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(Text(verbatim: app.title(of: id)))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Button("Details", systemImage: "info.circle") { showsDetails = true }
            }
        }
        .sheet(isPresented: $showsDetails) {
            DetailsView(id: id)
                .reportsProblems(of: app)
        }
        .sheet(item: $thread) { root in
            ThreadView(id: id, root: root)
                .reportsProblems(of: app)
        }
        .task(id: Trigger(id: id, generation: app.generation)) {
            let current: Conversation
            if let conversation, conversation.id == id {
                current = conversation
            } else {
                current = Conversation(id, app: app)
                conversation = current
            }
            await app.loadNames(of: id.channel)
            await current.reload()
        }
    }

    private struct Trigger: Equatable {
        let id: ConversationID
        let generation: Int
    }

    @ViewBuilder
    private func footer(_ conversation: Conversation) -> some View {
        if let channel = app.channel(id.channel), let joining = channel.joinDescription {
            Banner(text: joining, symbol: "hourglass")
        } else if app.channel(id.channel)?.isClosed == true {
            Banner(text: "This channel is archived.", symbol: "archivebox")
        } else if conversation.loaded, !conversation.canWrite {
            Banner(text: "You can read this channel but not write in it.", symbol: "eye")
        } else {
            Composer(conversation: conversation, prompt: "Message \(app.title(of: id))")
        }
    }
}

private struct Banner: View {
    let text: String
    let symbol: String

    var body: some View {
        Label(text, systemImage: symbol)
            .font(.footnote)
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity)
            .padding()
            .background(.bar)
    }
}

/// The replies to one message.
private struct ThreadView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let id: ConversationID
    let root: Message
    @State private var conversation: Conversation?

    var body: some View {
        NavigationStack {
            Group {
                if let conversation {
                    Timeline(conversation: conversation, openThread: nil)
                        .safeAreaInset(edge: .bottom, spacing: 0) {
                            if conversation.canWrite {
                                Composer(conversation: conversation, prompt: "Reply")
                            }
                        }
                } else {
                    ProgressView()
                }
            }
            .navigationTitle("Thread")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { dismiss() }
                }
            }
        }
        .frame(minWidth: 320, idealWidth: 560, minHeight: 400, idealHeight: 680)
        .task(id: app.generation) {
            let current = conversation ?? Conversation(id, root: root.id, app: app)
            conversation = current
            await current.reload()
        }
    }
}

/// Messages, oldest first, resting at the newest.
struct Timeline: View {
    @Environment(AppModel.self) private var app
    let conversation: Conversation
    let openThread: ((Message) -> Void)?

    @State private var atEnd = true
    @State private var editing: Message?

    private struct Row: Identifiable {
        let message: Message
        /// The day to show above, when it changes here.
        let day: Date?
        /// Whether the author is shown: not again within five minutes.
        let startsGroup: Bool
        var id: String { message.id }
    }

    private var rows: [Row] {
        var rows: [Row] = []
        var last: Message?
        for message in conversation.messages {
            if case .hidden = message.presentation { continue }
            let sameDay = last.map { Calendar.current.isDate($0.date, inSameDayAs: message.date) }
            var continues = false
            if let last, case .bubble = last.presentation {
                continues =
                    last.author == message.author && sameDay == true
                    && abs(message.date.timeIntervalSince(last.date)) < 300
            }
            rows.append(
                Row(
                    message: message, day: sameDay == true ? nil : message.date,
                    startsGroup: !continues))
            last = message
        }
        return rows
    }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if conversation.hasOlder {
                        ProgressView()
                            .frame(maxWidth: .infinity)
                            .padding()
                            .onAppear(perform: loadOlder)
                    }
                    ForEach(rows) { row in
                        if let day = row.day { DayDivider(day: day) }
                        entry(row)
                    }
                    Color.clear
                        .frame(height: 1)
                        .id(Self.end)
                        .onAppear {
                            atEnd = true
                            markRead()
                        }
                        .onDisappear { atEnd = false }
                }
                .padding(.horizontal)
                .padding(.bottom, 8)
                .frame(maxWidth: 820)
                .frame(maxWidth: .infinity)
            }
            .defaultScrollAnchor(.bottom)
            #if !os(visionOS)
                .scrollDismissesKeyboard(.interactively)
            #endif
            .onChange(of: conversation.messages.last?.id) {
                guard atEnd else { return }
                withAnimation { proxy.scrollTo(Self.end, anchor: .bottom) }
                markRead()
            }
            .overlay(alignment: .bottomTrailing) {
                if !atEnd {
                    Button("Jump to latest", systemImage: "arrow.down") {
                        withAnimation { proxy.scrollTo(Self.end, anchor: .bottom) }
                    }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.circle)
                    .background(.regularMaterial, in: .circle)
                    .padding()
                }
            }
            .overlay {
                if conversation.loaded, rows.isEmpty {
                    ContentUnavailableView("No messages yet", systemImage: "bubble.left")
                }
            }
        }
        .sheet(item: $editing) { message in
            EditView(conversation: conversation, message: message)
        }
    }

    private static let end = "end"

    private func markRead() {
        Task { await conversation.markRead() }
    }

    private func loadOlder() {
        Task { await conversation.loadOlder() }
    }

    @ViewBuilder
    private func entry(_ row: Row) -> some View {
        switch row.message.presentation {
        case .bubble:
            MessageRow(
                conversation: conversation, message: row.message, startsGroup: row.startsGroup,
                openThread: openThread, edit: { editing = $0 })
        case .note(let text):
            Text(verbatim: app.naming(text))
                .font(.footnote)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .lineLimit(3)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
        case .hidden:
            EmptyView()
        }
    }
}

private struct DayDivider: View {
    let day: Date

    var body: some View {
        HStack {
            VStack { Divider() }
            Text(day, format: .dateTime.weekday(.wide).day().month(.wide))
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize()
            VStack { Divider() }
        }
        .padding(.vertical, 12)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

private struct EditView: View {
    @Environment(\.dismiss) private var dismiss
    let conversation: Conversation
    let message: Message
    @State private var text = ""

    var body: some View {
        NavigationStack {
            TextEditor(text: $text)
                .padding()
                .navigationTitle("Edit Message")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { dismiss() }
                    }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Save") {
                            Task {
                                await conversation.edit(message, to: text)
                                dismiss()
                            }
                        }
                        .disabled(text.isEmpty || text == message.text)
                    }
                }
        }
        .onAppear { text = message.text }
        .presentationDetents([.medium, .large])
    }
}
