import SwiftUI

/// The sheet that joins a channel, creates one, or opens a direct message.
struct NewConversation: View {
    enum Kind: String, Identifiable {
        case join, channel, direct
        var id: Self { self }
    }

    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let kind: Kind
    let done: (ConversationID) -> Void

    @State private var text = ""
    @State private var message = ""
    @State private var working = false
    @State private var scanning = false

    private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var ready: Bool {
        guard !working, !trimmed.isEmpty else { return false }
        return kind != .direct
            || !message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        NavigationStack {
            Form {
                switch kind {
                case .join:
                    #if !os(visionOS)
                        Section {
                            Button("Scan QR Code", systemImage: "qrcode.viewfinder") { scanning = true }
                        }
                    #endif
                    token(
                        "Invitation",
                        "Whoever invited you has to be online while you join. Paste the invitation they sent you."
                    )
                case .channel:
                    Section {
                        TextField("Name", text: $text)
                            .onSubmit(create)
                    } footer: {
                        Text("You can invite people and agents once the channel exists.")
                    }
                case .direct:
                    token(
                        "Contact token",
                        "Ask the other person for their contact token. On the desktop it is under their avatar."
                    )
                    Section("First message") {
                        TextField("Message", text: $message, axis: .vertical)
                            .lineLimit(2...6)
                    }
                }
            }
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if working {
                        ProgressView()
                    } else {
                        Button(kind == .join ? "Join" : kind == .channel ? "Create" : "Send", action: create)
                            .disabled(!ready)
                    }
                }
            }
        }
        #if !os(visionOS)
            .sheet(isPresented: $scanning) {
                CodeScanner { text = $0 }
            }
        #endif
        // The height of the longest form on iPad and Vision Pro, rather than
        // a page that is mostly empty. iPhone uses the detents.
        .frame(minWidth: 320, idealWidth: 480, minHeight: 280, idealHeight: kind == .channel ? 280 : 460)
        .presentationSizing(.fitted)
        .presentationDetents([.medium, .large])
    }

    private var title: LocalizedStringKey {
        switch kind {
        case .join: "Join a Channel"
        case .channel: "New Channel"
        case .direct: "New Direct Message"
        }
    }

    private func token(_ label: LocalizedStringKey, _ help: LocalizedStringKey) -> some View {
        Section {
            TextField(label, text: $text, axis: .vertical)
                .font(.callout.monospaced())
                .lineLimit(3...5)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
            PasteButton(payloadType: String.self) { pasted in
                let first = pasted.first ?? ""
                Task { @MainActor in text = first }
            }
        } footer: {
            Text(help)
        }
    }

    private struct Written: Decodable, Sendable {
        let channel: String
    }

    private func create() {
        guard ready else { return }
        let request =
            switch kind {
            case .join: Request("channel_join", ["channel": trimmed])
            case .channel: Request("channel_create", ["name": trimmed])
            case .direct: Request("message_dm", ["contact": trimmed, "text": message])
            }
        working = true
        Task {
            defer { working = false }
            do {
                let written: Written = try await app.call(request)
                done(ConversationID(channel: written.channel))
            } catch {
                app.report(error)
            }
        }
    }
}
