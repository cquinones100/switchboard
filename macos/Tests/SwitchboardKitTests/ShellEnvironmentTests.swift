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

    /// Takes away the locale a Mac's own startup files may set.
    private let noLocale = "unset LANG LC_ALL LC_CTYPE\n"

    func testItIsWhatTheShellsStartupFilesMake() throws {
        // As the README has you add to ~/.zshrc, with a file that prints.
        try "echo hello\n\(noLocale)export PATH=\"$HOME/.local/bin:$PATH\"\nexport TWO='a\nb=c'\n"
            .write(to: home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        let environment = try XCTUnwrap(ShellEnvironment.read(from: own(shell: "/bin/zsh")))
        let path = try XCTUnwrap(environment["PATH"])
        XCTAssertTrue(path.hasPrefix(home.path + "/.local/bin:"), path)
        XCTAssertEqual(environment["TWO"], "a\nb=c")
        XCTAssertNil(environment["SWITCHBOARD"])
        XCTAssertNil(environment["SHLVL"])
        // No file set a locale, which a terminal would have.
        XCTAssertEqual(environment["LANG"]?.hasSuffix(".UTF-8"), true)
    }

    func testALocaleTheShellSetsIsKept() throws {
        try "\(noLocale)export LC_CTYPE=fr_FR.UTF-8\n"
            .write(to: home.appending(path: ".zshrc"), atomically: true, encoding: .utf8)
        let environment = try XCTUnwrap(ShellEnvironment.read(from: own(shell: "/bin/zsh")))
        XCTAssertEqual(environment["LC_CTYPE"], "fr_FR.UTF-8")
        XCTAssertNil(environment["LANG"])
    }

    func testTheLocaleIsOneTheSystemHas() {
        XCTAssertEqual(ShellEnvironment.utf8Locale(Locale(identifier: "fr_FR")), "fr_FR.UTF-8")
        XCTAssertEqual(ShellEnvironment.utf8Locale(Locale(identifier: "en_BR")), "en_US.UTF-8")
    }

    func testNoServerIsStartedWhenTheShellDoesntAnswer() throws {
        _ = try program(
            "[ \"$1\" = --version ] || touch \"$HOME/started\"",
            at: home.appending(path: ".local/bin/switchboard"))
        let broken = try program("exit 3", at: home.appending(path: "shell"))
        for shell in [broken.path, "/nowhere/shell"] {
            XCTAssertNil(ShellEnvironment.read(from: own(shell: shell)))
            let found = Status.findServer(home: home, own: own(shell: shell))
            guard case .failure(let why) = found else { return XCTFail("a server was started") }
            XCTAssertEqual(why.status.title, "The server isn't running")
        }
        XCTAssertFalse(
            FileManager.default.fileExists(atPath: home.appending(path: "started").path))
    }
}
