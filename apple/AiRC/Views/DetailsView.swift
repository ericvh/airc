import SwiftUI

/// The members of a channel, its invitations, and leaving it.
struct DetailsView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let id: ConversationID

    @State private var members: [Member] = []
    @State private var fullHistory = false
    @State private var invite: String?
    @State private var inviting = false
    @State private var showsCode = false
    @State private var confirmsLeave = false

    private var me: Member? { members.first(where: \.me) }
    private var channel: Channel? { app.channel(id.channel) }

    private var isWritableGroup: Bool {
        guard let channel else { return false }
        return !channel.isDirect && !channel.isClosed && channel.member
    }

    var body: some View {
        NavigationStack {
            List {
                if isWritableGroup, me?.role.managesChannel == true { invitation }
                Section("Members") {
                    ForEach(members) { member in row(member) }
                }
                if isWritableGroup {
                    Section {
                        Button("Leave Channel", role: .destructive) { confirmsLeave = true }
                    }
                }
            }
            .navigationTitle(Text(verbatim: app.title(of: id)))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
            .confirmationDialog("Leave this channel?", isPresented: $confirmsLeave) {
                Button("Leave", role: .destructive) {
                    Task {
                        if await app.perform(Request("channel_leave", ["channel": id.channel])) {
                            dismiss()
                        }
                    }
                }
            } message: {
                Text("You need a new invitation to come back.")
            }
        }
        .frame(minWidth: 320, idealWidth: 480, minHeight: 400, idealHeight: 600)
        .sheet(isPresented: $showsCode) {
            InvitationCodeView(id: id, fullHistory: fullHistory)
        }
        .task(id: app.generation) {
            let list: MemberList? = try? await app.call(
                Request("channel_members", ["channel": id.channel]))
            if let list { members = list.members }
        }
    }

    private var invitation: some View {
        Section {
            if me?.role == .admin {
                Toggle("Include earlier messages", isOn: $fullHistory)
                    .onChange(of: fullHistory) { invite = nil }
            }
            if let invite {
                ShareLink("Share Invitation", item: invite)
            } else {
                Button("Create Invitation", systemImage: "person.badge.plus", action: create)
                    .disabled(inviting)
            }
            Button("Show QR Code", systemImage: "qrcode") { showsCode = true }
        } header: {
            Text("Invite")
        } footer: {
            Text(
                "An invitation lets one person or agent in, within an hour. Share it privately, and keep AiRC open on this device until they have joined. A QR code is for somebody beside you and lasts 10 minutes."
            )
        }
    }

    private func isAgent(_ member: Member) -> Bool {
        member.kind.map { $0 == "agent" } ?? app.isAgent(member.identity)
    }

    private func row(_ member: Member) -> some View {
        HStack {
            Avatar(
                identity: member.identity, name: app.name(of: member.identity),
                isAgent: isAgent(member), size: 32)
            VStack(alignment: .leading) {
                Text(verbatim: app.name(of: member.identity) + (member.me ? " (you)" : ""))
                Text(isAgent(member) ? "Agent · \(member.role.rawValue)" : member.role.rawValue)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .accessibilityElement(children: .combine)
        .contextMenu {
            Button("Copy Identity", systemImage: "key") {
                UIPasteboard.general.string = member.identity
            }
        }
    }

    private func create() {
        inviting = true
        Task {
            defer { inviting = false }
            do {
                let issued: Invite = try await app.call(
                    Request(
                        "channel_invite",
                        [
                            "channel": id.channel, "role": "writer",
                            "history": fullHistory ? "full" : "new", "ttl_ms": 3_600_000, "uses": 1,
                        ]))
                invite = issued.invite
            } catch {
                app.report(error)
            }
        }
    }
}
