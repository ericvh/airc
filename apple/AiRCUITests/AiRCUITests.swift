import XCTest

/// Drives the application as a person does. `run.sh` starts each run without
/// an identity and gives the second test somebody to talk to.
final class AiRCUITests: XCTestCase {
    private let app = XCUIApplication()

    override func setUp() {
        continueAfterFailure = false
        #if !os(visionOS)
            let landscape = ProcessInfo.processInfo.environment["AIRC_LANDSCAPE"] != nil
            XCUIDevice.shared.orientation = landscape ? .landscapeLeft : .portrait
        #endif
    }

    /// Onboards, writes in a new channel, and finds the message again after
    /// leaving the application and after closing it.
    @MainActor
    func testMessageSurvivesLeavingTheApplication() {
        app.launch()
        onboard()

        openNew("New Channel")
        let name = app.textFields["Name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        name.tap()
        name.typeText("Garden plans")
        app.buttons["Create"].tap()

        let text = "The tomatoes go by the south wall"
        send(text)
        XCTAssertTrue(message(text).waitForExistence(timeout: 20))
        capture("channel")

        XCUIDevice.shared.press(.home)
        #if !os(visionOS)
            // On Vision Pro the windows stay in the room behind Home.
            XCTAssertTrue(app.wait(for: .runningBackground, timeout: 20))
        #endif
        // Long enough for the daemon to stop.
        Thread.sleep(forTimeInterval: 5)
        app.activate()
        XCTAssertTrue(message(text).waitForExistence(timeout: 20))
        // The daemon runs again: it accepts another message.
        let second = "And the beans beside them"
        send(second)
        XCTAssertTrue(message(second).waitForExistence(timeout: 20))

        app.terminate()
        app.launch()
        open("Garden plans")
        XCTAssertTrue(message(text).waitForExistence(timeout: 20))
        XCTAssertTrue(message(second).exists)
    }

    /// Shows an invitation code for a channel of its own.
    @MainActor
    func testShowsAnInvitationCode() {
        app.launch()
        onboard()
        openNew("New Channel")
        let name = app.textFields["Name"]
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        name.tap()
        name.typeText("Book club")
        app.buttons["Create"].tap()
        let details = app.buttons["Details"]
        XCTAssertTrue(details.waitForExistence(timeout: 20))
        details.tap()
        let show = app.buttons["Show QR Code"]
        XCTAssertTrue(show.waitForExistence(timeout: 20))
        show.tap()
        XCTAssertTrue(element("invitation-code").waitForExistence(timeout: 20))
        capture("code")
        app.buttons["Done"].firstMatch.tap()

        #if !os(visionOS)
            app.buttons["Done"].firstMatch.tap()
            openNew("Join with an Invitation")
            app.buttons["Scan QR Code"].tap()
            // Simulators have none.
            XCTAssertTrue(app.staticTexts["No camera"].waitForExistence(timeout: 20))
            capture("scanner")
        #endif
    }

    /// Joins with the invitation of the peer that `run.sh` runs, and
    /// exchanges messages in both directions.
    @MainActor
    func testTalksWithAnotherParticipant() throws {
        guard let invitation = ProcessInfo.processInfo.environment["AIRC_INVITATION"] else {
            throw XCTSkip("AIRC_INVITATION is not set; use run.sh")
        }
        UIPasteboard.general.string = invitation
        app.launch()
        onboard()

        openNew("Join with an Invitation")
        let paste = app.buttons["Paste"]
        XCTAssertTrue(paste.waitForExistence(timeout: 10))
        paste.tap()
        app.buttons["Join"].tap()

        // Joining takes seconds, but when the first attempt fails the daemon
        // waits minutes before the next.
        send("Hello from the app", within: 300)
        XCTAssertTrue(message("Hello from the app").waitForExistence(timeout: 20))
        // The peer answers only once it has read the greeting.
        XCTAssertTrue(message("Hello from the Mac").waitForExistence(timeout: 90))
        let reaction = app.buttons["👋, 1"]
        XCTAssertTrue(reaction.waitForExistence(timeout: 60))
        XCTAssertTrue(message("cargo test --workspace").waitForExistence(timeout: 30))
        capture("conversation")
        #if !os(visionOS)
            element("composer").tap()
            Thread.sleep(forTimeInterval: 1.5)
            capture("keyboard")
            XCTAssertTrue(app.buttons["Send"].isHittable)
        #endif

        app.buttons["Details"].tap()
        XCTAssertTrue(app.buttons["Create Invitation"].waitForExistence(timeout: 5)
            || app.staticTexts["Members"].waitForExistence(timeout: 10))
        capture("details")
        // The peer's channel lets only operators invite.
        XCTAssertFalse(app.buttons["Show QR Code"].exists)
        app.buttons["Done"].tap()

        showList()
        capture("list")
        for pane in ["Activity", "Search", "You"] {
            showPane(pane)
            capture(pane.lowercased())
            if pane == "You" { XCTAssertEqual(app.textFields["Your name"].value as? String, "Robin") }
            if app.buttons["Close"].exists { app.buttons["Close"].firstMatch.tap() }
        }

        if !message("Hello from the Mac").exists || !message("Hello from the Mac").isHittable {
            if app.buttons["Chats"].exists { app.buttons["Chats"].tap() }
            open("Release crew")
        }
        XCTAssertTrue(message("Hello from the Mac").waitForExistence(timeout: 20))
        capture("reading")
        message("Hello from the Mac").press(forDuration: 1.2)
        let reply = app.buttons["Reply in Thread"]
        XCTAssertTrue(reply.waitForExistence(timeout: 10))
        capture("menu")
        reply.tap()
        XCTAssertTrue(app.navigationBars["Thread"].waitForExistence(timeout: 10))
        let field = app.descendants(matching: .any).matching(
            NSPredicate(format: "placeholderValue == 'Reply'")).firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("Thank you")
        app.buttons["Send"].firstMatch.tap()
        XCTAssertTrue(message("Thank you").waitForExistence(timeout: 20))
        capture("thread")
        app.buttons["Close"].firstMatch.tap()
        XCTAssertTrue(app.buttons["1 reply"].waitForExistence(timeout: 20))
    }

    // MARK: Steps

    @MainActor
    private func onboard() {
        let name = app.textFields["Your name"]
        let list = app.buttons["New"]
        let deadline = Date(timeIntervalSinceNow: 30)
        while !name.exists, !list.exists, Date() < deadline { Thread.sleep(forTimeInterval: 0.3) }
        guard name.exists else { return }
        capture("onboarding")
        name.tap()
        name.typeText("Robin")
        #if !os(visionOS)
            capture("onboarding-keyboard")
        #endif
        app.buttons["Get Started"].tap()
        XCTAssertTrue(list.waitForExistence(timeout: 60))
        XCTAssertFalse(app.alerts.firstMatch.waitForExistence(timeout: 2))
        capture("empty")
    }

    @MainActor
    private func openNew(_ choice: String) {
        showList()
        app.buttons["New"].firstMatch.tap()
        let button = app.buttons[choice].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        button.tap()
    }

    /// Goes back from a conversation on iPhone, and shows the sidebar on iPad.
    @MainActor
    private func showList() {
        let new = app.buttons["New"].firstMatch
        if new.exists, new.isHittable { return }
        for title in ["Show Sidebar", "ToggleSidebar", "AiRC", "Back", "Chats"] {
            let button = app.buttons[title].firstMatch
            guard button.exists, button.isHittable else { continue }
            button.tap()
            if new.waitForExistence(timeout: 3) { return }
        }
        XCTFail("the list of conversations is out of reach")
    }

    @MainActor
    private func showPane(_ title: String) {
        let button = app.buttons[title].firstMatch
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        button.tap()
        XCTAssertTrue(app.navigationBars[title].waitForExistence(timeout: 10))
    }

    @MainActor
    private func open(_ title: String) {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
        if !row.waitForExistence(timeout: 30) { showList() }
        XCTAssertTrue(row.waitForExistence(timeout: 30))
        row.tap()
    }

    @MainActor
    private func send(_ text: String, within seconds: TimeInterval = 20) {
        let composer = element("composer")
        XCTAssertTrue(composer.waitForExistence(timeout: seconds))
        composer.tap()
        composer.typeText(text)
        app.buttons["Send"].tap()
    }

    // MARK: Elements

    @MainActor
    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any).matching(
            NSPredicate(format: "identifier == %@ OR placeholderValue == %@", identifier, identifier)
        ).firstMatch
    }

    @MainActor
    private func message(_ text: String) -> XCUIElement {
        app.scrollViews.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    /// Attaches the screen to the results.
    @MainActor
    private func capture(_ name: String) {
        // Until animations end.
        Thread.sleep(forTimeInterval: 1)
        let shot = XCUIScreen.main.screenshot()
        let attachment = XCTAttachment(screenshot: shot)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
