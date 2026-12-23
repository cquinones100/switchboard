import XCTest

@testable import SwitchboardKit

/// The app's side of the core protocol against the crate's own examples
/// (crates/protocol/examples), each read and written back the same.
final class CoreTests: XCTestCase {
    private func examples(_ side: String) throws -> [(name: String, whole: Any)] {
        let folder = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../crates/protocol/examples/\(side)").standardizedFileURL
        let files = try FileManager.default.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: nil)
        XCTAssertFalse(files.isEmpty)
        return try files.flatMap { file in
            let all = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [Any] ?? []
            XCTAssertFalse(all.isEmpty, file.path)
            return all.map { (file.lastPathComponent, $0) }
        }
    }

    /// The JSON with each null field left out, which the crate reads the
    /// same, but for a color's, the app's own.
    private func plain(_ value: Any) -> NSObject {
        if let fields = value as? [String: Any] {
            let kept = fields.filter { !($0.value is NSNull) || $0.key.hasSuffix("ground") }
            return kept.mapValues(plain) as NSDictionary
        }
        if let items = value as? [Any] { return items.map(plain) as NSArray }
        return value as? NSObject ?? NSNull()
    }

    private func check<T: Codable & Equatable>(_ side: String, as type: T.Type) throws {
        for (name, whole) in try examples(side) {
            let json = try JSONSerialization.data(withJSONObject: whole)
            let read = try Core.decoder.decode(T.self, from: json)
            let written = try Core.encoder.encode(read)
            let again = try JSONSerialization.jsonObject(with: written)
            XCTAssertEqual(plain(again), plain(whole), "\(side)/\(name)")
        }
    }

    func testEveryExampleOfTheCratesIsReadAndWrittenBackTheSame() throws {
        try check("frontend", as: Core.FrontendMessage.self)
        try check("server", as: Core.ServerMessage.self)
    }

    func testTheExamplesAreOfTheVersionTheAppSpeaks() throws {
        let hellos = try examples("frontend").compactMap { $0.whole as? [String: Any] }
            .filter { $0["type"] as? String == "hello" }
        XCTAssertFalse(hellos.isEmpty)
        for hello in hellos { XCTAssertEqual(hello["version"] as? Int, Core.version) }
    }
}
