import AppKit
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// The workspace's window against a real server: its own arrangement of the
/// panes, what is typed, selected and asked in them, by its keys and mouse.
final class WorkspaceTests: XCTestCase {
    /// Puts nothing on the screen.
    private final class Stage: NSWindow {
        override func makeKeyAndOrderFront(_ sender: Any?) {}
        override var isKeyWindow: Bool { true }
        override func addChildWindow(_ child: NSWindow, ordered place: NSWindow.OrderingMode) {}
        override func beginSheet(
            _ sheet: NSWindow, completionHandler handler: ((NSApplication.ModalResponse) -> Void)? = nil
        ) {}
    }

    private var home: URL!
    private var process: Process?
    private var defaults: UserDefaults!
    private let pasteboard = NSPasteboard.withUniqueName()
    private var suite = ""
    private var window: NSWindow!
    private var workspace: WorkspaceView!
    private var connection: Connection?
    private var actions: Actions!
    private var mission: MissionControlPresenter!
    private var sent: [ToServer] = []
    private var told: [ToServer?] = []
    private var looking = Actions.InFront()
    private var saying: [String] = []
    private var boxesUp = 0

    override func setUpWithError() throws {
        _ = NSApplication.shared
        // Short, since a socket's path can be only so long.
        home = URL(filePath: "/tmp/sbw-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        suite = "switchboard-tests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDownWithError() throws {
        actions?.stop()
        connection?.close()
        process?.terminate()
        process?.waitUntilExit()
        defaults.removePersistentDomain(forName: suite)
        try FileManager.default.removeItem(at: home)
    }

    private struct Late: Error { let what: String }

    private func wait(_ what: String, until isDone: () -> Bool) throws {
        let deadline = Date.now.addingTimeInterval(30)
        while !isDone() {
            guard Date.now < deadline else {
                try picture("late")
                throw Late(what: "\(what), with \(panes().map(words)) after \(sent.suffix(3))")
            }
            RunLoop.main.run(until: .now.addingTimeInterval(0.02))
        }
    }

    private func startServer() throws -> Server {
        let named = ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_BINARY"]
        let built = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../target/debug/switchboard").standardizedFileURL
        let binary = named.map { URL(filePath: $0) } ?? built
        guard FileManager.default.isExecutableFile(atPath: binary.path) else {
            throw XCTSkip("no server to attach to: cargo build makes \(built.path)")
        }
        let settings = home.appending(path: ".config/switchboard")
        try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
        try #"{"theme":"dark","routines":false,"slack":false,"standup_note":false,"browser_view":true}"#
            .write(to: settings.appending(path: "settings.json"), atomically: true, encoding: .utf8)
        let environment = [
            "HOME": home.path, "PATH": "/usr/bin:/bin",
            "SWITCHBOARD_STATE_DIR": home.appending(path: "s").path, "SHELL": "/bin/sh", "ENV": "",
            "PS1": "$ ", "SWITCHBOARD_PRESENCE": "unknown", "SWITCHBOARD_CHECKOUT": "",
            "SWITCHBOARD_MAIN_CLONE": "", "LANG": "en_US.UTF-8",
        ]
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

    private func open(_ server: Server) throws {
        workspace = WorkspaceView(pictures: Pictures(), defaults: defaults, pasteboard: pasteboard)
        window = Stage(
            contentRect: NSRect(x: 0, y: 0, width: 1232, height: 826),
            styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        actions = Actions(
            Actions.Outside(
                send: { [weak self] in self?.connection?.send($0) }, openLink: { _ in }, show: { _ in },
                window: { [window] in window! }, welcomed: {}, end: { XCTFail("\($0)") },
                leaveMission: { [weak self] in self?.mission.leave() },
                partsChanged: { [weak self] in self?.mission.hold($0) },
                changed: { [weak self] in
                    self?.workspace.client = $0
                    self?.workspace.changed()
                },
                drew: { [weak self] in self?.workspace.drew($0, $1) },
                go: { [weak self] in self?.workspace.go(to: $0, $1) }))
        actions.isWorkspaceInFront = true
        workspace.outside.send = { [weak self] in
            self?.sent.append($0)
            self?.connection?.send($0)
        }
        workspace.outside.looks = { [weak self] in
            self?.looking = $0
            self?.actions.inFront = $0
        }
        workspace.outside.openTabMenu = { [weak self] in self?.actions.tabMenu.open(of: $0, toGo: $1, at: $2) }
        workspace.outside.say = { [weak self] in self?.saying.append($0) }
        workspace.outside.openRepositories = { [weak self] in self?.actions.tabMenu.open($0, pick: $1) }
        workspace.outside.filtered = { [weak self] in self?.mission.filterChanged() }
        workspace.outside.told = { [weak self] in self?.told.append(self?.sent.last) }
        mission = MissionControlPresenter(
            MissionControlPresenter.Outside(
                send: { [weak self] in self?.workspace.outside.send($0) }, on: { [weak self] in self?.workspace.on },
                actions: actions, keys: { [weak self] in self?.workspace.typing.keys() }, openLink: { _ in },
                changed: { [weak self] in self?.workspace.focusChanged() }),
            pictures: Pictures(), over: workspace, kept: defaults)
        window.contentView = workspace
        window.makeFirstResponder(workspace)
        connection = Connection(
            to: server, size: workspace.grid(in: window), home: home,
            receive: { [weak self] message in
                guard let self else { return }
                if case .commands(let commands) = message { (workspace.commands, actions.commands) = (commands, commands) }
                if case .boxes(let boxes) = message { boxesUp = boxes.shown.count }
                if case .openView(let viewing) = message { mission.open(viewing) }
                if case .closeViews = message { mission.closed() }
                workspace.take(message)
                if case .look = message, workspace.client == nil { actions.connect(to: server) }
            }, end: { _ in })
        try wait("a prompt") { self.shows("$") }
        XCTAssertEqual(told.count, 1, "what waits for the server to know its front goes once")
        guard case .here = told.first ?? nil else { return XCTFail("\(told)") }
    }

    /// Keeps a picture of the window, for a person to look at, where
    /// `SWITCHBOARD_TEST_PICTURES` names a folder.
    private func picture(_ name: String, of its: NSView? = nil) throws {
        guard let folder = ProcessInfo.processInfo.environment["SWITCHBOARD_TEST_PICTURES"],
            let view = its ?? workspace, let image = view.bitmapImageRepForCachingDisplay(in: view.bounds)
        else { return }
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        view.cacheDisplay(in: view.bounds, to: image)
        try image.representation(using: .png, properties: [:])?
            .write(to: URL(filePath: folder).appending(path: "\(name).png"))
    }

    private func panes(in view: NSView? = nil) -> [PaneView] {
        (view ?? workspace).subviews.compactMap { $0 as? PaneView }.sorted { $0.frame.minX < $1.frame.minX }
    }

    private func words(_ pane: PaneView) -> [String] {
        (pane.grid.text?.grid.cells.rows ?? []).map { $0.map(\.text).joined() }
    }

    private func shows(_ text: String) -> Bool {
        panes().contains { words($0).contains { $0.contains(text) } }
    }

    private func type(_ text: String) {
        workspace.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
        workspace.sendKey(.key(Key(.named("Enter"))))
    }

    private func press(_ scalar: Unicode.Scalar, _ mods: Mods = Mods()) {
        workspace.sendKey(.key(Key(.char(scalar), mods)))
    }

    private func mouse(
        _ type: NSEvent.EventType, _ pane: PaneView, col: Int, row: Int, clicks: Int = 1
    ) throws -> NSEvent {
        let metrics = workspace.painter.metrics
        let at = NSPoint(
            x: (CGFloat(col) + 0.5) * metrics.width, y: (CGFloat(row) + 0.5) * metrics.height)
        return try XCTUnwrap(
            NSEvent.mouseEvent(
                with: type, location: pane.grid.convert(at, to: nil), modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: clicks,
                pressure: 1))
    }

    func testPanesAreArrangedTypedInSelectedAndScrolled() throws {
        try open(try startServer())
        let first = try XCTUnwrap(panes().first)
        try wait("its size") { self.looking.panes.first?.cols == first.grid.size.cols }
        try wait("the pane as large") { first.grid.text?.grid.cols == first.grid.size.cols }
        type("seq 1 300; echo do''ne")
        try wait("the rows") { self.shows("done") }

        // Scrolled back, the rows of the history are read and drawn.
        workspace.take(.perform("copy-mode"))
        press("g")
        try wait("the oldest rows") { first.grid.text?.line(2)?.cells.first?.text == "2" }
        XCTAssertEqual(first.grid.text?.position, 0)
        press("j")
        press("V")
        press("j")
        press("j")
        press("y")
        try wait("the rows copied") { self.pasteboard.string(forType: .string) == "1\n2\n3" }
        XCTAssertEqual(first.grid.text?.isLive, true)

        // Another tab in front leaves it scrolled where it is, as the
        // workspace's keys do; what is typed in it doesn't.
        first.grid.scroll { $0.move(back: 50) }
        let place = try XCTUnwrap(first.grid.text?.position)
        XCTAssertLessThan(place, Double(first.grid.text?.grid.history ?? 0))
        first.grid.mouseDown(with: try mouse(.leftMouseDown, first, col: 0, row: 1))
        first.grid.mouseDragged(with: try mouse(.leftMouseDragged, first, col: 2, row: 3))
        first.grid.mouseUp(with: try mouse(.leftMouseUp, first, col: 2, row: 3))
        XCTAssertTrue(first.grid.hasSelection)
        let shapes = first.grid.text?.renumberings
        let tab = try XCTUnwrap(workspace.on?.tab)
        workspace.outside.send(.run("new-tab", on: workspace.on))
        try wait("another tab") { self.workspace.on?.tab != tab && self.workspace.on?.pane != nil }
        workspace.sendKey(.key(Key(.char("1"), Mods(alt: true))))
        try wait("the first again") { self.panes().first === first }
        // Its rows sent again are at the size they had.
        RunLoop.main.run(until: .now + 1)
        XCTAssertEqual(first.grid.text?.renumberings, shapes)
        XCTAssertTrue(first.grid.hasSelection)
        press("w", Mods(ctrl: true))
        press("l")
        XCTAssertEqual(first.grid.text?.position, place)
        press(" ")
        XCTAssertEqual(first.grid.text?.isLive, true)

        // Its rows are searched, and gone to when the server says.
        workspace.take(.perform("copy-mode"))
        for scalar in "/^12.$".unicodeScalars { press(scalar) }
        XCTAssertEqual(first.grid.copyMode?.line, "/^12.$▏")
        try picture("search")
        workspace.sendKey(.key(Key(.named("Enter"))))
        try wait("the match") {
            first.grid.text?.line(first.grid.copyMode?.cursor.row ?? 0)?.cells.prefix(3).map(\.text) == ["1", "2", "0"]
        }
        press("q")
        workspace.take(.find(pane: first.pane, words: "299"))
        try wait("the words found") { first.grid.copyMode?.selection(in: first.grid.text!) != nil }
        press("y")
        try wait("the words copied") { self.pasteboard.string(forType: .string) == "299" }

        // Dragged over, then copied as Command-C does.
        type("clear; echo drag''ged over")
        try wait("the line") { self.words(first).first?.hasPrefix("dragged over") == true }
        first.grid.mouseDown(with: try mouse(.leftMouseDown, first, col: 0, row: 0))
        first.grid.mouseDragged(with: try mouse(.leftMouseDragged, first, col: 6, row: 0))
        first.grid.mouseUp(with: try mouse(.leftMouseUp, first, col: 6, row: 0))
        workspace.copy(nil)
        try wait("the word copied") { self.pasteboard.string(forType: .string) == "dragged" }

        workspace.outside.send(.run("split-right", on: workspace.on))
        try wait("two panes") { self.panes().count == 2 && self.looking.panes.count == 2 }
        let second = try XCTUnwrap(panes().last)
        try wait("the keys in it") { self.workspace.on?.pane == second.pane }
        type("echo sec''ond")
        try wait("what was typed") { self.words(second).contains { $0.hasPrefix("second") } }
        XCTAssertFalse(words(first).contains { $0.contains("second") })
        try wait("it listed") { self.workspace.client?.inOrder.first?.panes.count == 2 }
        try picture("panes")

        workspace.take(.perform("select-pane-left"))
        XCTAssertEqual(workspace.on?.pane, first.pane)
        let width = first.frame.width
        workspace.take(.perform("resize-right-5"))
        XCTAssertGreaterThan(first.frame.width, width)
        workspace.take(.perform("zoom"))
        XCTAssertEqual(panes().map(\.pane), [first.pane])
        workspace.take(.perform("zoom"))

        // The palette's command, by way of the server, takes one off.
        workspace.outside.send(.run("take-pane-off", on: workspace.on))
        try wait("the first off the screen") { self.panes().map(\.pane) == [second.pane] }
        XCTAssertEqual(workspace.client?.inOrder.first?.panes.count, 2, "left running")
        workspace.go(to: try XCTUnwrap(workspace.on).tab, first.pane)
        XCTAssertEqual(panes().count, 2)

        // The sidebar has no row for a pane, so a step is to the next tab.
        workspace.take(.perform("focus-sidebar"))
        XCTAssertNil(workspace.on?.pane)
        let tabInFront = workspace.on?.tab
        press("j")
        XCTAssertNotEqual(workspace.on?.tab, tabInFront)
        press("k")
        XCTAssertEqual(workspace.on?.tab, tabInFront)
        XCTAssertEqual(panes().count, 2)
        // A pane header's menu takes one off, the sidebar keeping the keys.
        let menu = workspace.menu(for: first.pane)
        menu.performActionForItem(at: menu.indexOfItem(withTitle: "Take Off the Screen"))
        XCTAssertEqual(panes().map(\.pane), [second.pane], "the first is left running")
        // The only one there stays, the sidebar still with the keys.
        let sound = Beep.play
        Beep.play = {}
        workspace.take(.perform("take-pane-off"))
        Beep.play = sound
        XCTAssertEqual(panes().map(\.pane), [second.pane])
        XCTAssertTrue(workspace.sidebar.hasKeys)
        // A command there is for the pane in front, named before it alone.
        let inFront = try XCTUnwrap(workspace.on).tab, noPane = On(tab: inFront, pane: nil)
        let key = Key(.char("Q"))
        XCTAssertEqual(sent.last, .here(noPane))
        press("Q")
        XCTAssertEqual(
            Array(sent.suffix(3)), [.here(On(tab: inFront, pane: second.pane)), .here(noPane), .key(key, on: noPane)])
        try picture("sidebar")
        workspace.go(to: inFront, first.pane)
        XCTAssertEqual(workspace.on?.pane, first.pane)
        XCTAssertEqual(panes().count, 2)

        // Its key again gives the keys back, and a row's commands name the row.
        workspace.take(.perform("focus-sidebar"))
        XCTAssertNil(workspace.on?.pane)
        press("f", Mods(alt: true))
        let row = On(tab: try XCTUnwrap(workspace.on).tab, pane: nil)
        try wait("the row's tab flagged") { self.sent.contains(.listed("toggle-pin", on: row)) }
        workspace.take(.perform("focus-sidebar"))
        XCTAssertEqual(workspace.on?.pane, first.pane)

        // One with nothing to do in the app beeps, which no test sounds.
        var beeps = 0
        let usual = Beep.play
        defer { Beep.play = usual }
        Beep.play = { beeps += 1 }
        workspace.take(.perform("nothing-of-the-apps"))
        XCTAssertEqual(beeps, 1)

        // Tabs yet to come over a new connection leave the sidebar its keys.
        workspace.take(.perform("focus-sidebar"))
        let client = workspace.client
        workspace.client = nil
        workspace.changed()
        workspace.client = client
        workspace.changed()
        XCTAssertNil(workspace.on?.pane)

        // The coordinator goes beside the panes, and takes the keys from the
        // sidebar; without them, what is typed is the panes' again.
        let right = try XCTUnwrap(panes().last).frame.maxX
        try showCoordinator(hasKeys: true)
        let its = try XCTUnwrap(workspace.subviews.compactMap { $0 as? CellsView }.first)
        XCTAssertLessThan(try XCTUnwrap(panes().last).frame.maxX, its.frame.minX)
        XCTAssertNotNil(workspace.on?.pane)
        XCTAssertFalse(workspace.takes(pasted: "for it"))
        workspace.take(.perform("copy-mode"))
        XCTAssertFalse(workspace.takes(Key(.char("j"))), "its key, not copy mode's")
        try showCoordinator(hasKeys: false)
        XCTAssertTrue(workspace.takes(Key(.char("q"))))
        try picture("coordinator")
        workspace.take(.boxes(try JSONDecoder().decode(Boxes.self, from: Data(#"{"front":"Main","shown":[]}"#.utf8))))
        XCTAssertNil(its.superview)
        XCTAssertEqual(try XCTUnwrap(panes().last).frame.maxX, right)

        // Kept for the next window.
        let next = WorkspaceView(pictures: Pictures(), defaults: defaults, pasteboard: pasteboard)
        next.client = workspace.client
        next.changed()
        XCTAssertEqual(next.on, workspace.on)
        next.client = nil
    }

    private func key(_ named: String) { workspace.sendKey(.key(Key(.named(named)))) }

    private func menuKey(_ code: UInt16, _ typed: String = "", _ held: NSEvent.ModifierFlags = []) throws {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: 0, windowNumber: 0, context: nil,
                characters: typed, charactersIgnoringModifiers: typed, isARepeat: false, keyCode: code))
        XCTAssertEqual(actions.tabMenu.shown?.panel.press(event), true)
    }

    /// Whether a key pressed while a page has the keys is kept from it.
    private func pageTakes(_ code: UInt16, _ typed: String, _ held: NSEvent.ModifierFlags = []) throws -> Bool {
        workspace.pageTakes(try keyDown(code, typed, held))
    }

    private func keyDown(_ code: UInt16, _ typed: String, _ held: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: typed,
                charactersIgnoringModifiers: typed, isARepeat: false, keyCode: code))
    }

    func testTheHandShowsWhereAClickOpensALinkInAPane() throws {
        try open(try startServer())
        let pane = try XCTUnwrap(panes().first)
        let under = { (col: Int, held: NSEvent.ModifierFlags) -> Pointer.Under in
            Pointer.under(in: self.window, at: try! self.mouse(.mouseMoved, pane, col: col, row: 0).locationInWindow, held)
        }
        type("clear; echo see https://exam''ple.com now")
        try wait("the link") { self.words(pane).first?.hasPrefix("see https://example.com now") == true }
        XCTAssertEqual(under(6, .command), .pointed(.pointingHand))
        XCTAssertEqual(under(6, []), .pointed(.iBeam), "with no key held")
        XCTAssertEqual(under(6, [.command, .control]), .pointed(.iBeam), "the right button's click")
        XCTAssertEqual(under(1, .command), .pointed(.iBeam), "over text")
        XCTAssertEqual(under(25, .command), .pointed(.iBeam), "past the link")

        type("clear; printf '\\033[?1000hsee https://exam''ple.com now\\n'")
        try wait("a program with the mouse") {
            pane.grid.text?.grid.takesMouse == true && self.words(pane).first?.hasPrefix("see https://example.com") == true
        }
        XCTAssertEqual(under(6, .command), .pointed(.pointingHand))
        XCTAssertEqual(under(6, []), .pointed(.arrow))
        XCTAssertEqual(under(1, .command), .pointed(.arrow))
    }

    func testTheKeysThatMoveBetweenPanesDoFromAPage() throws {
        let server = try startServer()
        try open(server)
        let first = try XCTUnwrap(panes().first)
        type("'\(server.binary.path)' browse http://127.0.0.1:9/")
        try wait("the page") { self.panes().last?.page != nil }
        let beside = try XCTUnwrap(panes().last)
        let page = try XCTUnwrap(beside.page)
        workspace.pressed(beside.pane)
        try wait("the keys in it") { page.hasKeys }

        let before = sent.count
        for (code, typed) in [(4, "h"), (37, "l")] as [(UInt16, String)] {
            XCTAssertFalse(try pageTakes(code, typed), "the page's")
        }
        XCTAssertEqual(sent.count, before)

        // Twice, the page gets one, and what is typed next.
        XCTAssertTrue(try pageTakes(13, "w", .control))
        XCTAssertFalse(try pageTakes(13, "w", .control))
        XCTAssertFalse(try pageTakes(4, "h"))
        XCTAssertEqual(sent.count, before + 2)

        // So it does as macOS hands the keys over, the second again as WebKit
        // sends one the page has no use for.
        let second = try keyDown(13, "w", .control)
        for event in [try keyDown(13, "w", .control), second, second] { NSApp.sendEvent(event) }
        workspace.keyDown(with: second)
        XCTAssertEqual(sent.count, before + 4)
        XCTAssertFalse(try pageTakes(4, "h"))

        XCTAssertTrue(try pageTakes(13, "w", .control))
        XCTAssertTrue(try pageTakes(4, "h"))
        try wait("the keys in the pane beside it") { self.workspace.on?.pane == first.pane && !page.hasKeys }

        // One pressed in another pane leads nothing in the page.
        press("w", Mods(ctrl: true))
        workspace.pressed(beside.pane)
        try wait("the keys in the page again") { page.hasKeys }
        XCTAssertFalse(try pageTakes(4, "h"))
        workspace.pressed(first.pane)
        press("x")
        workspace.pressed(beside.pane)
        try wait("the keys in the page once it is done") { page.hasKeys }

        // At the right edge, round to the sidebar, as from a terminal pane.
        press("w", Mods(ctrl: true))
        press("l")
        try wait("where a terminal pane's go") { self.workspace.on?.pane != beside.pane }
        let round = workspace.on?.pane
        workspace.pressed(beside.pane)
        try wait("the keys in the page once more") { page.hasKeys }
        XCTAssertTrue(try pageTakes(13, "w", .control))
        XCTAssertTrue(try pageTakes(37, "l"))
        try wait("where the page's go") { self.workspace.on?.pane != beside.pane }
        XCTAssertEqual(workspace.on?.pane, round)
    }

    func testTheWorkspacesKeysWorkFromAPage() throws {
        let server = try startServer()
        try open(server)
        let first = try XCTUnwrap(panes().first)
        type("'\(server.binary.path)' browse http://127.0.0.1:9/")
        try wait("the page") { self.panes().last?.page != nil }
        let beside = try XCTUnwrap(panes().last)
        let page = try XCTUnwrap(beside.page)
        for (key, code, typed) in [("M-g", 5, "g"), ("M-Left", 123, "\u{F702}")] as [(String, UInt16, String)] {
            workspace.pressed(beside.pane)
            try wait("the keys in the page") { page.hasKeys }
            XCTAssertTrue(try pageTakes(code, typed, .option), key)
            try wait("the keys in the tab's pane by \(key)") { self.workspace.on?.pane == first.pane && !page.hasKeys }
        }
        XCTAssertNotNil(panes().last?.page, "the page still up")

        workspace.pressed(beside.pane)
        try wait("the keys in the page again") { page.hasKeys }
        let before = sent.count
        XCTAssertTrue(try pageTakes(18, "1", .option))
        XCTAssertTrue(try pageTakes(35, "p", .option))
        XCTAssertTrue(try pageTakes(49, " ", .option))
        XCTAssertEqual(sent.count, before + 3)
        XCTAssertFalse(try pageTakes(7, "x"), "the page's")
        XCTAssertEqual(sent.count, before + 3)
    }

    func testTheSidebarListsFindsAndActsOnTabs() throws {
        let server = try startServer()
        try open(server)
        let first = try XCTUnwrap(workspace.on?.tab)
        run(server, ["new-tab", "-d", "-n", "beta"])
        try wait("the other tab") { self.workspace.sidebar.sections.flatMap(\.tabs).count == 2 }
        let second = try XCTUnwrap(workspace.client?.inOrder.last?.id)
        let badges = Core.Badge.allCases.map(\.mark.symbol)
        XCTAssertEqual(badges.filter { NSImage(systemSymbolName: $0, accessibilityDescription: nil) == nil }, [])

        // Found by its name, and gone to.
        workspace.take(.perform("focus-sidebar"))
        workspace.insertText("/bet", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(workspace.sidebar.rows, [.tab(second)])
        XCTAssertEqual(workspace.on, On(tab: second, pane: nil), "in front as it is found")
        try picture("find")
        key("Enter")
        XCTAssertEqual(workspace.on?.tab, second)
        XCTAssertFalse(workspace.sidebar.hasKeys)

        // Moved onto, a tab comes to the front, and the next key moves on.
        workspace.take(.perform("select-pane-left"))
        let its = panes().map(\.pane)
        press("k")
        XCTAssertEqual(workspace.on, On(tab: first, pane: nil))
        XCTAssertNotEqual(panes().map(\.pane), its)
        XCTAssertTrue(workspace.sidebar.hasKeys)
        press("j")
        XCTAssertEqual(workspace.on, On(tab: second, pane: nil))
        XCTAssertEqual(panes().map(\.pane), its)
        press("k")

        // Its menu, on going there, then on what flags it.
        XCTAssertEqual(workspace.sidebar.on, On(tab: first, pane: nil))
        key("Enter")
        try wait("what can be done") { (self.actions.tabMenu.shown?.model.menu.options?.count ?? 0) > 3 }
        let menu = try XCTUnwrap(actions.tabMenu.shown?.model.menu)
        XCTAssertEqual(menu.shown[menu.chosen].does, .goTo(first))
        XCTAssertEqual(menu.shown[menu.chosen].key, "⌥1")
        let panel = try XCTUnwrap(actions.tabMenu.shown?.panel), top = panel.frame.maxY
        try wait("room for them") { panel.frame.height > 300 }
        XCTAssertEqual(panel.frame.maxY, top, accuracy: 1, "its top where it was")
        try picture("menu", of: actions.tabMenu.shown?.panel.contentView)
        let flag = try XCTUnwrap(menu.options?.first { $0.words.hasPrefix("Flag") }, "\(menu)")
        XCTAssertFalse(flag.key.isEmpty)
        try menuKey(3, "f", .option)
        XCTAssertNil(actions.tabMenu.shown)
        try wait("it flagged") { self.workspace.client?.tab(first)?.flagged == true }
        XCTAssertEqual(workspace.sidebar.sections.map(\.id), ["other"], "held where it was")
        try wait("the tip on flagging") { self.boxesUp == 1 }
        key("Esc")
        try wait("it gone") { self.boxesUp == 0 }
        XCTAssertTrue(workspace.sidebar.hasKeys, "which it keeps")
        workspace.prepare(for: .run("tab-status", on: workspace.on))
        XCTAssertEqual(workspace.sidebar.sections.map(\.id), ["flagged", "other"], "let go for its status to be set")
        key("Enter")
        try menuKey(18, "1", .option)
        XCTAssertEqual(workspace.on?.tab, first)

        // Hidden and shown by the setting, for the terminals too.
        let settings = home.appending(path: ".config/switchboard/settings.json")
        let isOn = {
            let all = (try? Data(contentsOf: settings)).flatMap { try? JSONSerialization.jsonObject(with: $0) }
            return (all as? [String: Any])?["sidebar"] as? Bool
        }
        let left = try XCTUnwrap(panes().first).frame.minX
        workspace.take(.perform("toggle-sidebar"))
        XCTAssertFalse(workspace.isSidebarOn, "at once")
        workspace.take(.perform("toggle-sidebar"))
        XCTAssertTrue(workspace.isSidebarOn, "each press counts")
        workspace.take(.perform("toggle-sidebar"))
        try wait("it hidden for the terminals") { isOn() == false }
        XCTAssertFalse(workspace.isSidebarOn)
        XCTAssertLessThan(try XCTUnwrap(panes().first).frame.minX, left)
        workspace.take(.perform("focus-sidebar"))
        XCTAssertEqual(saying, ["The sidebar is off"])
        let on = workspace.on
        workspace.take(.perform("select-pane-left"))
        XCTAssertEqual(workspace.on, on)
        XCTAssertFalse(workspace.sidebar.hasKeys)
        run(server, ["setting", "sidebar", "on"])
        try wait("it shown") { self.workspace.isSidebarOn }

        run(server, ["kill-tab", "-t", "@\(second)"])
        try wait("one tab") { self.workspace.sidebar.sections.flatMap(\.tabs).map(\.id) == [first] }
    }

    /// As the server says it, in place of a build.
    func testTheRestartsRowOpensItsStepsAndClearsAFailure() throws {
        try open(try startServer())
        let client = try XCTUnwrap(workspace.client)
        func hold(_ state: String) throws {
            let step = #"{"stage":"build","state":"going","detail":"212 of ~415","since":3000}"#
            let part = """
                {"type":"restart","restart":{"started":1000,"head":"main at 1a2b3c4","state":\(state),"steps":[\(step)]}}
                """
            client.parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
            workspace.changed()
        }
        try hold(#"{"type":"going","stage":"build","built":{"done":212,"of":415}}"#)
        XCTAssertEqual(workspace.sidebar.rows.first, .restart)
        try wait("its row drawn") { self.workspace.restartSteps.row.rect.height > 0 }
        try picture("restart")
        workspace.take(.perform("restart-steps"))
        XCTAssertTrue(workspace.restartSteps.isUp)
        type("echo un''der")
        try wait("what was typed") { self.shows("under") }
        workspace.sendKey(.key(Key(.named("Esc"), Mods(alt: true))))
        XCTAssertFalse(workspace.restartSteps.isUp)

        // Opened from the sidebar, which keeps its keys.
        workspace.take(.perform("focus-sidebar"))
        press("g")
        key("Enter")
        XCTAssertTrue(workspace.restartSteps.isUp)
        press("j")
        XCTAssertNotEqual(workspace.sidebar.chosen, .restart)
        press("g")
        key("Enter")
        XCTAssertFalse(workspace.restartSteps.isUp)
        workspace.take(.perform("focus-sidebar"))
        workspace.take(.perform("restart-steps"))
        workspace.take(.perform("hide-build-row"))
        XCTAssertFalse(workspace.restartSteps.isUp)
        XCTAssertNil(workspace.sidebar.restart)

        try hold(#"{"type":"failed","cargo":true,"why":"cargo build failed","lines":["error: one"]}"#)
        try picture("restart failed")
        workspace.take(.perform("restart-steps"))
        XCTAssertTrue(workspace.restartSteps.isUp)
        workspace.take(.perform("restart-steps"))
        XCTAssertFalse(workspace.restartSteps.isUp)
    }

    func testTheSidebarIsFilteredToARepositoryAndSoWhenOpenedAgain() throws {
        let server = try startServer()
        try open(server)
        let session = try XCTUnwrap(workspace.client?.inOrder.first?.session)
        for name in ["alpha", "beta"] {
            let folder = home.appending(path: "\(name)/.git")
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try "ref: refs/heads/main\n".write(to: folder.appending(path: "HEAD"), atomically: true, encoding: .utf8)
            run(server, ["new-tab", "-d", "-c", home.appending(path: name).path, "-n", name])
        }
        try wait("each tab's repository") {
            Set(self.workspace.client?.inOrder.compactMap(\.repository) ?? []).isSuperset(of: ["alpha", "beta"])
        }
        workspace.take(.perform("sidebar-repo"))
        let menu = try XCTUnwrap(actions.tabMenu.shown?.model.menu)
        XCTAssertEqual(menu.shown.last?.words, "Every repository")
        try picture("repositories", of: actions.tabMenu.shown?.panel.contentView)
        try menuKey(44, "/")
        for (code, typed) in [(0, "a"), (37, "l"), (35, "p")] as [(UInt16, String)] { try menuKey(code, typed) }
        try menuKey(36, "\r")
        XCTAssertNil(actions.tabMenu.shown)
        XCTAssertEqual(workspace.sidebar.repositoryName, "alpha")
        XCTAssertEqual(saying.last, "Sidebar: alpha only")
        XCTAssertEqual(workspace.sidebar.sections.last?.isFolded, true)
        let alpha = try XCTUnwrap(workspace.sidebar.repository)
        XCTAssertEqual(sent.last { if case .repositories = $0 { true } else { false } }, .repositories([session: alpha]))
        try picture("filtered")

        // A server saying hello, after an upgrade, is told again.
        sent = []
        workspace.take(.hello(version: Wire.version))
        XCTAssertTrue(sent.contains(.repositories([session: alpha])))

        connection?.close()
        told = []
        try open(server)
        try wait("the filter kept") { self.workspace.sidebar.repositoryName == "alpha" }
        workspace.take(.perform("sidebar-all"))
        XCTAssertNil(workspace.sidebar.repository)
        XCTAssertEqual(saying.last, "Sidebar: every repository")

        run(server, ["setting", "sidebar_reminders", "off"])
        let beta = try XCTUnwrap(workspace.client?.inOrder.first { $0.name == "beta" })
        run(server, ["set", "-t", "@\(beta.id)", "@remind_at", "\(Int(Date.now.timeIntervalSince1970) + 3600)"])
        try wait("it left out") { self.workspace.sidebar.leftOut == 1 }
        try picture("left out")
    }

    func testTheSidebarListsTheNotificationsUnderItsTabs() throws {
        let server = try startServer()
        try open(server)
        var opened: [Core.ItemId] = []
        workspace.outside.openNotifications = { opened.append($0) }
        XCTAssertEqual(workspace.sidebar.notices, [])
        run(server, ["notice", "The build is out"])
        try wait("its line") { !self.workspace.sidebar.notices.isEmpty }
        let line = try XCTUnwrap(workspace.sidebar.notices.first)
        XCTAssertEqual([line.title, line.words], ["Switchboard", "The build is out"])
        XCTAssertEqual(line.count, 1)
        workspace.take(.perform("focus-sidebar"))
        press("j")
        try picture("notifications")
        key("Enter")
        XCTAssertEqual(opened, [line.newest])
        let items = workspace.client?.parts.views["notifications"]?.groups.flatMap(\.items) ?? []
        XCTAssertTrue(items.contains { $0.id == line.newest })
        run(server, ["setting", "sidebar_notifications", "off"])
        try wait("none") { self.workspace.sidebar.notices.isEmpty }
    }

    func testTheHeadersButtonsShowTheirKeysWithNothingHeld() throws {
        let server = try startServer()
        try open(server)
        let front = { self.workspace.client?.inOrder.first { $0.id == self.workspace.on?.tab } }
        let keys = {
            Dictionary(uniqueKeysWithValues: self.workspace.segments(of: front()).map { ($0.title, $0.key) })
        }
        let usual = [
            "Claude": "⌥C", "Diff": "⌥D", "PR": "⌥V", "Ticket": "⌥I", "Note": "⌥E", "History": "⌥H", "Artifacts": "⌥K",
        ]
        try wait("their keys") { keys() == usual }
        XCTAssertEqual(workspace.segments(of: front()).last?.title, "Artifacts")
        XCTAssertFalse(workspace.isMetaHeld)
        workspace.takeFlags(try flags(.option))
        try wait("the keys on the other buttons") { self.workspace.isMetaHeld }
        XCTAssertEqual(keys(), usual)
        try picture("header-keys")
        workspace.takeFlags(try flags([]))

        // As the server's table has them, at once.
        run(server, ["setting", "mac_meta_key", "cmd"])
        try wait("them with Cmd") { keys()["Diff"] == "⌘D" && keys()["Claude"] == "⌃⌘C" }
        run(server, ["setting", "mac_meta_key", "option"])
        try wait("them with Option") { keys() == usual }
        try #"{"root":{"M-d":null,"M-y":"diff","M-h":null}}"#.write(
            to: home.appending(path: ".config/switchboard/keys.json"), atomically: true, encoding: .utf8)
        try wait("the keys of your own") { keys()["Diff"] == "⌥Y" && keys()["History"] == "" }

        // Lit while a page is open in the tab, whatever has the keys.
        let isLit = { self.workspace.segments(of: front()).last { $0.title == "Artifacts" }?.isLit }
        XCTAssertEqual(isLit(), false)
        let first = try XCTUnwrap(panes().first)
        type("'\(server.binary.path)' browse http://127.0.0.1:9/")
        try wait("the page") { isLit() == true }
        workspace.pressed(first.pane)
        XCTAssertEqual(isLit(), true)

        run(server, ["setting", "browser_view", "off"])
        try wait("no Artifacts") { keys()["Artifacts"] == nil }
        run(server, ["setting", "browser_view", "on"])
        try wait("Artifacts again") { keys()["Artifacts"] == "⌥K" }
    }

    /// What is typed with the window's keys, whatever has them.
    private func typed(_ key: Key) throws {
        try XCTUnwrap(window.firstResponder as? TypingView).sendKey(.key(key))
    }

    func testSettingsIsAFormWhoseSwitchTurnsAnOptionOn() throws {
        let server = try startServer()
        try open(server)
        try typed(Key(.char(" "), Mods(alt: true)))
        try wait("mission control") { self.window.firstResponder === self.mission.content }
        mission.goTo(Viewing(view: MissionControl.settings))
        try wait("the options") { self.mission.model.control.showsCategories }
        mission.act(.category("setting:photos"))
        try picture("settings")
        let row = { self.mission.model.control.chosen(in: MissionControl.settings) }
        guard let option = row(), case .onOff(let wasOn) = option.option?.control else {
            return XCTFail("\(String(describing: row()))")
        }
        mission.act(.flip(option: option.id))
        try wait("it turned") { row()?.option?.control == .onOff(!wasOn) }
        mission.act(.change(option: option.id))
        XCTAssertNotNil(mission.menu)
        mission.close()
        try typed(Key(.char(" "), Mods(alt: true)))
        mission.goTo(Viewing(view: MissionControl.settings, filter: "photo"))
        try picture("settings-search")
    }

    func testTheKeysViewListsTheWorkspacesKeysAndReturnOpensOnesActions() throws {
        let server = try startServer()
        try open(server)
        mission.open(Viewing(view: "keys"))
        let chosen = { self.mission.model.control.chosen(in: MissionControl.keys) }
        try wait("the keys") { chosen()?.key != nil }
        let sections = mission.model.control.sections(of: MissionControl.keys)
        XCTAssertEqual(sections.filter { $0.title == "Diff" || $0.title == "Notes" }.count, 3, "Notes' tag and app")
        XCTAssertTrue(sections.contains { $0.title == "Mac App" })
        try picture("keys")
        mission.open(Viewing(view: "keys", filter: "search and jump"))
        try wait("the one found") { chosen()?.key?.written == "⌥J" }
        try typed(Key(.named("Enter")))
        try wait("its actions") { self.mission.menu?.model.menu.options?.first?.words == "Press it here" }
        try picture("keys-menu", of: mission.menu?.panel.contentView)
    }

    func testMissionControlOpensOverTheTabAndGivesTheKeysBack() throws {
        let server = try startServer()
        try open(server)
        let pane = try XCTUnwrap(panes().first), space = Key(.char(" "), Mods(alt: true))
        let isUp = { self.window.firstResponder === self.mission.content }
        type("echo bef''ore")
        try wait("what was typed") { self.shows("before") }
        try typed(space)
        try wait("mission control") { isUp() }
        XCTAssertTrue(mission.isOpen)
        XCTAssertEqual(mission.content.frame, workspace.bounds)
        XCTAssertTrue(mission.content.window === window)
        XCTAssertTrue(pane.isHidden)
        XCTAssertFalse(workspace.hasKeys)
        try picture("mission-control")

        // Its own keys are its, and the pane under it goes on.
        try typed(Key(.char("/")))
        XCTAssertTrue(mission.model.control.isFiltering)
        try typed(Key(.named("Esc")))
        XCTAssertTrue(mission.isOpen)
        run(server, ["send-keys", "-t", "%\(pane.pane)", "echo und''er", "Enter"])
        try wait("what came under it") { self.shows("under") }
        XCTAssertTrue(isUp())

        // Closed by its key, then by the server's word.
        try typed(space)
        XCTAssertFalse(mission.isOpen)
        XCTAssertNil(mission.content.superview)
        XCTAssertTrue(window.firstResponder === workspace)
        XCTAssertTrue(panes().first === pane && !pane.isHidden)
        type("echo aft''er")
        try wait("typing in the pane") { self.shows("after") }
        try typed(space)
        try wait("mission control again") { isUp() }
        workspace.outside.send(.run("mission-control", on: workspace.on))
        try wait("it closed") { !self.mission.isOpen }
        XCTAssertTrue(window.firstResponder === workspace)

        // The workspace's keys are the server's: one goes to a tab.
        let first = try XCTUnwrap(workspace.on?.tab)
        run(server, ["new-tab", "-d", "-n", "second"])
        try wait("two tabs") { self.workspace.client?.inOrder.count == 2 }
        try typed(space)
        try wait("mission control") { isUp() }
        try typed(Key(.char("2"), Mods(alt: true)))
        try wait("the second tab") { !self.mission.isOpen && self.workspace.on?.tab != first }
        XCTAssertTrue(window.firstResponder === workspace)

        // A box of the server's over it has the keys.
        try typed(space)
        try wait("mission control") { isUp() }
        run(server, ["say", "Over it"])
        try wait("the message") { self.workspace.boxes?.isBlocking == true }
        let front = mission.model.control.front
        try typed(Key(.char("]")))
        XCTAssertEqual(mission.model.control.front, front)
        try wait("the message gone") { self.workspace.boxes?.isBlocking == false }
        try typed(Key(.char("]")))
        XCTAssertNotEqual(mission.model.control.front, front)

        // A tip passes them on, to mission control and never to the pane.
        run(server, ["tip", "pinned"])
        try wait("the tip") { self.workspace.boxes?.isBlocking == true }
        XCTAssertEqual(workspace.boxes?.passesKeys, true)
        try typed(Key(.char("[")))
        XCTAssertEqual(mission.model.control.front, front)
        try wait("the tip gone") { self.workspace.boxes?.isBlocking == false }
        XCTAssertFalse(shows("["))

        // What had the keys, a field say, has them again.
        // Command-W closes it whatever menu of its own is up.
        try typed(Key(.char("?")))
        let commandW = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0, windowNumber: 0,
                context: nil, characters: "w", charactersIgnoringModifiers: "w", isARepeat: false, keyCode: 13))
        XCTAssertEqual(mission.keyList?.press(commandW), true)
        XCTAssertFalse(mission.isOpen)
        let field = NSTextField(string: "words")
        workspace.addSubview(field)
        window.makeFirstResponder(field)
        XCTAssertNotNil(field.currentEditor())
        field.currentEditor()?.selectedRange = NSRange(location: 2, length: 1)
        mission.open(Viewing(view: "tabs"))
        XCTAssertTrue(isUp())
        // As a page's bar does once it is left.
        field.stringValue = "where it is"
        mission.close()
        XCTAssertEqual(field.currentEditor()?.string, "words")
        XCTAssertEqual(field.currentEditor()?.selectedRange, NSRange(location: 2, length: 1))

        // The coordinator beside the panes keeps the keys it had, but where
        // mission control is left for a tab.
        try showCoordinator(hasKeys: true)
        let gaveBack = {
            self.sent.contains { if case .act(box: 0, .close) = $0 { true } else { false } }
        }
        mission.open(Viewing(view: "tabs"))
        mission.close()
        XCTAssertFalse(gaveBack())
        mission.open(Viewing(view: "tabs"))
        mission.leave()
        XCTAssertFalse(mission.isOpen)
        XCTAssertTrue(gaveBack())
        try showCoordinator(hasKeys: false)

        // So does the sidebar.
        workspace.take(.perform("focus-sidebar"))
        XCTAssertNil(workspace.on?.pane)
        mission.open(Viewing(view: "tabs"))
        mission.close()
        XCTAssertNil(workspace.on?.pane)
        mission.open(Viewing(view: "tabs"))
        mission.leave()
        XCTAssertNotNil(workspace.on?.pane)

        // And a tab's key, for the tab in front.
        window.makeFirstResponder(workspace)
        workspace.take(.perform("focus-sidebar"))
        try typed(space)
        try wait("mission control") { isUp() }
        try typed(Key(.char("2"), Mods(alt: true)))
        try wait("the keys in the tab") { !self.mission.isOpen && self.workspace.on?.pane != nil }

        // One of two digits: the second is the server's, though what has the
        // keys by then, copy mode here, would take it.
        for number in 3...10 { run(server, ["new-tab", "-d", "-n", "tab-\(number)"]) }
        try wait("ten tabs") { self.workspace.client?.inOrder.count == 10 }
        let pane2 = try XCTUnwrap(workspace.on?.pane)
        workspace.take(.perform("copy-mode"))
        try typed(space)
        try wait("mission control") { isUp() }
        try typed(Key(.char("1"), Mods(alt: true)))
        try wait("it closed") { !self.mission.isOpen }
        try typed(Key(.char("0")))
        try wait("the tenth tab") {
            self.workspace.client?.inOrder.first { $0.number == 10 }?.id == self.workspace.on?.tab
        }

        // And where a page has them, which is typed no digit of it.
        let digit = { (typed: String) in
            try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
                    context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                    keyCode: 29))
        }
        XCTAssertNil(workspace.tabsDigit(.text, try digit("0")))
        try typed(Key(.char("2"), Mods(alt: true)))
        try wait("the second tab") { self.workspace.on?.tab != first && self.workspace.on?.pane == pane2 }
        try typed(space)
        try wait("mission control") { isUp() }
        try typed(Key(.char("1"), Mods(alt: true)))
        try wait("it closed") { !self.mission.isOpen }
        workspace.sendKey(.key(try XCTUnwrap(workspace.tabsDigit(.text, try digit("0")))))
        try wait("the tenth tab again") {
            self.workspace.client?.inOrder.first { $0.number == 10 }?.id == self.workspace.on?.tab
        }

        // Once the server has gone to the tab, a digit is the page's.
        XCTAssertEqual(workspace.client?.parts.settings["tab_digit_delay"], .text("500"))
        try typed(Key(.char("1"), Mods(alt: true)))
        try wait("the first tab") { self.workspace.on?.tab == first }
        XCTAssertNil(workspace.tabsDigit(.text, try digit("0")))
    }

    private func showCoordinator(hasKeys: Bool) throws {
        let boxes = """
            {"front":"Main","shown":[{"id":0,"window":"Main","about":null,"what":{"Cells":{"cols":50,"rows":30,
            "lines":[],"cursor":null,"pictures":[],"seat":{"pane":null,"has_keys":\(hasKeys)}}}}]}
            """
        workspace.take(.boxes(try JSONDecoder().decode(Boxes.self, from: Data(boxes.utf8))))
    }

    private func run(_ server: Server, _ arguments: [String]) {
        XCTAssertNotNil(output(of: server.binary, arguments, environment: server.environment, seconds: 30))
    }

    private func flags(_ held: NSEvent.ModifierFlags) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.keyEvent(
                with: .flagsChanged, location: .zero, modifierFlags: held, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "",
                charactersIgnoringModifiers: "", isARepeat: false, keyCode: 58))
    }

    func testAPromptIsAnsweredInItsPaneAndPicturesShowBesideIt() throws {
        let server = try startServer()
        try open(server)
        let pane = try XCTUnwrap(panes().first), id = "%\(pane.pane)"
        try FileManager.default.createDirectory(
            at: home.appending(path: ".claude/sessions"), withIntermediateDirectories: true)
        type(#"printf '{"pid":%d,"entrypoint":"cli","sessionId":"s1"}' $$ > ~/.claude/sessions/$$.json; echo wr''itten"#)
        try wait("the session's file") { self.shows("written") }
        let line = String(repeating: "─", count: 60)
        let screen = """
            \(line)
              Ask · Layout

              Which layout should the settings page use?
              ❯ 1. Sidebar
                   Sections listed down the left
                2. Top bar
                   Sections as tabs across the top
                3. Single page
                   Everything on one long page
                4. Type something else

              ↑/↓ to navigate · enter to select · esc to cancel

            """
        try screen.write(to: home.appending(path: "ask"), atomically: true, encoding: .utf8)
        // By builtins alone: a program in front is no Claude.
        type(#"printf "\033[H\033[2J%s\n" "$(<~/ask)"; while read -r l; do echo "got $l"; done"#)
        try wait("the question") { self.shows("Which layout") }
        run(server, ["set", "-t", id, "@agent_state", "waiting"])
        try wait("its prompt") { self.workspace.client?.panes[pane.pane]?.prompt != nil }
        try wait("its Claude found") { self.workspace.client?.panes[pane.pane]?.runsClaude == true }
        try picture("prompt")
        let on = try XCTUnwrap(workspace.on)
        let keys = [Key(.named("Up")), Key(.named("Down")), Key(.named("Esc")), Key(.char("w")), Key(.char("3"))]
        for key in keys {
            workspace.sendKey(.key(key))
            XCTAssertEqual(sent.last, .key(key, on: on))
        }
        XCTAssertFalse(workspace.takes(pasted: "a grid"))
        workspace.setMarkedText(
            "é", selectedRange: NSRange(location: 1, length: 0),
            replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(workspace.composed(in: pane.pane), "é", "composed at the program's cursor")
        workspace.unmarkText()
        try wait("the keys in its program") { self.words(pane).contains { $0.contains("w3") } }
        let asked = sent.count

        let shown = home.appending(path: "a.png")
        let image = try XCTUnwrap(
            NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: 300, pixelsHigh: 200, bitsPerSample: 8,
                samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
                bytesPerRow: 0, bitsPerPixel: 0))
        try XCTUnwrap(image.representation(using: .png, properties: [:])).write(to: shown)
        let width = pane.frame.width
        run(server, ["look", "-t", id, shown.path])
        try wait("the picture beside the pane") { pane.frame.width < width * 0.6 }
        workspace.takeFlags(try flags(.option))
        try wait("the keys on the buttons") { self.workspace.isMetaHeld }
        try picture("look")
        workspace.takeFlags(try flags([]))
        XCTAssertFalse(workspace.isMetaHeld)

        // What follows the prefix is the workspace's, not copy mode's.
        workspace.take(.perform("copy-mode"))
        XCTAssertTrue(workspace.takes(Key(.char("0"))))
        press("b", Mods(alt: true))
        press("4")
        XCTAssertEqual(sent.count, asked + 2)
        // Nor is the rest of a tab's number.
        let tabs = (1...9).map { _ in ["new-tab", "-d"] }
        tabs.forEach { run(server, $0) }
        try wait("ten tabs") { self.workspace.client?.inOrder.count == 10 }
        press("1", Mods(alt: true))
        press("0")
        XCTAssertEqual(sent.count, asked + 4)
        try wait("the tenth") { self.workspace.on?.pane != pane.pane && self.workspace.on != nil }
        press("1", Mods(alt: true))
        try wait("the first again") { self.workspace.on?.pane == pane.pane }
        XCTAssertTrue(workspace.takes(Key(.char("q"))))

        // Answered from the tab's menu too.
        workspace.take(.perform("focus-sidebar"))
        press("m")
        let menu = try XCTUnwrap(actions.tabMenu.shown?.model.menu)
        XCTAssertEqual(menu.title, "Which layout should the settings page use?")
        XCTAssertEqual(menu.options?.map(\.words), ["Sidebar", "Top bar", "Single page", "Go to tab"])
        try picture("asks", of: actions.tabMenu.shown?.panel.contentView)
        try menuKey(19, "2")
        XCTAssertNil(actions.tabMenu.shown)
        try wait("the option pressed there") { self.words(pane).contains { $0.contains("2") && !$0.contains("Top") } }
    }
}
