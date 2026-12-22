import Foundation
import Observation
import SwiftUI

/// Names one conversation: a channel, or a sub-channel of it.
struct ConversationID: Hashable, Codable, Sendable {
    let channel: String
    var sub: String?
}

/// What the whole application shares: the daemon, the list of conversations,
/// and the names of participants.
@MainActor
@Observable
final class AppModel {
    enum Phase: Equatable {
        case launching
        case onboarding
        case running
        case failed(String)
    }

    private(set) var phase = Phase.launching
    private(set) var status: Status?
    private(set) var channels: [Channel] = []
    private(set) var subchannels: [String: [Subchannel]] = [:]
    private(set) var muted: Set<String> = []
    private(set) var unreadActivity = 0
    /// Changes whenever a view may have something new to read.
    private(set) var generation = 0
    /// An action that failed, for an alert.
    var problem: String?

    private var names: [String: String] = [:]
    private var kinds: [String: String] = [:]
    private var node: Node?
    private var follower: Task<Void, Never>?
    /// Starts and stops run in the order they were asked for.
    private var transition: Task<Void, Never>?
    private var wanted = false

    var me: String? { status?.identity }
    var myName: String { status?.name ?? "You" }
    var unreadTotal: Int {
        channels.filter { !muted.contains($0.channel) }.reduce(0) { $0 + $1.unread }
    }

    // MARK: Life cycle

    /// Runs the daemon while the application is on screen. iOS freezes a
    /// suspended application's connections, so it stops first.
    func setActive(_ active: Bool) {
        guard active != wanted else { return }
        wanted = active
        enqueue { model in
            if active {
                await model.start()
            } else {
                await Background.remember(model)
                await model.stop()
            }
        }
    }

    /// Waits until earlier starts and stops are done.
    func settled() async {
        await transition?.value
    }

    func retry() {
        phase = .launching
        enqueue { await $0.start() }
    }

    private func enqueue(_ work: @escaping @MainActor (AppModel) async -> Void) {
        let earlier = transition
        transition = Task {
            await earlier?.value
            await work(self)
        }
    }

    private func start() async {
        guard node == nil else { return }
        do {
            let directory = try Vault.directory()
            guard Node.hasIdentity(in: directory) else {
                phase = .onboarding
                return
            }
            let started = try await Node.start(in: directory, passphrase: Vault.passphrase())
            node = started
            await refresh(started)
            phase = .running
            follower = Task { [weak self] in await self?.follow(started) }
            Task { await Push.update(self) }
        } catch {
            phase = .failed(error.localizedDescription)
        }
    }

    private func stop() async {
        follower?.cancel()
        follower = nil
        guard let running = node else { return }
        node = nil
        await running.stop()
    }

    func createIdentity(name: String, suite: Suite) async {
        do {
            let directory = try Vault.directory()
            let passphrase = try Vault.createPassphrase()
            try await Node.createIdentity(in: directory, suite: suite, passphrase: passphrase)
            enqueue { await $0.start() }
            await settled()
            try await setProfile(ProfileCard(displayName: name, kind: "human"))
        } catch {
            problem = error.localizedDescription
        }
    }

    /// Waits for changes and reads what they touched.
    private func follow(_ node: Node) async {
        var seen: UInt64 = 0
        while !Task.isCancelled {
            do {
                let changes: Changes = try await node.call(
                    Request("changes", ["after": seen, "wait_ms": 30_000]))
                guard changes.generation != seen else { continue }
                seen = changes.generation
                await refresh(node)
                generation += 1
                // A burst of arrivals becomes one refresh.
                try await Task.sleep(for: .milliseconds(150))
            } catch is CancellationError {
                return
            } catch {
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private func refresh(_ node: Node) async {
        do {
            status = try await node.call(Request("status"))
            let list: ChannelPage = try await node.call(Request("channel_list"))
            let before = Set(channels.map(\.channel))
            channels = list.channels
            let page: ActivityPage = try await node.call(
                Request("activity_list", ["unread_only": true, "limit": 1]))
            unreadActivity = page.unread
            let mutes: Mutes = try await node.call(Request("mute_list"))
            muted = Set(mutes.items.filter { $0.sub == nil }.map(\.channel))
            for channel in list.channels where !before.contains(channel.channel) {
                await loadNames(of: channel.channel)
            }
        } catch is CancellationError {
        } catch {
            // The next change or launch reads again.
        }
    }

    // MARK: Requests

    func call<Result: Decodable & Sendable>(
        _ request: Request, as type: Result.Type = Result.self
    ) async throws -> Result {
        // The daemon takes a moment to start when the person comes back.
        if node == nil, wanted { await settled() }
        guard let node else {
            throw AircError(code: "not_running", message: "AiRC is not running", retryable: true)
        }
        return try await node.call(request, as: type)
    }

    /// Runs an action and shows its failure. Returns whether it succeeded.
    @discardableResult
    func perform(_ request: Request) async -> Bool {
        do {
            _ = try await call(request, as: Ignored.self)
            return true
        } catch {
            report(error)
            return false
        }
    }

    func report(_ error: Error) {
        guard !(error is CancellationError) else { return }
        problem = error.localizedDescription
    }

    func setProfile(_ card: ProfileCard) async throws {
        _ = try await call(Request("profile_set", card.arguments), as: Ignored.self)
        if let me { names[me] = card.displayName }
        status = try await call(Request("status"))
    }

    // MARK: Names

    func channel(_ id: String) -> Channel? {
        channels.first { $0.channel == id }
    }

    func title(of channel: Channel) -> String {
        if let peer = channel.peer { return name(of: peer) }
        return channel.name ?? "Joining…"
    }

    func title(of id: ConversationID) -> String {
        if let sub = id.sub, let known = subchannels[id.channel]?.first(where: { $0.id == sub }) {
            return known.path ?? known.name
        }
        return channel(id.channel).map(title(of:)) ?? "Conversation"
    }

    /// A participant's claimed name, or a short form of the key.
    func name(of identity: String) -> String {
        if let name = names[identity], !name.isEmpty { return name }
        let key = identity.split(separator: ":").last ?? ""
        return String(key.prefix(8))
    }

    /// `text` with each identity key in it replaced by its participant's name.
    func naming(_ text: String) -> String {
        text.replacing(/[0-9a-f]{4}:[0-9a-f]{64,}/) { name(of: String($0.output)) }
    }

    func isAgent(_ identity: String) -> Bool {
        kinds[identity] == "agent"
    }

    func loadNames(of channel: String) async {
        if let list: CardList = try? await call(Request("card_list", ["channel": channel])) {
            for card in list.cards {
                names[card.identity] = card.displayName
                kinds[card.identity] = card.kind
            }
        }
        guard let known = self.channel(channel) else { return }
        if let peer = known.peer {
            let found: Participant? = try? await call(
                Request("participant_get", ["identity": peer]))
            if names[peer] == nil { names[peer] = found?.card?.displayName }
        } else if let list: SubchannelList = try? await call(
            Request("subchannel_list", ["channel": channel]))
        {
            subchannels[channel] = list.subchannels.filter { !$0.archived }
        }
    }

    /// Identities that `text` addresses as `@Name`: the longest name that
    /// stands as a word.
    func mentions(in text: String, among members: [Member]) -> [String] {
        let people = members.compactMap { member in
            names[member.identity].map { (identity: member.identity, name: $0) }
        }
        .filter { !$0.name.isEmpty }
        .sorted { $0.name.count > $1.name.count }
        var found: [String] = []
        for at in text.indices where text[at] == "@" {
            if at > text.startIndex {
                let before = text[text.index(before: at)]
                if before.isLetter || before.isNumber { continue }
            }
            let rest = text[text.index(after: at)...]
            let match = people.first { person in
                guard rest.hasPrefix(person.name) else { return false }
                let next = rest.dropFirst(person.name.count).first
                return next.map { !$0.isLetter && !$0.isNumber } ?? true
            }
            if let match, !found.contains(match.identity) { found.append(match.identity) }
        }
        return found
    }
}
