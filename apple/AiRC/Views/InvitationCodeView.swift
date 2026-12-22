import SwiftUI

/// Shows a new invitation as a QR code, for somebody who is looking at this
/// screen. The invitation is separate from a shared one and lasts minutes,
/// since whoever photographs the code could use it.
struct InvitationCodeView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    let id: ConversationID
    let fullHistory: Bool

    private static let lifetime: TimeInterval = 600

    @State private var codes: [CGImage] = []
    @State private var expires = Date.distantFuture
    @State private var expired = false
    @State private var before: Set<String>?
    @State private var joined: String?
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            content
                .padding()
                .navigationTitle("Invitation Code")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { dismiss() }
                    }
                }
        }
        .frame(minWidth: 320, idealWidth: 480, minHeight: 480, idealHeight: 620)
        .task { await issue() }
        .task(id: app.generation) { await lookForMember() }
        #if !os(visionOS)
            // The other device can join only while this one stays awake.
            .onAppear { UIApplication.shared.isIdleTimerDisabled = true }
            .onDisappear { UIApplication.shared.isIdleTimerDisabled = false }
        #endif
    }

    @ViewBuilder
    private var content: some View {
        if let joined {
            ContentUnavailableView(
                "\(joined) joined", systemImage: "checkmark.circle",
                description: Text("The code no longer works."))
        } else if let failure {
            ContentUnavailableView {
                Label("No code", systemImage: "qrcode")
            } description: {
                Text(verbatim: failure)
            } actions: {
                again
            }
        } else if expired {
            ContentUnavailableView {
                Label("The code expired", systemImage: "clock")
            } actions: {
                again
            }
        } else if codes.isEmpty {
            ProgressView()
        } else {
            VStack(spacing: 16) {
                code
                Text(
                    codes.count > 1
                        ? "On the other iPhone or iPad, choose Join with an Invitation, then Scan QR Code. The code changes as it is read, so hold the camera still for a few seconds."
                        : "On the other iPhone or iPad, choose Join with an Invitation, then Scan QR Code."
                )
                Text("Lets in one person, who can be anyone that sees this code. Stay on this screen until they have joined.")
                    .foregroundStyle(.secondary)
                Text("Expires in \(Text(timerInterval: Date()...max(expires, Date())))")
                    .foregroundStyle(.secondary)
                    .monospacedDigit()
            }
            .font(.callout)
            .multilineTextAlignment(.center)
        }
    }

    private var again: some View {
        Button("New Code") { Task { await issue() } }
    }

    private var code: some View {
        TimelineView(.periodic(from: .now, by: InvitationCode.interval)) { context in
            let turn = Int(context.date.timeIntervalSinceReferenceDate / InvitationCode.interval)
            Image(decorative: codes[turn % codes.count], scale: 1)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
        }
        // The empty border that readers need, white in dark mode too.
        .padding(20)
        .background(.white, in: .rect(cornerRadius: 16))
        // Keeps the code out of the picture in the application switcher.
        .opacity(scenePhase == .active ? 1 : 0)
        .frame(maxWidth: 440)
        .accessibilityElement()
        .accessibilityAddTraits(.isImage)
        .accessibilityLabel("Invitation QR code")
        .accessibilityIdentifier("invitation-code")
    }

    private func issue() async {
        (codes, failure, expired) = ([], nil, false)
        // Hybrid channels have a short form. The others leave out the
        // inviter's name, to need fewer codes.
        let compact = id.channel.hasPrefix("ch:0003")
        var arguments: [String: Any] = [
            "channel": id.channel, "role": "writer", "history": fullHistory ? "full" : "new",
            "ttl_ms": Int(Self.lifetime * 1000), "uses": 1,
        ]
        if !compact { arguments["name"] = false }
        do {
            before = try await members()
            let issued: Invite = try await app.call(
                Request(compact ? "channel_invite_compact" : "channel_invite", arguments))
            expires = Date(timeIntervalSinceNow: Self.lifetime)
            codes = InvitationCode.parts(of: issued.invite).compactMap(InvitationCode.image)
            if codes.isEmpty {
                failure = "This invitation does not fit in a code. Share it instead."
                return
            }
        } catch {
            guard !Task.isCancelled else { return }
            failure = error.localizedDescription
            return
        }
        try? await Task.sleep(for: .seconds(Self.lifetime))
        if !Task.isCancelled { expired = true }
    }

    private func members() async throws -> Set<String> {
        let list: MemberList = try await app.call(
            Request("channel_members", ["channel": id.channel]))
        return Set(list.members.map(\.identity))
    }

    private func lookForMember() async {
        guard let before, let now = try? await members(),
            let new = now.subtracting(before).first
        else { return }
        await app.loadNames(of: id.channel)
        joined = app.name(of: new)
    }
}
