import Foundation
import UIKit
import UserNotifications

/// Registers this device for pushes: gets a device token from Apple, trades
/// it at the push gateway for a handle, and gives the handle to the daemon,
/// which passes it to the mailboxes of its channels.
///
/// A build without a gateway in `Signing.xcconfig` does none of this.
@MainActor
final class Push: NSObject, UIApplicationDelegate {
    /// The application, once its daemon ran.
    private static weak var app: AppModel?

    private static let savedKey = "pushHandle"
    /// The gateway accepts a handle for 90 days.
    private static let renewAfter: TimeInterval = 30 * 24 * 60 * 60

    /// A handle, and what it was given for.
    private struct Saved: Codable {
        let handle: String
        let token: String
        let gateway: String
        let environment: String
        let date: Date
    }

    static let gateway: URL? = {
        guard let host = Bundle.main.object(forInfoDictionaryKey: "AircPushGatewayHost") as? String,
            !host.isEmpty
        else { return nil }
        return URL(string: "https://\(host)")
    }()

    /// Tells the daemon, which forgets the handle when it stops, whether
    /// mailboxes may push to this device. Call it after each start and when
    /// the person answers the permission request.
    static func update(_ app: AppModel) async {
        guard let gateway else { return }
        self.app = app
        let center = UNUserNotificationCenter.current()
        guard await center.notificationSettings().authorizationStatus == .authorized else {
            UserDefaults.standard.removeObject(forKey: savedKey)
            await give(nil, to: app)
            return
        }
        // Whatever these announced is on screen now, unless a background
        // refresh started the daemon.
        if UIApplication.shared.applicationState != .background {
            center.removeAllDeliveredNotifications()
        }
        if let saved, saved.gateway == gateway.absoluteString {
            await give(saved.handle, to: app)
        }
        // Apple may change the token, and answers from a cache otherwise.
        UIApplication.shared.registerForRemoteNotifications()
    }

    func application(
        _ application: UIApplication,
        didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data
    ) {
        let token = deviceToken.map { String(format: "%02x", $0) }.joined()
        Task { await Self.registered(token) }
    }

    func application(
        _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error
    ) {
        // The next launch asks again. Background refresh still notifies.
        print("AiRC could not register for pushes: \(error.localizedDescription)")
    }

    private static func registered(_ token: String) async {
        guard let gateway, let app else { return }
        if let saved, saved.token == token, saved.gateway == gateway.absoluteString,
            saved.environment == environment,
            saved.date.addingTimeInterval(renewAfter) > .now
        {
            return
        }
        guard let handle = try? await handle(for: token, from: gateway) else { return }
        let fresh = Saved(
            handle: handle, token: token, gateway: gateway.absoluteString,
            environment: environment, date: .now)
        UserDefaults.standard.set(try? JSONEncoder().encode(fresh), forKey: savedKey)
        await give(handle, to: app)
    }

    private static var saved: Saved? {
        UserDefaults.standard.data(forKey: savedKey)
            .flatMap { try? JSONDecoder().decode(Saved.self, from: $0) }
    }

    private static func handle(for token: String, from gateway: URL) async throws -> String {
        struct Registered: Decodable { let handle: String }
        var request = URLRequest(url: gateway.appending(path: "v1/register"), timeoutInterval: 15)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "content-type")
        request.httpBody = try JSONEncoder().encode(["token": token, "environment": environment])
        let (body, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else {
            throw URLError(.badServerResponse)
        }
        return try JSONDecoder().decode(Registered.self, from: body).handle
    }

    private static func give(_ handle: String?, to app: AppModel) async {
        _ = try? await app.call(
            Request("push_register", handle.map { ["handle": $0] } ?? [:]), as: Ignored.self)
    }

    /// Which of Apple's servers knows this build's tokens. TestFlight and
    /// the App Store remove the provisioning profile, and use production.
    private static let environment: String = {
        #if targetEnvironment(simulator)
            return "development"
        #else
            guard
                let url = Bundle.main.url(
                    forResource: "embedded", withExtension: "mobileprovision"),
                let data = try? Data(contentsOf: url),
                let start = data.range(of: Data("<plist".utf8)),
                let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex),
                let profile = try? PropertyListSerialization.propertyList(
                    from: data[start.lowerBound..<end.upperBound], format: nil) as? [String: Any],
                let entitlements = profile["Entitlements"] as? [String: Any],
                let name = entitlements["aps-environment"] as? String
            else { return "production" }
            return name
        #endif
    }()
}
