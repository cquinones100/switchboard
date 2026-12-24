import XCTest

@testable import SwitchboardKit

final class PromptCardTests: XCTestCase {
    private func prompt(
        _ question: String = "Which?", options: Int = 4, words: Int? = nil, several: Bool = false,
        ticked: Set<Int> = [], typed: String? = nil, steps: String = "[]", on: Int = 1, id: String = "p1"
    ) throws -> Core.Prompt {
        let options = (1...options).map {
            #"{"number":\#($0),"words":"\#($0 == words ? typed ?? "other" : "option \($0)")","detail":"","ticked":\#(several ? "\(ticked.contains($0))" : "null")}"#
        }
        let json = """
            {"id":"\(id)","pane":1,"before_session":false,"question":"\(question)",
            "options":[\(options.joined(separator: ","))],"on":{"type":"option","number":\(on)},
            "several":\(several),"more_in_pane":false,"words":\(words.map(String.init) ?? "null"),"steps":\(steps),
            "showing":0,"answers":[]}
            """
        return try Core.decoder.decode(Core.Prompt.self, from: Data(json.utf8))
    }

    private func choice(_ what: String) -> PromptCard.Does { .run("answer", ["choice": [what]]) }

    func testANumberReturnAndEscAnswer() throws {
        var card = PromptCard(try prompt(on: 2))
        XCTAssertEqual(card.lit, 1)
        XCTAssertEqual(card.press(Key(.char("4"))), choice("4"))
        XCTAssertEqual(card.press(Key(.named("Down"))), .nothing)
        XCTAssertEqual(card.press(Key(.named("Enter"))), choice("1"))
        XCTAssertEqual(card.press(Key(.named("Esc"))), choice("cancel"))
        XCTAssertEqual(card.press(Key(.char("7"))), .notIts)
        XCTAssertEqual(card.press(Key(.char("d"), Mods(alt: true))), .notIts)
        XCTAssertEqual(card.press(Key(.named("Right"))), .notIts)
    }

    func testTheOptionThatTakesWordsIsTypedInto() throws {
        var card = PromptCard(try prompt(words: 4))
        XCTAssertEqual(card.press(Key(.char("4"))), .nothing)
        XCTAssertTrue(card.isTyping)
        XCTAssertEqual(card.press(Key(.named("Enter"))), .nothing, "with no words")
        for scalar in "no 2x".unicodeScalars { XCTAssertEqual(card.press(Key(.char(scalar))), .nothing) }
        XCTAssertEqual(card.press(Key(.named("Backspace"))), .nothing)
        // The question drawn again keeps what is typed; another one doesn't.
        card.take(try prompt(words: 4, id: "p2"))
        XCTAssertEqual(card.typed, "no 2")
        let sends = PromptCard.Does.run("answer", ["words": ["no 2"]])
        XCTAssertEqual(card.press(Key(.named("Enter"))), sends)
        XCTAssertEqual(card.press(Key(.named("Enter"))), .nothing, "on its way")
        card.came(false)
        XCTAssertEqual(card.typed, "no 2", "refused, it is still there")
        XCTAssertEqual(card.press(Key(.named("Enter"))), sends)
        card.came(true)
        XCTAssertEqual(card.typed, "")
        card.type("more")
        card.take(try prompt("Another?", words: 4))
        XCTAssertEqual(card.typed, "")
        XCTAssertEqual(card.lit, 0)
    }

    func testSeveralAreTickedThenSubmitted() throws {
        var card = PromptCard(try prompt(options: 2, several: true))
        XCTAssertEqual(card.rows.last, .submit)
        XCTAssertEqual(card.press(Key(.char("2"))), choice("2"))
        card.take(try prompt(options: 2, several: true, ticked: [2], id: "p2"))
        XCTAssertEqual(card.lit, 1)
        XCTAssertEqual(card.press(Key(.char(" "))), choice("2"))
        XCTAssertEqual(card.press(Key(.named("Down"))), .nothing)
        XCTAssertEqual(card.press(Key(.named("Enter"))), choice("submit"))
    }

    func testSubmitSendsWordsLeftInTheFieldFirst() throws {
        var card = PromptCard(try prompt(options: 3, words: 3, several: true))
        _ = card.press(Key(.char("3")))
        card.type("mine")
        _ = card.press(Key(.named("Down")))
        XCTAssertEqual(card.press(Key(.named("Enter"))), .run("answer", ["words": ["mine"]]))
        XCTAssertEqual(card.next(), .nothing, "not taken yet")
        card.came(true)
        XCTAssertEqual(card.next(), .nothing, "not shown yet")
        card.take(try prompt(options: 3, words: 3, several: true, ticked: [3], id: "p2"))
        XCTAssertEqual(card.next(), choice("submit"))
        XCTAssertEqual(card.next(), .nothing, "once")
        // Ticked by those, it waits to show the next.
        let ticked = { (typed: String) in
            try self.prompt(options: 3, words: 3, several: true, ticked: [3], typed: typed)
        }
        card.take(try ticked("mine"))
        card.type("yours")
        _ = card.press(Key(.named("Enter")))
        card.came(true)
        XCTAssertEqual(card.next(), .nothing)
        card.take(try ticked("mine yours"))
        XCTAssertEqual(card.next(), choice("submit"))
        // Refused, they stay and nothing is submitted.
        card.type("more")
        _ = card.press(Key(.named("Enter")))
        card.came(false)
        XCTAssertEqual(card.next(), .nothing)
        XCTAssertEqual(card.typed, "more")
    }

    func testStepsGoBackAndForward() throws {
        let steps = #"[{"name":"One","answered":true,"submits":false},{"name":"Two","answered":false,"submits":false}]"#
        var card = PromptCard(try prompt(steps: steps))
        XCTAssertEqual(card.press(Key(.named("Right"))), .run("step", ["step": ["forward"]]))
        XCTAssertEqual(card.press(Key(.named("BackTab"))), .run("step", ["step": ["back"]]))
        XCTAssertEqual(card.step("Two"), .run("step", ["step": ["Two"]]))
    }
}
