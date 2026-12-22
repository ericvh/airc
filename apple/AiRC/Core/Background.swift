import BackgroundTasks
import Foundation
import UIKit
import UserNotifications

/// Catches up while the application is not on screen, when the system
/// allows it, and notifies about what arrived.
@MainActor
enum Background {
    static let refreshTask = "io.github.hugoferreira.airc.refresh"
    static let showsContentKey = "notificationsShowContent"
    private static let notifiedKey = "notifiedEvents"

    static func schedule() {
        let request = BGAppRefreshTaskRequest(identifier: refreshTask)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }

    /// Lets the daemon finish stopping after the application left the screen.
    static func finish(_ work: @escaping @MainActor () async -> Void) {
        var task = UIBackgroundTaskIdentifier.invalid
        let end = { @MainActor in
            guard task != .invalid else { return }
            UIApplication.shared.endBackgroundTask(task)
            task = .invalid
        }
        task = UIApplication.shared.beginBackgroundTask(withName: "Closing AiRC") {
            MainActor.assumeIsolated { end() }
        }
        Task {
            await work()
            end()
        }
    }

    /// Runs the daemon for up to 15 seconds, within the time a refresh gets.
    static func refresh(_ app: AppModel) async {
        schedule()
        app.setActive(true)
        await app.settled()
        try? await Task.sleep(for: .seconds(15))
        await notify(app)
        // The person may have opened the application meanwhile.
        if UIApplication.shared.applicationState == .background {
            app.setActive(false)
            await app.settled()
        }
    }

    /// Events already known when the application leaves the screen are not
    /// news later.
    static func remember(_ app: AppModel) async {
        guard let page = await unread(app) else { return }
        UserDefaults.standard.set(page.items.map(\.id), forKey: notifiedKey)
    }

    private static func unread(_ app: AppModel) async -> ActivityPage? {
        try? await app.call(Request("activity_list", ["unread_only": true, "limit": 50]))
    }

    private static func notify(_ app: AppModel) async {
        guard let page = await unread(app) else { return }
        let known = Set(UserDefaults.standard.stringArray(forKey: notifiedKey) ?? [])
        let fresh = page.items.filter {
            !known.contains($0.id) && !app.muted.contains($0.target.channel)
        }
        let center = UNUserNotificationCenter.current()
        for item in fresh.prefix(3) {
            let content = UNMutableNotificationContent()
            if UserDefaults.standard.bool(forKey: showsContentKey) {
                content.title = item.authorName ?? app.name(of: item.target.author)
                content.body = item.summary
            } else {
                content.title = "AiRC"
                content.body = "New message"
            }
            content.sound = .default
            content.threadIdentifier = item.target.channel
            try? await center.add(
                UNNotificationRequest(identifier: item.id, content: content, trigger: nil))
        }
        try? await center.setBadgeCount(page.unread)
        UserDefaults.standard.set(page.items.map(\.id), forKey: notifiedKey)
    }
}
