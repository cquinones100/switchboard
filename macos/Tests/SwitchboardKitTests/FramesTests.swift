import XCTest

@testable import SwitchboardKit

final class FramesTests: XCTestCase {
    private func decode(_ json: String) throws -> FromServer {
        try Frames.decode(tag: 2, payload: Data(json.utf8))
    }

    private func encoded(_ message: ToServer) throws -> NSDictionary {
        let frame = try Frames.encode(message)
        let (tag, length) = try Frames.parse(header: frame.prefix(Frames.header))
        XCTAssertEqual(tag, 2)
        XCTAssertEqual(length, frame.count - Frames.header)
        let json = try JSONSerialization.jsonObject(with: frame.dropFirst(Frames.header))
        return try XCTUnwrap(json as? NSDictionary)
    }

    func testWhereSomethingWentIsRead() throws {
        XCTAssertEqual(try decode(#"{"Native":{"Go":{"tab":2,"pane":null}}}"#), .go(tab: 2, pane: nil))
        XCTAssertEqual(
            try decode(
                #"{"Native":{"Show":{"tab":2,"pane":5,"place":{"Beside":{"of":4,"side":"Down"}}}}}"#),
            .show(tab: 2, pane: 5, .beside(4, .down)))
        let tool = #"{"of":4,"side":"Right","percent":75,"stands_in":true}"#
        XCTAssertEqual(
            try decode(#"{"Native":{"Show":{"tab":2,"pane":5,"place":{"Beside":\#(tool)}}}}"#),
            .show(tab: 2, pane: 5, .beside(4, .right, share: 0.75, standsIn: true)))
        XCTAssertEqual(
            try decode(#"{"Native":{"Show":{"tab":2,"pane":5,"place":{"Instead":{"of":4}}}}}"#),
            .show(tab: 2, pane: 5, .instead(4)))
        XCTAssertEqual(try decode(#"{"Native":{"Do":"zoom"}}"#), .perform("zoom"))
        XCTAssertEqual(
            try decode(#"{"Native":{"Look":{"light":true,"easy":[3],"stopped":["saves"]}}}"#),
            .look(isLight: true, easy: [3], stopped: ["saves"]))
        XCTAssertEqual(try decode(#"{"Native":{"Load":5}}"#), .load(pane: 5))
    }

    func testTheOtherMessagesAreRead() throws {
        XCTAssertEqual(try decode(#"{"Native":{"Hello":{"version":1}}}"#), .hello(version: 1))
        XCTAssertEqual(try decode(#"{"Exit":{"message":null}}"#), .exit(message: nil))
        XCTAssertEqual(try decode(#"{"Exit":{"message":"bye"}}"#), .exit(message: "bye"))
        XCTAssertEqual(try decode(#"{"Native":{"Clipboard":"hi"}}"#), .clipboard("hi"))
        XCTAssertEqual(try decode(#"{"Native":{"Forget":[1,2]}}"#), .forget([1, 2]))
        XCTAssertEqual(try decode(#"{"Native":{"Later":{"a":1}}}"#), .other)
        XCTAssertEqual(try decode(#"{"Output":[27]}"#), .output)
        XCTAssertEqual(try Frames.decode(tag: 1, payload: Data([27])), .output)
    }

    func testAPicturesPixelsFollowWhatItIs() throws {
        let head = Data(#"{"Picture":{"key":9,"width":1,"height":2}}"#.utf8)
        let pixels = Data(0..<8)
        let payload = Data([0, 0, 0, UInt8(head.count)]) + head + pixels
        XCTAssertEqual(
            try Frames.decode(tag: 3, payload: payload),
            .picture(key: 9, width: 1, height: 2, pixels: pixels))
        XCTAssertThrowsError(try Frames.decode(tag: 3, payload: payload.prefix(20)))
    }

    func testABrokenFrameIsRefused() {
        XCTAssertThrowsError(try Frames.parse(header: Data([9, 0, 0, 0, 0]))) {
            XCTAssertEqual($0 as? Frames.Broken, .unknownTag(9))
        }
        XCTAssertThrowsError(try Frames.parse(header: Data([2, 255, 0, 0, 0])))
    }

    func testWhatTheAppSendsIsWrittenAsTheServerReadsIt() throws {
        let size = GridSize(cols: 80, rows: 24, xpixel: 1280, ypixel: 840)
        XCTAssertEqual(
            try encoded(.attach(size, cwd: "/home")),
            [
                "Attach": [
                    "cols": 80, "rows": 24, "xpixel": 1280, "ypixel": 840, "cwd": "/home",
                    "term": "switchboard-app", "native": Wire.version, "quick_look": true,
                    "own_views": true,
                ]
            ])
        XCTAssertEqual(
            try encoded(.key(Key(.char("a"), Mods(ctrl: true)), on: On(tab: 1, pane: 2))),
            [
                "Native": [
                    "Key": [
                        "on": ["tab": 1, "pane": 2],
                        "key": [
                            "code": ["Char": "a"],
                            "mods": ["shift": false, "alt": false, "ctrl": true],
                        ],
                    ]
                ]
            ])
        XCTAssertEqual(
            try encoded(.here(On(tab: 3, pane: nil))), ["Native": ["Here": ["tab": 3]]])
        XCTAssertEqual(
            try encoded(.paste("hi", on: On(tab: 1, pane: 2))),
            ["Native": ["Paste": ["on": ["tab": 1, "pane": 2], "text": "hi"]]])
        XCTAssertEqual(
            try encoded(.repositories(["main": "/home/sam/web"])),
            ["Native": ["Repositories": ["main": "/home/sam/web"]]])
        XCTAssertEqual(try encoded(.focus(true)), ["Native": ["Focus": true]])
        XCTAssertEqual(
            try encoded(.listed("close-here", on: On(tab: 2, pane: nil))),
            ["Native": ["Listed": ["on": ["tab": 2], "name": "close-here"]]])
        XCTAssertEqual(try encoded(.run("diff", on: nil)), ["Native": ["Run": ["name": "diff"]]])
        XCTAssertEqual(try encoded(.commands), ["Native": "Commands"])
        XCTAssertEqual(try encoded(.notices(false)), ["Native": ["Notices": false]])
        XCTAssertEqual(try encoded(.open(tab: 7)), ["Native": ["Open": 7]])
        XCTAssertEqual(
            try encoded(.answer(pane: 4, prompt: "p1", reply: "2")),
            ["Native": ["Answer": ["pane": 4, "prompt": "p1", "reply": "2"]]])
        XCTAssertEqual(
            try encoded(.reply(pane: 4, prompt: nil, text: "later")),
            ["Native": ["Reply": ["pane": 4, "text": "later"]]])
    }
}
