import SwiftUI

struct RootView: View {
    @Environment(AppModel.self) private var app

    var body: some View {
        Group {
            switch app.phase {
            case .launching:
                ProgressView("Opening AiRC…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            case .onboarding:
                OnboardingView()
            case .running:
                Workspace()
            case .failed(let reason):
                ContentUnavailableView {
                    Label("AiRC could not start", systemImage: "exclamationmark.triangle")
                } description: {
                    Text(verbatim: reason)
                } actions: {
                    Button("Try Again") { app.retry() }
                        .buttonStyle(.borderedProminent)
                }
            }
        }
        .reportsProblems(of: app)
    }
}

/// Tabs on iPhone, columns on iPad and Vision Pro.
private struct Workspace: View {
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        if width == .compact {
            PhoneWorkspace()
        } else {
            WideWorkspace()
        }
    }
}

private struct PhoneWorkspace: View {
    @Environment(AppModel.self) private var app
    @State private var tab = Tabs.chats
    @State private var chats: [ConversationID] = []

    private enum Tabs { case chats, activity, search, you }

    var body: some View {
        TabView(selection: $tab) {
            Tab("Chats", systemImage: "bubble.left.and.bubble.right", value: .chats) {
                NavigationStack(path: $chats) {
                    ChannelList(open: { chats = [$0] })
                        .navigationDestination(for: ConversationID.self) { id in
                            ConversationView(id: id)
                        }
                }
            }
            .badge(app.unreadTotal)
            Tab("Activity", systemImage: "bell", value: .activity) {
                NavigationStack { ActivityList(open: show) }
            }
            .badge(app.unreadActivity)
            Tab("Search", systemImage: "magnifyingglass", value: .search) {
                NavigationStack { SearchView(open: show) }
            }
            Tab("You", systemImage: "person.crop.circle", value: .you) {
                NavigationStack { ProfileView() }
            }
        }
    }

    private func show(_ id: ConversationID) {
        chats = [id]
        tab = .chats
    }
}

private struct WideWorkspace: View {
    @Environment(AppModel.self) private var app
    @State private var selection: ConversationID?
    @State private var pane: Pane?

    private enum Pane: String, Identifiable {
        case activity, search, you
        var id: Self { self }
    }

    var body: some View {
        NavigationSplitView {
            ChannelList(selection: $selection, open: { selection = $0 })
                .navigationSplitViewColumnWidth(min: 260, ideal: 320)
                .toolbar {
                    ToolbarItemGroup(placement: .bottomBar) {
                        paneButton(.activity, "Activity", app.unreadActivity > 0 ? "bell.badge" : "bell")
                        Spacer()
                        paneButton(.search, "Search", "magnifyingglass")
                        Spacer()
                        paneButton(.you, "You", "person.crop.circle")
                    }
                }
        } detail: {
            NavigationStack {
                if let selection {
                    ConversationView(id: selection)
                        .id(selection)
                } else {
                    ContentUnavailableView(
                        "Choose a conversation", systemImage: "bubble.left.and.bubble.right")
                }
            }
        }
        .sheet(item: $pane) { pane in
            NavigationStack {
                Group {
                    switch pane {
                    case .activity: ActivityList(open: show)
                    case .search: SearchView(open: show)
                    case .you: ProfileView()
                    }
                }
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Close") { self.pane = nil }
                    }
                }
            }
            .frame(minWidth: 480, minHeight: 560)
            .reportsProblems(of: app)
        }
    }

    private func paneButton(_ pane: Pane, _ title: String, _ symbol: String) -> some View {
        Button(title, systemImage: symbol) { self.pane = pane }
    }

    private func show(_ id: ConversationID) {
        selection = id
        pane = nil
    }
}
