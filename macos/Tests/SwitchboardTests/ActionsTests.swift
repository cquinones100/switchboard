import AppKit
@testable import SwitchboardKit
import XCTest

@testable import Switchboard

/// The palette, a form and a question's sheet worked by their keys against a
/// real server, over a window that puts none of them on the screen.
final class ActionsTests: XCTestCase {
    private final class Stage: NSWindow {
        override func addChildWindow(_ child: NSWindow, ordered place: NSWindow.OrderingMode) {}
        override func beginSheet(
            _ sheet: NSWindow, completionHandler handler: ((NSApplication.ModalResponse) -> Void)? = nil
        ) {}
    }

    private var home: URL!
    private var process: Process?
    private let stage = Stage(
        contentRect: NSRect(x: 0, y: 0, width: 900, height: 600), styleMask: [.titled],
        backing: .buffered, defer: true)

    override func setUpWithError() throws {
        _ = NSApplication.shared
        // Short, since a socket's path can be only so long.
        home = URL(filePath: "/tmp/sba-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        process?.terminate()
        process?.waitUntilExit()
        try FileManager.default.removeItem(at: home)
    }

    private struct Late: Error { let what: String }

    private func wait(_ what: String, until isDone: () -> Bool) throws {
        let deadline = Date.now.addingTimeInterval(30)
        while !isDone() {
            guard Date.now < deadline else { throw Late(what: what) }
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
        try #"{"theme":"dark","routines":false,"slack":false,"standup_note":false}"#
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

    private func key(_ code: UInt16, _ held: NSEvent.ModifierFlags = []) throws -> NSEvent {
        try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: held, timestamp: 0, windowNumber: 0,
                context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false,
                keyCode: code))
    }
    private let (enter, escape): (UInt16, UInt16) = (36, 53)

    func testAnActionIsFoundAskedForAndAnsweredByTheKeyboard() throws {
        let server = try startServer()
        var connection: Connection?
        var sent: [ToServer] = []
        var isWelcome = false
        let actions = Actions(
            Actions.Outside(
                send: { sent.append($0) }, openLink: { _ in }, show: { _ in },
                window: { [stage] in stage }, welcomed: { isWelcome = true },
                end: { XCTFail("\($0)") }))
        connection = Connection(
            to: server, size: GridSize(cols: 90, rows: 24, xpixel: 1440, ypixel: 840), home: home,
            receive: { message in
                switch message {
                case .screen(let screen):
                    actions.inFront = Actions.InFront(tab: screen.tab, pane: screen.pane)
                case .commands(let commands): actions.commands = commands
                default: break
                }
            }, end: { _ in })
        XCTAssertNotNil(connection)
        actions.connect(to: server)
        try wait("a welcome") { isWelcome && actions.inFront.tab != nil && !actions.commands.isEmpty }

        // Not allowed there: it stays up, saying why.
        actions.openPalette()
        var palette = try XCTUnwrap(actions.palette)
        palette.model.typed = "unflag"
        try wait("why not") { palette.model.chosen?.whyNot != nil }
        XCTAssertTrue(palette.panel.press(try key(enter)))
        XCTAssertNotNil(actions.palette)
        XCTAssertTrue(palette.panel.press(try key(escape)))
        XCTAssertNil(actions.palette)

        // One that needs more: Esc does nothing with it.
        for finish in [try key(escape), try key(enter, .command)] {
            actions.openPalette()
            palette = try XCTUnwrap(actions.palette)
            palette.model.typed = "pair a phone"
            XCTAssertEqual(palette.model.chosen?.title, "Pair a phone…")
            _ = palette.panel.press(try key(enter))
            try wait("its form") { actions.form != nil }
            XCTAssertNil(actions.palette)
            let form = try XCTUnwrap(actions.form)
            _ = form.panel.press(try key(enter, .command))
            XCTAssertNotNil(form.model.wrong, "its name is needed")
            form.model.form.fields[0].typed = "iPhone"
            XCTAssertTrue(form.panel.press(finish))
            try wait("the form gone") { actions.form == nil }
        }
        try wait("the question and the job") {
            actions.question != nil && actions.said.jobs.count == 1
        }
        let question = try XCTUnwrap(actions.question)
        XCTAssertTrue(question.model.takesWords)
        XCTAssertTrue(question.panel.press(try key(escape)))
        XCTAssertNil(actions.question)
        try wait("the job's end") { actions.said.jobs.isEmpty && actions.said.line?.isWrong == true }

        // One refused as it runs keeps its form, with what was typed.
        actions.openPalette()
        palette = try XCTUnwrap(actions.palette)
        palette.model.typed = "open a tab running claude"
        XCTAssertEqual(palette.model.chosen?.title, "Open a tab running Claude…")
        _ = palette.panel.press(try key(enter))
        try wait("its form") { actions.form != nil }
        let refused = try XCTUnwrap(actions.form)
        refused.model.form.fields[0].typed = "/no/such/directory"
        _ = refused.panel.press(try key(enter, .command))
        try wait("why") { refused.model.wrong != nil }
        XCTAssertNotNil(actions.form)
        XCTAssertFalse(refused.model.isRunning)
        XCTAssertEqual(refused.model.form.fields[0].typed, "/no/such/directory")
        _ = refused.panel.press(try key(escape))

        // A command that is no action yet goes over the native connection.
        actions.openPalette()
        palette = try XCTUnwrap(actions.palette)
        palette.model.typed = "split"
        let row = try XCTUnwrap(palette.model.chosen)
        guard case .command(let name) = row.does else { return XCTFail("\(row)") }
        _ = palette.panel.press(try key(enter))
        XCTAssertEqual(sent.suffix(2), [.picked(name), .run(name)])

        // The server gone, nothing is left that only it would run.
        actions.openPalette()
        palette = try XCTUnwrap(actions.palette)
        let hasActions = {
            palette.model.palette.rows.contains { if case .action = $0.does { true } else { false } }
        }
        XCTAssertTrue(hasActions())
        process?.terminate()
        try wait("the commands alone") { !hasActions() }
        XCTAssertFalse(palette.model.palette.rows.isEmpty)
        actions.stop()
        XCTAssertNil(actions.said.line, "nothing was waiting")
        actions.stop()
        connection?.close()
    }
}
