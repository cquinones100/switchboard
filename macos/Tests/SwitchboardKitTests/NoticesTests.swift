import XCTest

@testable import SwitchboardKit

final class NoticesTests: XCTestCase {
    private func read(_ json: String) throws -> FromServer {
        try Frames.decode(tag: 2, payload: Data(json.utf8))
    }

    private let ask = Notice.Ask(
        pane: 4, prompt: "p1",
        answers: [.init(reply: "1", label: "Yes"), .init(reply: "2", label: "No")])

    func testANoticeIsReadWithItsAnswers() throws {
        XCTAssertEqual(
            try read(
                """
                {"Native":{"Notice":{"title":"Claude Code: 3:app","text":"Proceed?","tab":7,
                "ask":{"pane":4,"prompt":"p1","answers":[{"reply":"1","label":"Yes"},
                {"reply":"2","label":"No"}]}}}}
                """),
            .notice(Notice(title: "Claude Code: 3:app", text: "Proceed?", tab: 7, ask: ask)))
        XCTAssertEqual(
            try read(#"{"Native":{"Notice":{"title":"oncall","text":"down","tab":null,"ask":null}}}"#),
            .notice(Notice(title: "oncall", text: "down", tab: nil, ask: nil)))
    }

    func testAChoiceSaysWhichPromptItWasFor() {
        let notice = Notice(title: "", text: "", tab: 7, ask: ask)
        XCTAssertEqual(notice.message(for: .click), .open(tab: 7))
        XCTAssertEqual(notice.message(for: .answer(1)), .answer(pane: 4, prompt: "p1", reply: "2"))
        XCTAssertNil(notice.message(for: .answer(2)))
        XCTAssertEqual(
            notice.message(for: .reply("later")), .reply(pane: 4, prompt: "p1", text: "later"))
        let plain = Notice(title: "", text: "", tab: nil, ask: nil)
        XCTAssertNil(plain.message(for: .click))
        XCTAssertNil(plain.message(for: .reply("later")))
    }

    func testTheBadgeCountsTheTabsNotLookedAtAndTheMenuEveryOne() throws {
        let said = try read(
            """
            {"Native":{"Waiting":{"on":true,"tabs":[
            {"tab":7,"number":2,"name":"app","about":"permission: Bash","seen":false},
            {"tab":9,"number":5,"name":"docs","about":"","seen":true}]}}}
            """)
        guard case .waiting(let waiting) = said else { return XCTFail("\(said)") }
        XCTAssertEqual(waiting.badge, "1")
        XCTAssertEqual(waiting.count, "2")
        XCTAssertEqual(waiting.tabs.map(\.title), ["2  app (permission: Bash)", "5  docs"])
        XCTAssertNil(Waiting(on: true, tabs: [waiting.tabs[1]]).badge)
        XCTAssertNil(Waiting(on: false, tabs: waiting.tabs).badge)
        XCTAssertEqual(Waiting.off.count, "")
    }

    func testAWaitThatIsOverTakesItsNotificationAway() {
        let wait = Notice(title: "", text: "", tab: 7, ask: ask)
        let other = Notice(title: "", text: "", tab: 7, ask: nil)
        XCTAssertNotEqual(other.identifier, other.identifier)
        let shown = [wait.identifier, other.identifier]
        XCTAssertEqual(Notice.over(shown, .off), [wait.identifier])
        let still = Waiting.Tab(tab: 7, number: 1, name: "", about: "", seen: true)
        XCTAssertEqual(Notice.over(shown, Waiting(on: true, tabs: [still])), [])
    }
}
