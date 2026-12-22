import SwiftUI

@main
struct AiRCApp: App {
    @UIApplicationDelegateAdaptor(Push.self) private var push
    @State private var app = AppModel()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(app)
                .brandTint()
        }
        .onChange(of: scenePhase, initial: true) { _, phase in
            switch phase {
            case .active:
                app.setActive(true)
            case .background:
                Background.schedule()
                // Asked for at once, so that a quick return starts the daemon
                // again after this stop, whatever the stop has to wait for.
                app.setActive(false)
                Background.finish { await app.settled() }
            default:
                break
            }
        }
        .backgroundTask(.appRefresh(Background.refreshTask)) {
            await Background.refresh(app)
        }
        #if os(visionOS)
            .defaultSize(width: 1180, height: 760)
        #endif

        // A conversation in a window of its own, to place beside others on
        // iPad and in the room on Vision Pro.
        WindowGroup("Conversation", id: "conversation", for: ConversationID.self) { $id in
            if let id {
                NavigationStack {
                    ConversationView(id: id, standalone: true)
                        .id(id)
                }
                .environment(app)
                .brandTint()
            }
        }
        #if os(visionOS)
            .defaultSize(width: 560, height: 760)
        #endif
    }
}
