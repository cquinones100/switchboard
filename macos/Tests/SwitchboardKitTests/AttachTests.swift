import XCTest

@testable import SwitchboardKit

/// The app's side of the protocol against a real server, of the binary cargo
/// built for the tests.
final class AttachTests: XCTestCase {
    private var home: URL!
    private var process: Process?

    override func setUpWithError() throws {
        home = try temporaryHome()
    }

    override func tearDownWithError() throws {
        if let process {
            process.terminate()
            process.waitUntilExit()
        }
        try FileManager.default.removeItem(at: home)
    }

    /// CI names the binary; elsewhere cargo's debug build is used where
    /// there is one.
    private func binary() throws -> URL {
        if let named = ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_BINARY"] {
            return URL(filePath: named)
        }
        let built = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../target/debug/switchboard").standardizedFileURL
        guard FileManager.default.isExecutableFile(atPath: built.path) else {
            throw XCTSkip("no server to attach to: cargo build makes \(built.path)")
        }
        return built
    }

    /// A server of the test's own, as tests/common starts one.
    private func startServer() throws -> Server {
        let state = home.appending(path: "s")
        try "PS1='$ '\n".write(to: home.appending(path: ".profile"), atomically: true, encoding: .utf8)
        let settings = home.appending(path: ".config/switchboard")
        try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
        try #"{"theme":"dark","routines":false,"slack":false,"standup_note":false}"#
            .write(to: settings.appending(path: "settings.json"), atomically: true, encoding: .utf8)
        let environment = [
            "HOME": home.path, "PATH": "/usr/bin:/bin", "SWITCHBOARD_STATE_DIR": state.path,
            "SHELL": "/bin/sh", "ENV": "", "PS1": "$ ", "SWITCHBOARD_PRESENCE": "unknown",
            "SWITCHBOARD_CHECKOUT": "", "SWITCHBOARD_MAIN_CLONE": "", "LANG": "en_US.UTF-8",
        ]
        let binary = try binary()
        let process = Process()
        process.executableURL = binary
        process.arguments = ["server"]
        process.environment = environment
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        try process.run()
        self.process = process
        let server = Server(binary: binary, environment: environment, home: home)
        try wait("the server") { server.isRunning }
        return server
    }

    private func wait(_ what: String, until isDone: () -> Bool) throws {
        let deadline = Date.now.addingTimeInterval(30)
        while !isDone() {
            guard Date.now < deadline else { throw Late(what: what) }
            RunLoop.main.run(until: .now.addingTimeInterval(0.02))
        }
    }

    private struct Late: Error { let what: String }

    /// What a window attached to the server holds.
    private final class Window {
        var connection: Connection?
        var cells = Cells()
        var screen: Screen?
        var history: History?
        var keys: KeyTable?
        var commands: [Command] = []
        var palettes = 0
        /// The views mission control was to open on, and how often to close.
        var opened: [Viewing] = []
        var closes = 0
        var boxes: Boxes?
        var mission: Mission?
        var end: Connection.End?
        var previewed: [String]?
        var isSpotlightOn: Bool?
        var hellos = 0

        init(_ server: Server, home: URL, patience: Double = Connection.patience) {
            let size = GridSize(cols: 90, rows: 24, xpixel: 1440, ypixel: 840)
            connection = Connection(
                to: server, size: size, home: home, patience: patience,
                receive: { [weak self] in self?.take($0) }, end: { [weak self] in self?.end = $0 })
        }

        private func take(_ message: FromServer) {
            switch message {
            case .screen(let screen):
                self.screen = screen
                _ = cells.take(screen)
            case .history(let history): self.history = history
            case .keys(let keys): self.keys = keys
            case .commands(let commands): self.commands = commands
            case .palette: palettes += 1
            case .openView(let viewing): opened.append(viewing)
            case .closeViews: closes += 1
            case .preview(let files): previewed = files
            case .spotlight(let on): isSpotlightOn = on
            case .boxes(let boxes): self.boxes = boxes
            case .mission(let mission): self.mission = mission
            case .hello: hellos += 1
            default: break
            }
        }

        func shows(_ text: String) -> Bool {
            cells.rows.contains { $0.map(\.text).joined().contains(text) }
        }

        func type(_ text: String) {
            for scalar in text.unicodeScalars { connection?.send(.key(Key(.char(scalar)))) }
            connection?.send(.key(Key(.named("Enter"))))
        }
    }

    func testTheNextBuildOfTheServerIsHeardOf() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") }
        XCTAssertEqual(window.hellos, 0)
        XCTAssertNil(server.upgrade(to: nil, isStillTooOld: false))
        try wait("the next build's hello") { window.hellos == 1 }
        window.type("echo from''-here")
        try wait("the same connection") { window.shows("from-here") }
    }

    func testTwoWindowsShowTheSamePaneAndBothTypeInIt() throws {
        let server = try startServer()
        let one = Window(server, home: home), two = Window(server, home: home)
        try wait("a prompt in each") { one.shows("$") && two.shows("$") }
        one.type("echo from''-one")
        try wait("what one typed") { one.shows("from-one") && two.shows("from-one") }
        two.connection?.send(.paste("echo from''-two"))
        two.type("")
        try wait("what two pasted") { one.shows("from-two") }
        XCTAssertEqual(one.screen?.light, false)
        XCTAssertEqual(one.screen?.title?.isEmpty, false)
    }

    func testTheMenuBarsCommandsAndTypedTextReachTheServer() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("the commands") { !window.commands.isEmpty && window.shows("$") }
        let keys = try XCTUnwrap(window.keys)
        let claude = try XCTUnwrap(window.commands.first { $0.name == "focus-claude" })
        XCTAssertEqual(keys.meta, .option)
        XCTAssertEqual(claude.key, Key(.char("c"), Mods(alt: true)))
        XCTAssertEqual(keys.bound[try XCTUnwrap(claude.key)], Key(.char("c"), Mods(alt: true)))
        // Each has a key a menu can show, in the form the app looks one up by.
        for pressed in keys.bound.keys {
            XCTAssertEqual(pressed.normalized, pressed)
            XCTAssertNotNil(pressed.equivalent(keys.meta))
        }
        for name in Command.macs.keys {
            XCTAssertTrue(window.commands.contains { $0.name == name && !$0.hidden }, name)
        }
        let menus = CommandMenus(window.commands)
        XCTAssertTrue(menus.bar.contains { $0.title == "Tabs" })
        for key in KeyMap.keys(typing: "echo 日本é''x") { window.connection?.send(.key(key)) }
        window.connection?.send(.program(Key(.named("Enter"))))
        try wait("the text") { window.cells.rows.contains { $0.map(\.text).joined().contains("本éx") } }
        window.connection?.send(.commands)
        window.connection?.send(.copy)
        window.connection?.send(.run("split-right"))
        try wait("two panes") { window.screen?.panes.count == 2 }
    }

    func testADropIsTypedAFileIsPreviewedAndSpotlightIsOff() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") }
        try wait("the setting") { window.isSpotlightOn == false }
        XCTAssertNil(server.notes([]))
        XCTAssertEqual(server.tabs()?.count, 1)
        let area = try XCTUnwrap(window.screen?.panes.first)
        window.connection?.send(.paste("echo "))
        let file = home.appending(path: "it's a drop.png")
        try Data("not much of one".utf8).write(to: file)
        XCTAssertTrue(server.paste(try XCTUnwrap(Drops.typed([file])), into: area.pane))
        window.type("")
        try wait("the path as the shell reads it") { window.shows("/it's a drop.png") }
        XCTAssertNotNil(
            output(
                of: server.binary, ["preview", file.path], environment: server.environment,
                seconds: 30))
        try wait("the file") { window.previewed == [file.path] }
    }

    func testAPaneScrollsAndTheServerFollows() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") }
        window.type("seq 1 200; echo do''ne")
        try wait("the rows") { window.shows("done") }
        let area = try XCTUnwrap(window.screen?.panes.first)
        XCTAssertTrue(area.scrolls)
        var scroll = PaneScroll(pane: area.pane)
        XCTAssertNil(scroll.move(back: 3.5))
        window.connection?.send(.scroll(pane: area.pane, rows: 0))
        try wait("the pane's rows") { window.history != nil }
        let live = try XCTUnwrap(window.history)
        let rows = try XCTUnwrap(scroll.take(live, isAnswering: true))
        window.connection?.send(.scroll(pane: area.pane, rows: rows))
        try wait("the pane 4 rows back") { window.history?.top == live.live - 4 }
        XCTAssertNil(scroll.take(try XCTUnwrap(window.history), isAnswering: true))
        XCTAssertEqual(scroll.position, Double(live.live) - 3.5)
        // The numbers follow one another in the rows it was given.
        let given = Cells(try XCTUnwrap(window.history), cols: area.cols).rows
            .compactMap { Int($0.map(\.text).joined().trimmingCharacters(in: .whitespaces)) }
        XCTAssertGreaterThan(given.count, area.rows)
        XCTAssertEqual(given, Array(given[0]..<given[0] + given.count))
    }

    func testABoxIsDescribedAndMissionControlIsTheAppsToOpen() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") }
        // The palette is the app's own.
        window.connection?.send(.key(Key(.char("p"), Mods(alt: true))))
        try wait("the palette asked for") { window.palettes == 1 }
        XCTAssertEqual(window.boxes?.shown.isEmpty ?? true, true)
        window.connection?.send(.run("sidebar-repo"))
        try wait("a list") {
            if case .list(let list) = window.boxes?.shown.first?.what { !list.rows.isEmpty } else { false }
        }
        let list = try XCTUnwrap(window.boxes?.shown.first)
        window.connection?.send(.act(box: list.id, .close))
        try wait("it closed") { window.boxes?.shown.isEmpty == true }

        window.connection?.send(.key(Key(.char(" "), Mods(alt: true))))
        try wait("mission control asked for") { window.opened == [Viewing(view: "tabs")] }
        window.connection?.send(.viewing(Viewing(view: "settings", filter: "sidebar")))
        window.connection?.send(.key(Key(.char(" "), Mods(alt: true))))
        try wait("it closed") { window.closes == 1 }
        XCTAssertNil(window.mission)
        window.connection?.send(.closedViews)
        window.connection?.send(.key(Key(.char(" "), Mods(alt: true))))
        try wait("it opened again, the connection still there") { window.opened.count == 2 }
    }

    /// The app's side of the core protocol, as a window attached holds it.
    private final class Front {
        var client: CoreClient?
        var questions: [Core.Question] = []
        var done: [Core.Done] = []
        var refused: [String] = []
        var end: Connection.End?

        init(_ server: Server, patience: Double = Connection.patience) {
            client = CoreClient(
                to: server, patience: patience,
                told: { [weak self] in self?.take($0) }, end: { [weak self] in self?.end = $0 })
        }

        private func take(_ told: CoreClient.Told) {
            switch told {
            case .ask(let question): questions.append(question)
            case .takeDown(let id): questions.removeAll { $0.id == id }
            case .done(let now): done.append(now)
            case .refused(let why): refused.append(why)
            case .changed, .show, .copy, .read: break
            }
        }

        /// The first question, taken off those waiting.
        func next() -> Core.Question { questions.removeFirst() }
    }

    func testThePalettesActionsRunOverTheCoreProtocol() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") && !window.commands.isEmpty }
        // The last tab's closing would end the workspace.
        let first = window.screen?.tab
        window.connection?.send(.run("new-tab"))
        try wait("another tab") { window.screen?.tab != first && window.shows("$") }
        let front = Front(server)
        try wait("the tab") {
            front.client?.welcome != nil && window.screen?.tab.flatMap { front.client?.tab($0) } != nil
        }
        let client = try XCTUnwrap(front.client)
        let tab = try XCTUnwrap(window.screen?.tab), pane = try XCTUnwrap(window.screen?.pane)
        client.look(at: Core.Looking(tab: tab, focused: true))

        var palette = Palette(at: Palette.Place(tab: tab, pane: pane, holding: client.tab(tab)))
        XCTAssertEqual(palette.place.targets, [.nothing, .tab(tab), .pane(pane)])
        var offers: [Core.Target: [Core.Offer]] = [:]
        func ask() throws {
            offers = [:]
            for target in palette.place.targets { client.offers(on: target) { offers[target] = $0 } }
            try wait("the offers") { offers.count == 3 }
            palette.update(
                commands: window.commands, keys: window.keys, actions: client.actions,
                allowed: client.welcome?.actions ?? [], offers: offers)
        }
        try ask()
        let row = { (action: String) in
            palette.rows.first { if case .action(action, _) = $0.does { true } else { false } }
        }
        XCTAssertEqual(row("close-tab")?.key, "⌘W")
        XCTAssertEqual(row("new-claude")?.key, "⌘T")
        XCTAssertNil(row("close-tab")?.whyNot)
        XCTAssertNotNil(row("unflag")?.whyNot, "it isn't flagged")
        XCTAssertNil(row("run-in-app"))
        XCTAssertEqual(Set(palette.rows.map(\.id)).count, palette.rows.count, "each once")
        XCTAssertFalse(palette.rows.contains { $0.does == .command("close-tab") })
        XCTAssertTrue(palette.rows.contains { $0.does == .command("mission-control") })
        XCTAssertNotNil(palette.form(for: try XCTUnwrap(row("new-claude"))))

        client.run("unflag", on: .tab(tab))
        try wait("why not") { front.refused.count == 1 }
        client.run("flag", on: .tab(tab))
        try wait("the flag") { client.tab(tab)?.flagged == true }
        try ask()
        XCTAssertNil(row("unflag")?.whyNot)

        // A program running in the window's own tab is asked about.
        window.type("sleep 600")
        try wait("the question") {
            try? ask()
            return offers[.tab(tab)]?.contains { $0.action == "close-tab" && $0.asks } == true
        }
        client.run("close-tab", on: .tab(tab))
        try wait("the question") { !front.questions.isEmpty }
        let question = front.next()
        XCTAssertTrue(question.ends)
        client.answer(question.id, .closed)
        client.run("close-tab", on: .tab(tab))
        try wait("it again") { !front.questions.isEmpty }
        XCTAssertNotNil(client.tab(tab), "closed with no yes")
        let again = front.next()
        client.answer(again.id, .choice(try XCTUnwrap(again.yes)))
        try wait("the tab closed") { client.tab(tab) == nil }
    }

    func testPairingAPhoneIsAskedForItsCodeInTheApp() throws {
        let server = try startServer()
        let window = Window(server, home: home)
        try wait("a prompt") { window.shows("$") }
        let front = Front(server)
        try wait("a welcome") { front.client?.welcome != nil }
        let client = try XCTUnwrap(front.client)
        client.look(at: Core.Looking(tab: window.screen?.tab, focused: true))
        client.run("pair-phone", on: .nothing, given: ["device": ["iPhone"]])
        try wait("the question and its job") {
            !front.questions.isEmpty && client.underWay.count == 1
        }
        let question = front.next()
        XCTAssertEqual(question.takes, .words)
        client.answer(question.id, .closed)
        try wait("its end") { client.underWay.isEmpty && !front.refused.isEmpty }
    }

    func testACoreProtocolOfAnotherVersionSaysWhichSideIsTooOld() throws {
        for (version, remedy) in [
            (Core.version - 1, Status.Remedy.upgrade), (Core.version + 1, .updateApp),
        ] {
            try? FileManager.default.removeItem(at: home.appending(path: "s"))
            let said = #"{"type":"version","version":\#(version)}"#
            let server = try oldServer(
                #"printf '\004\000\000\000\0\#(String(said.count, radix: 8))%s' '\#(said)' "#
                    + #"| exec /usr/bin/nc -lU "$SWITCHBOARD_STATE_DIR/sock""#)
            let front = Front(server)
            try wait("the end") { front.end != nil }
            let end = try XCTUnwrap(front.end)
            XCTAssertEqual(end, .otherVersion(version, speaks: Core.version))
            XCTAssertEqual(
                Status.after(end, wasUpgraded: false, wasAppUpdated: false, isRelease: true).remedy,
                remedy)
            process?.terminate()
            process?.waitUntilExit()
        }
    }

    /// A server standing in for one from before the native protocol.
    private func oldServer(_ script: String) throws -> Server {
        let binary = try program(script, at: home.appending(path: "bin/switchboard"))
        let server = Server(
            binary: binary,
            environment: [
                "HOME": home.path, "PATH": "/usr/bin:/bin",
                "SWITCHBOARD_STATE_DIR": home.appending(path: "s").path,
            ], home: home)
        try FileManager.default.createDirectory(
            at: home.appending(path: "s"), withIntermediateDirectories: true)
        let process = Process()
        process.executableURL = binary
        process.environment = server.environment
        try process.run()
        self.process = process
        try wait("the socket") {
            FileManager.default.fileExists(atPath: home.appending(path: "s/sock").path)
        }
        return server
    }

    func testAServerThatDrawsForATerminalIsTooOld() throws {
        let server = try oldServer(
            #"printf '\001\000\000\000\001x' | exec /usr/bin/nc -lU "$SWITCHBOARD_STATE_DIR/sock""#)
        let window = Window(server, home: home)
        try wait("the end") { window.end != nil }
        XCTAssertEqual(window.end, .serverTooOld)
        XCTAssertNil(window.screen)
        XCTAssertEqual(
            Status.after(
                .serverTooOld, wasUpgraded: false, wasAppUpdated: false, isRelease: true
            ).remedy, .upgrade)
    }

    func testAServerThatNeverAnswersIsTooOld() throws {
        let server = try oldServer(
            #"sleep 30 | exec /usr/bin/nc -lU "$SWITCHBOARD_STATE_DIR/sock""#)
        let window = Window(server, home: home, patience: 0.3)
        try wait("the end") { window.end != nil }
        XCTAssertEqual(window.end, .serverTooOld)
    }

    func testAServerOfAnotherVersionIsSaidAndNothingAfterIt() throws {
        let hello = #"{"Native":{"Hello":{"version":9}}}"#
        let server = try oldServer(
            #"printf '\002\000\000\000\0\#(String(hello.count, radix: 8))%s' '\#(hello)' "#
                + #"| exec /usr/bin/nc -lU "$SWITCHBOARD_STATE_DIR/sock""#)
        let window = Window(server, home: home)
        try wait("the end") { window.end != nil }
        let other = Connection.End.otherVersion(9, speaks: Wire.version)
        XCTAssertEqual(window.end, other)
        XCTAssertEqual(
            Status.after(other, wasUpgraded: false, wasAppUpdated: false, isRelease: true).remedy,
            .updateApp)
        XCTAssertEqual(
            Status.after(other, wasUpgraded: false, wasAppUpdated: true, isRelease: true).remedy,
            .tryAgain)
    }

    func testAnUpgradeThatFailsSaysWhy() throws {
        let binary = try program(
            #"[ "$1" = upgrade ] && echo "no such command" >&2; exit 1"#,
            at: home.appending(path: "bin/switchboard"))
        let server = Server(binary: binary, environment: [:], home: home)
        XCTAssertEqual(server.upgrade(to: nil, isStillTooOld: false), "no such command\n")
    }
}
