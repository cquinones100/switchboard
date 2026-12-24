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

    func testAScreenIsRead() throws {
        let message = try decode(
            """
            {"Native":{"Frame":{"cols":4,"rows":2,"whole":true,"changed":[{"y":1,"runs":[
              {"x":0,"cells":["日",""],"fg":12,"bg":[1,2,3],"attrs":5},
              {"x":2,"cells":["a"],"link":"https://example.com/"}]}],
             "cursor":{"x":2,"y":1,"shape":"Bar","blinks":true},
             "pictures":[{"key":18446744073709551615,"x":0,"y":0,"cols":2,"rows":1,"from":[0,1],
               "of":[2,3],"stretched":false}],
             "tab":3,"panes":[{"pane":7,"x":0,"y":0,"cols":4,"rows":2,"scrolls":true,
               "covered":false}],"title":"planning","light":true}}}
            """)
        guard case .screen(let screen) = message else { return XCTFail("\(message)") }
        var cells = Cells()
        XCTAssertEqual(cells.take(screen), IndexSet(integersIn: 0..<2))
        XCTAssertEqual(cells[0, 0], .blank)
        XCTAssertEqual(
            cells[0, 1],
            Cell(text: "日", fg: .index(12), bg: .rgb(1, 2, 3), attributes: [.bold, .italic]))
        XCTAssertEqual(cells[1, 1]?.text, "")
        XCTAssertEqual(cells[2, 1]?.link, "https://example.com/")
        XCTAssertEqual(screen.cursor, Cursor(x: 2, y: 1, shape: .bar, blinks: true))
        XCTAssertEqual(screen.pictures.first?.key, .max)
        XCTAssertEqual(screen.panes.first?.pane, 7)
        XCTAssertEqual(screen.title, "planning")
        XCTAssertEqual(screen.light, true)
    }

    func testAWrittenAddressIsALinkOverTheRowsItWraps() throws {
        let rows = ["|see https://example", "|.com/a?b=c, or     ", "|main.rs            "]
        let changed = try rows.enumerated().map { y, text in
            let cells = try JSONEncoder().encode(text.map(String.init))
            return "{\"y\":\(y),\"runs\":[{\"x\":0,\"cells\":\(String(decoding: cells, as: UTF8.self))}]}"
        }
        let message = try decode(
            """
            {"Native":{"Frame":{"cols":20,"rows":3,"whole":true,"changed":[\(changed.joined(separator: ","))],
            "cursor":null,"pictures":[],"tab":null,"panes":[{"pane":1,"x":1,"y":0,"cols":19,"rows":3,
            "scrolls":true,"covered":false}]}}}
            """)
        guard case .screen(let screen) = message else { return XCTFail("\(message)") }
        var cells = Cells()
        _ = cells.take(screen)
        let pane = try XCTUnwrap(screen.panes.first)
        XCTAssertEqual(cells.link(atCol: 8, row: 0, in: pane), "https://example.com/a?b=c")
        XCTAssertEqual(cells.link(atCol: 2, row: 1, in: pane), "https://example.com/a?b=c")
        XCTAssertNil(cells.link(atCol: 2, row: 0, in: pane))
        XCTAssertNil(cells.link(atCol: 3, row: 2, in: pane))
        XCTAssertNil(cells.link(atCol: 8, row: 0, in: nil))
    }

    func testAChangeKeepsTheRestOfTheScreen() throws {
        let screen = { (whole: Bool, row: Int, text: String) in
            try self.decode(
                """
                {"Native":{"Frame":{"cols":2,"rows":2,"whole":\(whole),"changed":[{"y":\(row),
                "runs":[{"x":1,"cells":["\(text)"]}]}],"cursor":null,"pictures":[],"tab":null,
                "panes":[]}}}
                """)
        }
        var cells = Cells()
        for (message, redrawn) in [
            (try screen(true, 0, "a"), IndexSet([0, 1])), (try screen(false, 1, "b"), IndexSet([1])),
        ] {
            guard case .screen(let screen) = message else { return XCTFail("\(message)") }
            XCTAssertNil(screen.title)
            XCTAssertEqual(cells.take(screen), redrawn)
        }
        XCTAssertEqual(cells.rows.map { $0.map(\.text) }, [[" ", "a"], [" ", "b"]])
    }

    func testTheOtherMessagesAreRead() throws {
        XCTAssertEqual(try decode(#"{"Native":{"Hello":{"version":1}}}"#), .hello(version: 1))
        XCTAssertEqual(try decode(#"{"Exit":{"message":null}}"#), .exit(message: nil))
        XCTAssertEqual(try decode(#"{"Exit":{"message":"bye"}}"#), .exit(message: "bye"))
        XCTAssertEqual(
            try decode(#"{"Native":{"Page":{"tab":2,"shown":null}}}"#), .page(tab: 2, nil))
        XCTAssertEqual(
            try decode(
                #"{"Native":{"Page":{"tab":2,"shown":{"pane":5,"address":"https://example.com/"}}}}"#),
            .page(tab: 2, Page(pane: 5, address: "https://example.com/")))
        XCTAssertEqual(try decode(#"{"Native":{"Pointer":"text"}}"#), .pointer("text"))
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
            try encoded(.key(Key(.char("a"), Mods(ctrl: true)))),
            [
                "Native": [
                    "Key": [
                        "code": ["Char": "a"], "mods": ["shift": false, "alt": false, "ctrl": true],
                    ]
                ]
            ])
        XCTAssertEqual(
            try encoded(.scroll(pane: 3, rows: -4)),
            ["Native": ["Scroll": ["pane": 3, "rows": -4]]])
        XCTAssertEqual(try encoded(.focus(true)), ["Native": ["Focus": true]])
        XCTAssertEqual(try encoded(.run("diff")), ["Native": ["Run": "diff"]])
        XCTAssertEqual(try encoded(.copy), ["Native": "Copy"])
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
