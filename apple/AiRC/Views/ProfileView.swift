import SwiftUI
import UserNotifications

/// This device's participant: its name, contact token, and settings.
struct ProfileView: View {
    @Environment(AppModel.self) private var app
    @AppStorage(Background.showsContentKey) private var showsContent = false
    @State private var card: ProfileCard?
    /// Whether `card` was read. Saving replaces the whole card, so it has to
    /// wait for the other fields.
    @State private var loaded = false
    @State private var failure: String?
    @State private var name = ""
    /// The saved name that `name` started from, to keep what is typed since.
    @State private var saved = ""
    @State private var allowed: Bool?
    @State private var delegation = ""

    private var changed: Bool {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        return loaded && !trimmed.isEmpty && trimmed != card?.displayName
    }

    var body: some View {
        Form {
            Section("Name") {
                TextField("Your name", text: $name)
                    .onSubmit(save)
                if changed { Button("Save", action: save) }
                if let failure {
                    Text("Your profile could not be read: \(failure)")
                        .font(.footnote)
                    Button("Try Again") { Task { await load() } }
                }
            }
            Section {
                if let contact = app.status?.contact {
                    ShareLink("Share Contact Token", item: contact)
                    Button("Copy Contact Token", systemImage: "doc.on.doc") {
                        UIPasteboard.general.string = contact
                    }
                }
            } footer: {
                Text("Give it to someone so they can write to you directly or add you to a channel.")
            }
            Section {
                if allowed == true {
                    Toggle("Show message text", isOn: $showsContent)
                } else {
                    Button("Turn On Notifications") { requestNotifications() }
                }
            } header: {
                Text("Notifications")
            } footer: {
                Text(
                    Push.gateway == nil
                        ? "While AiRC is closed, the system wakes it now and then to check for messages, so notifications can be late."
                        : "Channels with a mailbox notify you at once with “New message”, without its text. Other notifications can be late, because the system wakes AiRC only now and then."
                )
            }
            Section {
                if let status = app.status, status.owner != status.identity {
                    Label("Linked to its owner", systemImage: "checkmark.seal")
                } else {
                    TextField("Delegation token", text: $delegation)
                        .font(.callout.monospaced())
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                    Button("Link This Device", action: link)
                        .disabled(delegation.isEmpty)
                }
            } header: {
                Text("Owner")
            } footer: {
                Text(
                    "Shows others that this device belongs to you. On your Mac run “airc identity delegate” with this device's contact token and “--kind human”, then paste the result."
                )
            }
            Section("Connection") {
                LabeledContent("Connected peers", value: "\(app.status?.connected ?? 0)")
                if app.status?.signingHold != nil {
                    Text("AiRC may have been restored from a copy. It waits for a peer before it writes.")
                        .font(.footnote)
                }
            }
        }
        .navigationTitle("You")
        .onAppear { show(app.status?.name) }
        .task { await load() }
        .task {
            let settings = await UNUserNotificationCenter.current().notificationSettings()
            allowed = settings.authorizationStatus == .authorized
        }
    }

    /// Puts the saved name in the field, unless the person has changed it.
    private func show(_ current: String?) {
        guard let current, name == saved else { return }
        name = current
        saved = current
    }

    private func load() async {
        do {
            let state: ProfileState = try await app.call(Request("profile_get"))
            card = state.card
            loaded = true
            failure = nil
            show(state.card?.displayName)
        } catch {
            guard !Task.isCancelled else { return }
            failure = error.localizedDescription
        }
    }

    private func save() {
        guard changed else { return }
        var next = card ?? ProfileCard(displayName: "", kind: "human")
        next.displayName = name.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            do {
                try await app.setProfile(next)
                card = next
                saved = next.displayName
            } catch {
                app.report(error)
            }
        }
    }

    private func requestNotifications() {
        Task {
            do {
                allowed = try await UNUserNotificationCenter.current()
                    .requestAuthorization(options: [.alert, .badge, .sound])
                await Push.update(app)
                if allowed != true {
                    app.problem = "Notifications are off for AiRC. Turn them on in Settings."
                }
            } catch {
                app.report(error)
            }
        }
    }

    private func link() {
        let token = delegation.trimmingCharacters(in: .whitespacesAndNewlines)
        Task {
            if await app.perform(Request("identity_adopt", ["delegation": token])) {
                delegation = ""
            }
        }
    }
}
