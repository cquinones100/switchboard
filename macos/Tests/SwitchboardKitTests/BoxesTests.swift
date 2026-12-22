import XCTest

@testable import SwitchboardKit

final class BoxesTests: XCTestCase {
    private func decode(_ json: String) throws -> FromServer {
        try Frames.decode(tag: 2, payload: Data(json.utf8))
    }

    private func sent(_ message: ToServer) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return String(decoding: try encoder.encode(message), as: UTF8.self)
    }

    func testBoxesAreReadByTheirKind() throws {
        let message = try decode(
            """
            {"Native":{"Boxes":{"front":"Mission","shown":[
              {"id":1,"window":"Main","near":[3,4],"about":"2 home","what":{"Described":{"Question":
                {"text":"Close pane?","list":["sleep"],"chosen":"Yes"}}}},
              {"id":2,"window":"Main","near":null,"about":null,"what":{"Looks":{"x":80,"y":0,
                "cols":40,"rows":30,"title":"Before and after","tab":"planning","items":[
                {"title":"a.png","key":7,"pdf":false,"width":10,"height":20},
                {"title":"b.pdf","key":8,"pdf":true,"width":10,"height":20}],
                "chosen":null,"first":0}}},
              {"id":3,"window":"Mission","near":null,"about":null,"what":{"Later":{}}}]}}}
            """)
        guard case .boxes(let boxes) = message else { return XCTFail("\(message)") }
        XCTAssertEqual(boxes.front, .mission)
        XCTAssertEqual(boxes.shown[0].near, [3, 4])
        guard case .question(let question) = boxes.shown[0].what,
            case .looks(let looks) = boxes.shown[1].what
        else { return XCTFail("\(boxes)") }
        XCTAssertEqual(question.chosen, .yes)
        XCTAssertEqual(looks.subtitle, "1 picture · 1 PDF · planning")
        XCTAssertEqual(boxes.shown[2].what, .other)
    }

    func testMissionControlClosingIsToldFromAnotherMessage() throws {
        XCTAssertEqual(try decode(#"{"Native":{"Mission":null}}"#), .mission(nil))
        XCTAssertEqual(try decode(#"{"Native":{"Later":null}}"#), .other)
    }

    func testTheCursorIsAfterAsManyCharactersAsTheServerCounts() throws {
        let typed = try JSONDecoder().decode(Typed.self, from: Data(#"{"text":"né👍🏽x","cursor":4}"#.utf8))
        XCTAssertEqual(typed.parts.before, "né👍🏽")
        XCTAssertEqual(typed.parts.after, "x")
    }

    func testWhatTheMouseDoesIsSentAsTheServerReadsIt() throws {
        XCTAssertEqual(
            try sent(.act(box: 4, .take(2))), #"{"Native":{"Act":{"act":{"Take":2},"id":4}}}"#)
        XCTAssertEqual(
            try sent(.act(box: 4, .close)), #"{"Native":{"Act":{"act":"Close","id":4}}}"#)
        XCTAssertEqual(try sent(.mission(.row(-1))), #"{"Native":{"Mission":{"Row":-1}}}"#)
        XCTAssertEqual(try sent(.mission(.filter)), #"{"Native":{"Mission":"Filter"}}"#)
        XCTAssertEqual(try sent(.front(.main)), #"{"Native":{"Front":"Main"}}"#)
        XCTAssertEqual(try sent(.pane(3)), #"{"Native":{"Pane":3}}"#)
        XCTAssertEqual(
            try sent(.page(tab: 1, address: "https://a.b/")),
            #"{"Native":{"Page":{"address":"https://a.b/","tab":1}}}"#)
    }

    func testOnlyPagesOfTheWebAndOfThisComputerLoad() {
        for allowed in ["https://example.com/a", "http://localhost:3000", "http://127.0.0.1:8080/"] {
            XCTAssertTrue(PageAddress.isAllowed(URL(string: allowed)), allowed)
        }
        for refused in [
            "http://example.com", "file:///etc/passwd", "javascript:alert(1)", "https://",
            "http://localhost.example.com", "about:blank", "data:text/html,x",
        ] {
            XCTAssertFalse(PageAddress.isAllowed(URL(string: refused)), refused)
        }
        XCTAssertTrue(PageAddress.isAllowedInFrame(URL(string: "about:blank")))
        XCTAssertFalse(PageAddress.isAllowedInFrame(URL(string: "file:///etc/passwd")))
        XCTAssertEqual(PageAddress.typed(" example.com/a ")?.absoluteString, "https://example.com/a")
        XCTAssertEqual(PageAddress.typed("localhost:3000")?.absoluteString, "http://localhost:3000")
        XCTAssertNil(PageAddress.typed("http://example.com"))
        XCTAssertNil(PageAddress.typed(""))
    }

    func testMarkdownIsReadAsBlocks() {
        let text = """
            <!-- a comment -->
            ## Why
            One line
            and the next.

            - [x] done
              - deeper
            1. first
            > quoted
            > on

            | a | b |
            |---|:-:|
            | 1 | 2 |

            ```mermaid
            graph TD

            A-->B
            ```
            ---
            """
        XCTAssertEqual(
            MarkdownBlock.parse(text),
            [
                .heading(2, "Why"), .paragraph("One line\nand the next."),
                .item(depth: 0, mark: "☑", "done"), .item(depth: 1, mark: "•", "deeper"),
                .item(depth: 0, mark: "1.", "first"), .quote("quoted\non"),
                .table([["a", "b"], ["1", "2"]]), .code("mermaid", "graph TD\n\nA-->B"), .rule,
            ])
    }
}
