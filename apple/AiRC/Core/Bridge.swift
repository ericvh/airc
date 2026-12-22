import AircBridge
import Foundation

/// One request of AiRC's local API, encoded as JSON.
struct Request: Sendable {
    let json: String

    /// Arguments that are nil are left out.
    init(_ operation: String, _ arguments: [String: Any?] = [:]) {
        var object = arguments.compactMapValues { $0 }
        object["op"] = operation
        // Arguments are strings, numbers, booleans, arrays, and dictionaries.
        let data = try? JSONSerialization.data(withJSONObject: object)
        json = data.map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }
}

/// A request that AiRC refused.
struct AircError: LocalizedError, Decodable, Sendable {
    let code: String
    let message: String
    let retryable: Bool

    var errorDescription: String? {
        message.prefix(1).uppercased() + message.dropFirst()
    }
}

private struct Reply<Result: Decodable>: Decodable {
    let ok: Bool
    let result: Result?
    let error: AircError?
}

/// The result of an operation whose answer is not used.
struct Ignored: Decodable, Sendable {
    init(from decoder: Decoder) {}
}

/// The daemon running inside this application. All calls may be made from
/// any thread.
final class Node: @unchecked Sendable {
    private let pointer: OpaquePointer

    private init(_ pointer: OpaquePointer) {
        self.pointer = pointer
    }

    deinit {
        airc_node_free(pointer)
    }

    static func hasIdentity(in directory: URL) -> Bool {
        airc_has_identity(directory.path)
    }

    static func createIdentity(in directory: URL, suite: Suite, passphrase: String) async throws {
        let reply = await withCheckedContinuation { continuation in
            airc_create_identity(
                directory.path, suite.rawValue, passphrase, Waiter.retained(continuation)
            ) { context, reply in
                Waiter.resume(context, with: reply)
            }
        }
        _ = try decode(reply, as: Ignored.self)
    }

    static func start(in directory: URL, passphrase: String) async throws -> Node {
        let (node, reply): (Node?, Data) = await withCheckedContinuation { continuation in
            let context = Unmanaged.passRetained(StartWaiter(continuation)).toOpaque()
            airc_node_start(directory.path, passphrase, false, context) { context, node, reply in
                guard let context else { return }
                let waiter = Unmanaged<StartWaiter>.fromOpaque(context).takeRetainedValue()
                waiter.continuation.resume(returning: (node.map(Node.init), copied(reply)))
            }
        }
        _ = try decode(reply, as: Ignored.self)
        guard let node else {
            throw AircError(code: "daemon_failed", message: "AiRC could not start", retryable: false)
        }
        return node
    }

    func call<Result: Decodable & Sendable>(
        _ request: Request, as type: Result.Type = Result.self
    ) async throws -> Result {
        let reply = await withCheckedContinuation { continuation in
            airc_node_call(pointer, request.json, Waiter.retained(continuation)) { context, reply in
                Waiter.resume(context, with: reply)
            }
        }
        try Task.checkCancellation()
        return try Self.decode(reply, as: type)
    }

    func run(_ request: Request) async throws {
        _ = try await call(request, as: Ignored.self)
    }

    /// Returns once the state directory can be used again.
    func stop() async {
        _ = await withCheckedContinuation { continuation in
            airc_node_stop(pointer, Waiter.retained(continuation)) { context, reply in
                Waiter.resume(context, with: reply)
            }
        }
    }

    private static func decode<Result: Decodable>(
        _ data: Data, as type: Result.Type
    ) throws -> Result {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let reply = try decoder.decode(Reply<Result>.self, from: data)
        if let error = reply.error { throw error }
        guard let result = reply.result else {
            throw AircError(code: "protocol", message: "unexpected answer", retryable: false)
        }
        return result
    }
}

/// The reply is valid during the callback only.
private func copied(_ reply: UnsafePointer<CChar>) -> Data {
    Data(bytes: reply, count: strlen(reply))
}

private final class StartWaiter {
    let continuation: CheckedContinuation<(Node?, Data), Never>

    init(_ continuation: CheckedContinuation<(Node?, Data), Never>) {
        self.continuation = continuation
    }
}

private final class Waiter {
    private let continuation: CheckedContinuation<Data, Never>

    private init(_ continuation: CheckedContinuation<Data, Never>) {
        self.continuation = continuation
    }

    static func retained(_ continuation: CheckedContinuation<Data, Never>) -> UnsafeMutableRawPointer {
        Unmanaged.passRetained(Waiter(continuation)).toOpaque()
    }

    static func resume(_ context: UnsafeMutableRawPointer?, with reply: UnsafePointer<CChar>) {
        guard let context else { return }
        let waiter = Unmanaged<Waiter>.fromOpaque(context).takeRetainedValue()
        waiter.continuation.resume(returning: copied(reply))
    }
}
