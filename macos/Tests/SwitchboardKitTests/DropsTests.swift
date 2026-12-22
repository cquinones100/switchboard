import ImageIO
import UniformTypeIdentifiers
import XCTest

@testable import SwitchboardKit

final class DropsTests: XCTestCase {
    private var home: URL!

    override func setUpWithError() throws { home = try temporaryHome() }
    override func tearDownWithError() throws { try FileManager.default.removeItem(at: home) }

    func testAPathIsTypedAsTerminalTypesIt() {
        let typed = { (paths: [String]) in Drops.typed(paths.map { URL(filePath: $0) }) }
        XCTAssertEqual(typed(["/a/it's a \"b\".png"]), #"/a/it\'s\ a\ \"b\".png "#)
        XCTAssertEqual(typed(["/a/$b(1)&c.txt", "/é/d-e_f.png"]), #"/a/\$b\(1\)\&c.txt /é/d-e_f.png "#)
        let marked = try? XCTUnwrap(typed(["/a;\u{301}b"]))
        XCTAssertEqual(marked.map { Array($0.unicodeScalars) }, Array("/a\\;\u{301}b ".unicodeScalars))
        XCTAssertNil(typed(["/a/b\u{1b}[201~.png"]))
        XCTAssertNil(typed(["/a/b\nc.png"]))
        XCTAssertNil(typed([]))
    }

    private func image(_ type: UTType) throws -> Data {
        let context = try XCTUnwrap(
            CGContext(
                data: nil, width: 2, height: 2, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let bytes = NSMutableData()
        let made = try XCTUnwrap(
            CGImageDestinationCreateWithData(bytes, type.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(made, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(made))
        return bytes as Data
    }

    func testAnImageIsSavedForYouAloneAsAKindClaudeReads() throws {
        let drops = Drops(folder: home.appending(path: "s/drops"))
        let jpeg = try image(.jpeg)
        let saved = try XCTUnwrap(drops.save(jpeg))
        XCTAssertEqual(saved.pathExtension, "jpeg")
        XCTAssertEqual(try Data(contentsOf: saved), jpeg)
        let mode = { (path: String) in
            try FileManager.default.attributesOfItem(atPath: path)[.posixPermissions] as? Int
        }
        XCTAssertEqual(try mode(saved.path), 0o600)
        XCTAssertEqual(try mode(drops.folder.path), 0o700)
        let tiff = try XCTUnwrap(drops.save(try image(.tiff)))
        XCTAssertEqual(tiff.pathExtension, "png")
        XCTAssertEqual(try Data(contentsOf: tiff).prefix(4), Data([0x89, 0x50, 0x4E, 0x47]))
        XCTAssertNil(drops.save(Data("no image".utf8)))

        drops.removeOld(now: .now.addingTimeInterval(29 * 24 * 3600))
        XCTAssertTrue(FileManager.default.fileExists(atPath: saved.path))
        drops.removeOld(now: .now.addingTimeInterval(31 * 24 * 3600))
        XCTAssertFalse(FileManager.default.fileExists(atPath: saved.path))
    }
}
