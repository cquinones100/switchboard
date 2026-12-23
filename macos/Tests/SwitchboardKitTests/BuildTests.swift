import XCTest

@testable import SwitchboardKit

/// The app and the server brought to one build, against a stand-in for the
/// installed binary that notes what it was asked.
final class BuildTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws { home = try temporaryHome() }
    override func tearDownWithError() throws { try FileManager.default.removeItem(at: home) }

    private let release = AppBuild(Build(version: "0.10.0", commit: "aaaaaaa"), isRelease: true)
    private let fromClone = AppBuild(Build(version: "0.10.0", commit: "aaaaaaa"), isRelease: false)

    /// A `switchboard` at `build`, which an update to a release replaces when
    /// it `installs`.
    private func server(at build: String, installs: Bool = true) throws -> Server {
        let binary = try program(
            """
            cd "\(home.path)"
            [ "$1" = --version ] && { echo "switchboard $(cat build)"; exit; }
            echo "$*" >> asked
            [ "$1" = update ] || exit 0
            \(installs ? #"echo "${3#v} (bbbbbbb)" > build"# : ":")
            echo "it failed" >&2
            exit 1
            """, at: home.appending(path: "bin/switchboard"))
        try build.write(to: home.appending(path: "build"), atomically: true, encoding: .utf8)
        return Server(
            binary: binary,
            environment: ["HOME": home.path, "PATH": "/usr/bin:/bin", "SHELL": "/bin/sh"],
            home: home)
    }

    private var asked: [String] {
        let text = try? String(contentsOf: home.appending(path: "asked"), encoding: .utf8)
        return (text ?? "").split(separator: "\n").map(String.init)
    }

    func testAnOlderBinaryIsReplacedByTheAppsReleaseBeforeTheRestart() throws {
        let server = try server(at: "0.9.0 (ccccccc)")
        XCTAssertNil(server.upgrade(to: release, isStillTooOld: false))
        XCTAssertEqual(asked, ["update --tag v0.10.0 --force", "upgrade"])
    }

    func testABinaryAtTheAppsVersionIsRestartedOnUntilThatIsntEnough() throws {
        let server = try server(at: "0.10.0 (ccccccc)")
        XCTAssertNil(server.upgrade(to: release, isStillTooOld: false))
        XCTAssertEqual(asked, ["upgrade"])
        XCTAssertNil(server.upgrade(to: release, isStillTooOld: true))
        XCTAssertEqual(asked, ["upgrade", "update --tag v0.10.0 --force", "upgrade"])
    }

    func testANewerBinaryIsNeverReplaced() throws {
        let server = try server(at: "0.11.0 (ccccccc)")
        XCTAssertNil(server.upgrade(to: release, isStillTooOld: true))
        XCTAssertEqual(asked, ["upgrade"])
        // Nor one that doesn't say which it is.
        XCTAssertNil(try self.server(at: "").upgrade(to: release, isStillTooOld: true))
        XCTAssertEqual(asked, ["upgrade", "upgrade"])
    }

    func testAReleaseThatIsntInstalledRestartsNothing() throws {
        let server = try server(at: "0.9.0 (ccccccc)", installs: false)
        XCTAssertEqual(server.upgrade(to: release, isStillTooOld: false), "it failed\n")
        XCTAssertEqual(asked, ["update --tag v0.10.0 --force"])
        // Nor does one of the version already there, from another commit.
        let same = try self.server(at: "0.10.0 (ccccccc)", installs: false)
        XCTAssertEqual(same.upgrade(to: release, isStillTooOld: true), "it failed\n")
    }

    func testAnAppBuiltFromACloneHasTheCloneBuiltOnceTheBinaryIsntEnough() throws {
        let server = try server(at: "0.10.0 (ccccccc)")
        XCTAssertNil(server.upgrade(to: fromClone, isStillTooOld: false))
        XCTAssertEqual(asked, ["upgrade"])
        XCTAssertNil(server.upgrade(to: fromClone, isStillTooOld: true))
        XCTAssertEqual(asked, ["upgrade", "upgrade --latest"])
    }

    func testOnlyAServerOfNoNewerProtocolIsTooOld() {
        XCTAssertTrue(Connection.End.serverTooOld.isServerTooOld)
        XCTAssertTrue(Connection.End.otherVersion(Wire.version - 1, speaks: Wire.version).isServerTooOld)
        XCTAssertFalse(Connection.End.otherVersion(Wire.version + 1, speaks: Wire.version).isServerTooOld)
        // The core protocol's numbers are its own.
        XCTAssertTrue(
            Connection.End.otherVersion(Core.version - 1, speaks: Core.version).isServerTooOld)
        XCTAssertFalse(
            Connection.End.otherVersion(Core.version + 1, speaks: Core.version).isServerTooOld)
        XCTAssertFalse(Connection.End.gone.isServerTooOld)
    }

    func testTheAppIsUpdatedByTheBinary() throws {
        XCTAssertEqual(try server(at: "0.10.0 (ccccccc)").updateApp(), "it failed\n")
        XCTAssertEqual(asked, ["update --app"])
    }

    func testAnInfoPlistSaysTheBuild() {
        let info = [
            "CFBundleShortVersionString": "0.10.0", "SwitchboardCommit": "aaaaaaa",
            "SwitchboardRelease": "yes",
        ]
        XCTAssertEqual(AppBuild(info: info), release)
        XCTAssertNil(AppBuild(info: [:]))
        XCTAssertNil(Build(said: "something else"))
        XCTAssertNil(Build(said: "switchboard 0.2.0 (unknown)")?.commit)
    }
}
