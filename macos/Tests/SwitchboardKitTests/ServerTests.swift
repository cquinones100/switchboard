import XCTest

@testable import SwitchboardKit

final class ServerTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws {
        home = try temporaryHome()
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: home)
    }

    /// Listens on the socket for a few seconds, as the server does, once it
    /// has written down how it was run.
    private let listening = """
        echo "$1 $MARK $(ps -o pgid= -p $$ | tr -d ' ') $$" >> "$HOME/ran"
        echo started
        exec /usr/bin/nc -lkU "$SWITCHBOARD_STATE_DIR/sock"
        """

    private func server(_ script: String) throws -> Server {
        let binary = try program(script, at: home.appending(path: "bin/switchboard"))
        return Server(
            binary: binary,
            environment: [
                "HOME": home.path(percentEncoded: false), "MARK": "marked", "PATH": "/usr/bin:/bin",
                "SWITCHBOARD_STATE_DIR": home.appending(path: "state").path(percentEncoded: false),
            ],
            home: home)
    }

    private func ran() throws -> [[Substring]] {
        try String(contentsOf: home.appending(path: "ran"), encoding: .utf8)
            .split(separator: "\n").map { $0.split(separator: " ") }
    }

    func testItStartsAServerOnlyWhenNoneRuns() throws {
        let server = try server(listening)
        XCTAssertFalse(server.isRunning)
        // As the app runs it, on one of Dispatch's threads.
        let started = expectation(description: "started")
        DispatchQueue.global().async {
            try? server.ensureRunning()
            started.fulfill()
        }
        wait(for: [started], timeout: 20)
        XCTAssertTrue(server.isRunning)
        try server.ensureRunning()

        let runs = try ran()
        XCTAssertEqual(runs.count, 1)
        XCTAssertEqual(runs[0][0...1], ["server", "marked"])
        // It leads a group of its own, so the app's end doesn't end it.
        XCTAssertEqual(runs[0][2], runs[0][3])
        // It takes the signals that end it, which that thread blocks.
        kill(pid_t(runs[0][3])!, SIGTERM)
        let deadline = Date.now.addingTimeInterval(10)
        while server.isRunning && Date.now < deadline { usleep(20_000) }
        XCTAssertFalse(server.isRunning)
        kill(pid_t(runs[0][3])!, SIGKILL)

        let log = home.appending(path: "state/server.log")
        XCTAssertEqual(try String(contentsOf: log, encoding: .utf8), "started\n")
        let mode = try FileManager.default.attributesOfItem(atPath: log.path)[.posixPermissions]
        XCTAssertEqual(mode as? Int, 0o600)
    }

    func testAServerThatNeverListensIsSaidWithItsLog() throws {
        let server = try server("exit 1")
        XCTAssertThrowsError(try server.ensureRunning(seconds: 0.5)) {
            XCTAssertEqual(
                $0 as? Server.Failure,
                .notListening(log: home.appending(path: "state/server.log").path))
        }
    }

    func testItsStateIsWhereTheBinaryKeepsIt() {
        let server = Server(binary: home, environment: [:], home: home)
        XCTAssertEqual(server.directory.path, home.path + "/.local/state/switchboard")
    }
}
