import XCTest

@testable import SwitchboardKit

final class BinaryTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws {
        home = try temporaryHome()
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: home)
    }

    func testTheFileInstallShWritesNamesTheBinary() throws {
        _ = try program("exit 0", at: home.appending(path: ".local/bin/switchboard"))
        let elsewhere = try program("exit 0", at: home.appending(path: "my tools/switchboard"))
        try name(elsewhere.path(percentEncoded: false) + "\n")
        XCTAssertEqual(Binary.find(home: home)?.path, elsewhere.path)
    }

    func testTheUsualPlaceIsUsedWithoutTheFileOrWhatItNames() throws {
        XCTAssertNil(Binary.find(home: home))
        let usual = try program("exit 0", at: home.appending(path: ".local/bin/switchboard"))
        XCTAssertEqual(Binary.find(home: home)?.path, usual.path)
        try name("/nowhere/switchboard\n")
        XCTAssertEqual(Binary.find(home: home)?.path, usual.path)
        // A folder can be "executable" too.
        try name(home.path(percentEncoded: false) + "\n")
        XCTAssertEqual(Binary.find(home: home)?.path, usual.path)
    }

    private func name(_ text: String) throws {
        let file = Binary.pathFile(home: home)
        try FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: file, atomically: true, encoding: .utf8)
    }
}
