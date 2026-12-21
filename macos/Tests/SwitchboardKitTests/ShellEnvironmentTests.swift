import XCTest

@testable import SwitchboardKit

final class ShellEnvironmentTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws {
        home = try temporaryHome()
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: home)
    }

    private func own(shell: String) -> [String: String] {
        [
            "HOME": home.path(percentEncoded: false), "SHELL": shell, "PATH": "/usr/bin:/bin",
            "SWITCHBOARD": "/another/sock",
        ]
    }

    func testItIsWhatTheShellsStartupFilesMake() throws {
        // As the README has you add to ~/.zshrc, with a file that prints.
        try "echo hello\nexport PATH=\"$HOME/.local/bin:$PATH\"\nexport TWO='a\nb=c'\n"
            .write(to: home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        let environment = ShellEnvironment.read(from: own(shell: "/bin/zsh"))
        let path = try XCTUnwrap(environment["PATH"])
        XCTAssertTrue(path.hasPrefix(home.path + "/.local/bin:"), path)
        XCTAssertEqual(environment["TWO"], "a\nb=c")
        XCTAssertNil(environment["SWITCHBOARD"])
        XCTAssertNil(environment["SHLVL"])
    }

    func testTheAppsOwnIsUsedWhenTheShellDoesntAnswer() throws {
        let broken = try program("exit 3", at: home.appending(path: "shell"))
        for shell in [broken.path, "/nowhere/shell"] {
            let environment = ShellEnvironment.read(from: own(shell: shell))
            XCTAssertEqual(environment["PATH"], "/usr/bin:/bin")
            XCTAssertNil(environment["SWITCHBOARD"])
        }
    }
}
