import XCTest

@testable import SwitchboardKit

/// Autopilot's board, from an `autopilot` view as the server sends it.
final class AutopilotBoardTests: XCTestCase {
    private static let hour: Core.Millis = 3_600_000
    private let landed = Core.Millis(Date.now.timeIntervalSince1970 * 1000)

    private func item(_ id: String, _ title: String, says: String = "", ticket: String? = nil, more: String = "") -> String {
        let ticket = ticket.map { #","ticket":"\#($0)""# } ?? ""
        return """
            {"id":"\(id)","title":"\(title)","detail":"\(says)","state":"idle","search_text":"","offers":[]\(ticket),
             "work":{"title":"\(title)","says":"\(says)","failed":false,"after":[]\(more)}}
            """
    }

    private func control(_ groups: [(String, [String])]) throws -> MissionControl {
        let groups = groups.map { #"{"title":"\#($0.0)","is_folded":false,"items":[\#($0.1.joined(separator: ","))]}"# }
        let tab = { (id: Int, pr: String) in
            """
            {"id":\(id),"number":\(id),"name":"t","session":"main","group":"working","place":\(id),"claude":"idle",
             "badge":"idle","says":"","seen":true,"flagged":false,"panes":[\(id * 10)]\(pr)}
            """
        }
        let prompt = """
            {"id":"p","pane":30,"before_session":false,"question":"Run git push?","options":[],"several":false,
             "more_in_pane":false,"steps":[],"answers":[]}
            """
        var parts = Core.Parts()
        parts.listed = ["autopilot"]
        for part in [
            #"{"type":"tabs","groups":[],"tabs":[\#(tab(2, "")),\#(tab(3, "")),\#(tab(4, #","pr":"acme/web#41""#))]}"#,
            #"{"type":"prompts","prompts":[\#(prompt)]}"#,
            """
            {"type":"views","views":[{"id":"autopilot","heading":"Work","title":"Autopilot","line":"web · 2 of 3 working",
             "needs_you":1,"state":"idle","groups":[\(groups.joined(separator: ","))],"offers":[],"standing":{"type":"loaded"}}]}
            """,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        var control = MissionControl()
        control.hold(parts)
        control.show(MissionControl.autopilot)
        return control
    }

    private func full() throws -> MissionControl {
        let blockers = (1...4).map { #"{"title":"Blocker \#($0)","tab":\#($0)}"# }.joined(separator: ",")
        return try control([
            ("Next up", [
                item("next", "Retry webhooks", says: "opens next", ticket: "acme/web#7", more: #","place":1,"priority":2,"page":"https://github.com/acme/web/issues/7""#),
                item("planned", "Count retries", says: "", more: #","place":12,"plan":"Plan - Count.md""#),
                item("bare", "Name the queue", more: #","place":3,"no_plan":"Plan not found: Queue""#),
            ]),
            ("Blocked", [
                item("held", "Report retries", says: "waits on Blocker 1", more: #","after":[\#(blockers)]"#).replacingOccurrences(of: #""after":[],"#, with: "")
            ]),
            ("Working", [item("work", "Log retries", says: "reviewing", more: #","tab":2,"progress":{"done":2,"of":8}"#)]),
            ("Waiting on you", [item("asks", "Push it", says: "asks", more: #","tab":3,"progress":{"done":4,"of":8}"#)]),
            ("Landing", [
                item("land", "Ship it", says: "testing", ticket: "acme/web#9", more: #","tab":4,"progress":{"done":7,"of":8},"lands_by":"auto-merge""#)
                    .replacingOccurrences(of: #""failed":false"#, with: #""failed":true"#)
            ]),
            ("Landed", [item("done", "Old one", more: #","progress":{"done":8,"of":8},"started":\#(landed - Self.hour * 3 / 2),"ended":\#(landed)"#)]),
            ("Skipped", [item("skip", "Not this", says: "skipped by you")]),
        ])
    }

    func testAnAutopilotViewIsTheBoardsColumnsAndCards() throws {
        let control = try full()
        let board = AutopilotBoard(control.sections(of: "autopilot"))
        XCTAssertEqual(board.columns.map(\.title), ["Next", "Blocked", "Working", "Needs You", "Landing", "Landed"])
        XCTAssertEqual(board.columns.map(\.rows.count), [3, 1, 1, 1, 1, 1])
        XCTAssertEqual(board.skipped.map(\.title), ["Not this"])
        XCTAssertEqual(board.skipped.first?.card?.says, ["Skipped by you"])
        XCTAssertEqual(control.line(of: "autopilot"), "web · 2 of 3 working")

        let cards = Dictionary(uniqueKeysWithValues: board.columns.flatMap(\.rows).map { ($0.id, $0.card!) })
        XCTAssertEqual(board.columns[0].rows.map(\.card?.name), ["1st", "12th", "3rd"])
        XCTAssertEqual(cards["next"]?.about, "Issue 7")
        XCTAssertEqual(cards["next"]?.says, ["Priority 2"])
        XCTAssertNil(cards["next"]?.progress)
        XCTAssertEqual(cards["held"]?.name, "Blocked")
        XCTAssertEqual(cards["held"]?.after.map(\.title), ["Blocker 1", "Blocker 2", "Blocker 3"])
        XCTAssertEqual(cards["held"]?.more, 1)
        XCTAssertEqual(cards["work"]?.number, 2)
        XCTAssertEqual(cards["work"]?.says, ["Reviewing"])
        XCTAssertEqual(cards["work"]?.progress, 0.25)
        XCTAssertEqual(cards["work"]?.state, .working)
        XCTAssertEqual(cards["asks"]?.says, ["Asks: Run git push?"])
        XCTAssertEqual(cards["asks"]?.state, .needsYou)
        XCTAssertEqual(cards["land"]?.about, "PR 41")
        XCTAssertEqual(cards["land"]?.says, ["Testing", "Auto-merge"])
        XCTAssertEqual(cards["land"]?.state, .failed)
        XCTAssertEqual(cards["done"]?.name, "✓ Merged")
        XCTAssertEqual(cards["done"]?.took(by: .now), "1h 30m")
        XCTAssertEqual(cards["done"]?.progress, 1)
    }

    func testOnlyBlockedAndSkippedAreLeftOutWhileEmpty() throws {
        let board = AutopilotBoard(try control([("Working", [item("work", "Log retries")])]).sections(of: "autopilot"))
        XCTAssertEqual(board.columns.map(\.title), ["Next", "Working", "Needs You", "Landing", "Landed"])
        XCTAssertTrue(board.skipped.isEmpty)
    }

    func testBesideTheBoardIsTheItemsPageItsPlanOrWhyNeither() throws {
        var control = try full()
        XCTAssertEqual(control.page, "https://github.com/acme/web/issues/7")
        XCTAssertNil(control.reading)
        XCTAssertEqual(control.press(Key(.char("J"))), .scrollPage(1))
        XCTAssertEqual(control.press(Key(.char("u"), Mods(ctrl: true))), .scrollPageHalf(-1))
        _ = control.press(Key(.char("j")))
        XCTAssertEqual(control.isBeside, .whole(.note("Plan - Count.md")))
        XCTAssertNil(control.press(Key(.char("J"))))
        _ = control.press(Key(.char("j")))
        XCTAssertEqual(control.isBeside, .nothing("Plan not found: Queue"))
        control.give(keysTo: .beside)
        XCTAssertNil(control.press(Key(.named("Esc"), Mods(alt: true))))
        XCTAssertEqual(control.focus, .list)
    }

    func testItsKeysMoveBetweenTheCardsAndIntoThePage() throws {
        var control = try full()
        let chosen = { (control: MissionControl) in control.chosen(in: "autopilot")?.id }
        _ = control.press(Key(.char("l")))
        XCTAssertEqual(chosen(control), "held")
        _ = control.press(Key(.char("h")))
        XCTAssertEqual(chosen(control), "next")
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)
        XCTAssertEqual(control.press(Key(.char("m"))), .viewMenu)
        _ = control.press(Key(.char("w"), Mods(ctrl: true)))
        _ = control.press(Key(.char("l")))
        XCTAssertEqual(control.focus, .beside)
        // The page is at the right, so its edge moved right makes it narrower.
        let right = Key(.char("e"), Mods(alt: true))
        let width = control.widths.beside("autopilot")
        XCTAssertNil(control.press(right, edges: [right: 5]))
        XCTAssertLessThan(control.widths.beside("autopilot"), width)
    }

    func testTheChosenItemStaysSoAsATabTakesIt() throws {
        var control = try full()
        let others = [item("other", "Another", more: #","place":1"#)]
        let page = #","tab":2,"page":"https://github.com/acme/web/issues/7""#
        let taken = item("pilot:@2", "Retry webhooks", says: "planning", ticket: "acme/web#7", more: page)
        control.hold(try self.control([("Next up", others), ("Working", [taken])]).parts)
        XCTAssertEqual(control.chosen(in: "autopilot")?.id, "pilot:@2")
        XCTAssertEqual(control.page, "https://github.com/acme/web/issues/7")
    }

    func testThePageHasTheKeyAfterCtrlWUnlessItChoosesAPane() throws {
        var control = try full()
        control.give(keysTo: .beside)
        let lead = Key(.char("w"), Mods(ctrl: true))
        for key in [Key(.char("q")), Key(.named("Esc")), lead] {
            _ = control.press(lead)
            XCTAssertFalse(control.pressAfterChoosing(inPage: key))
            XCTAssertFalse(control.isChoosingPane)
            XCTAssertEqual(control.focus, .beside)
        }
        _ = control.press(lead)
        XCTAssertTrue(control.pressAfterChoosing(inPage: Key(.char("h"))))
        XCTAssertEqual(control.focus, .list)
    }

    func testAmongSeveralViewsARowKeepsItsIssue() throws {
        let row = item("next", "Retry webhooks").replacingOccurrences(
            of: #""id":"next","title":"Retry webhooks""#, with: #""id":"next","title":"1. acme/web#7: Retry webhooks""#)
        var control = try control([("Next up", [row])])
        XCTAssertEqual(control.chosen(in: "autopilot")?.title, "Retry webhooks")
        control.showSeveral(.init(views: ["autopilot", "tabs"], layout: .side))
        XCTAssertEqual(control.chosen(in: "autopilot")?.title, "1. acme/web#7: Retry webhooks")
    }

    func testAFilterLeavesTheCardsItFinds() throws {
        var control = try full()
        for key in KeyMap.keys(typing: "/webhooks") { _ = control.press(key) }
        let board = AutopilotBoard(control.sections(of: "autopilot"))
        XCTAssertEqual(board.columns.flatMap(\.rows).map(\.id), ["next"])
        XCTAssertEqual(board.columns.count, 5)
    }

    func testTheChosenItemIsFollowedWhileAnotherViewIsInFront() throws {
        var control = try full()
        control.choose("planned", in: "autopilot")
        control.show("tabs")
        let first = [item("other", "Another", more: #","place":1"#)]
        let taken = item("pilot:@2", "Count retries", says: "planning", more: #","tab":2"#)
        control.hold(try self.control([("Next up", first), ("Working", [taken])]).parts)
        control.show("autopilot")
        XCTAssertEqual(control.chosen(in: "autopilot")?.id, "pilot:@2")
    }

    func testWhatIsBesideAMissingItemStaysUntilItIsBackOrThePersonMovesOn() throws {
        let whole = try full().parts
        let without = try self.control([("Working", [item("work", "Log retries", more: #","tab":2"#), item("bare", "Name the queue")])]).parts
        for (id, beside) in [("next", MissionControl.Beside.page("https://github.com/acme/web/issues/7")), ("planned", .whole(.note("Plan - Count.md")))] {
            var control = try full()
            control.choose(id, in: "autopilot")
            control.give(keysTo: .beside)
            for _ in 1...2 {
                control.hold(without)
                XCTAssertTrue(control.isMissing)
                XCTAssertNil(control.chosen(in: "autopilot"))
                XCTAssertEqual(control.isBeside, beside)
                XCTAssertEqual(control.focus, .beside)
            }
            var off = control
            var gone = without
            gone.views["autopilot"] = nil
            off.hold(gone)
            XCTAssertNil(off.isBeside)
            // Come back to, it is on what is there now.
            for comes in [{ $0.show("tabs"); $0.show("autopilot") }, { $0.open(Viewing(view: "autopilot", item: id)) }] as [(inout MissionControl) -> Void] {
                var back = control
                comes(&back)
                XCTAssertFalse(back.isMissing)
                XCTAssertNotNil(back.chosen(in: "autopilot"))
            }
            var unbrowsed = control
            var set = without
            set.hold(try Core.decoder.decode(Core.Holds.self, from: Data(#"{"type":"settings","settings":[{"name":"browser_view","category":"","words":"","detail":"","kind":"on_off","choices":[],"value":false,"scope":"everywhere"}]}"#.utf8)))
            unbrowsed.hold(set)
            XCTAssertEqual(unbrowsed.page, nil)
            XCTAssertEqual(unbrowsed.isBeside == nil, id == "next")
            var moved = control
            control.hold(whole)
            XCTAssertEqual(control.chosen(in: "autopilot")?.id, id)
            XCTAssertEqual(control.focus, .beside)
            moved.give(keysTo: .list)
            _ = moved.press(Key(.char("j")))
            let now = moved.chosen(in: "autopilot")?.id
            XCTAssertEqual(now, id == "next" ? "work" : "bare")
            moved.hold(whole)
            XCTAssertEqual(moved.chosen(in: "autopilot")?.id, now)
        }
    }

    func testACardPressedClosesTheGoToLine() throws {
        var control = try full()
        _ = control.press(Key(.char("v")))
        XCTAssertNotNil(control.naming)
        control.press("work", in: "autopilot")
        XCTAssertNil(control.naming)
    }

    func testWhyItIsStoppedIsSaidWhole() throws {
        let run = { (paused: Bool, held: String, said: String) in
            try Core.decoder.decode(
                Core.AutopilotRun.self,
                from: Data(
                    """
                    {"note":"Work","paused":\(paused),"away":false,"held":\(held),"said":"\(said)","tabs_at_once":2,
                     "spent":0,"done_by":"","landed_today":0,"tabs":[]}
                    """.utf8))
        }
        XCTAssertEqual(try run(false, "null", "").stops, [])
        XCTAssertEqual(try run(true, #""past today's limit""#, "the note is gone").stops, ["Paused by you", "Past today's limit", "The note is gone"])
    }

    func testAPlansWordsAreWithoutWhatItsCardSays() throws {
        let body = { (text: String) in
            let note = #"{"id":"a.md","title":"Plan - A","line":"","state":"open","read":{"reading":false}}"#
            let json = try JSONEncoder().encode(text)
            let whole = #"{"note":\#(note),"text":\#(String(decoding: json, as: UTF8.self))}"#
            return try Core.decoder.decode(Core.WholeNote.self, from: Data(whole.utf8)).plan
        }
        XCTAssertEqual(try body("# Plan - A\n\nItem: \"A\"\n\nDo it\n"), "Do it\n")
        XCTAssertEqual(try body("# Plan - A\n\nItem: \"A\"\n"), "")
        XCTAssertEqual(try body("# Plan - Renamed since\nItem: x\nDo it"), "Do it")
        XCTAssertEqual(try body("Item: x\nDo it"), "Do it")
        XCTAssertEqual(try body("# Plan - A\r\nItem: x\r\n\r\nDo it\r\nThen that"), "Do it\nThen that")
    }

    func testComingBackToAnItemATabHasTakenSinceFindsIt() throws {
        var control = try full()
        control.open(Viewing(view: "autopilot", item: "planned"))
        let first = [item("other", "Another", more: #","place":1"#)]
        let taken = item("pilot:@2", "Count retries", says: "planning", more: #","tab":2"#)
        control.hold(try self.control([("Next up", first), ("Working", [taken])]).parts)
        control.open(Viewing(view: "autopilot", item: "planned"))
        XCTAssertEqual(control.chosen(in: "autopilot")?.id, "pilot:@2")
    }

    func testABlockedItemWhoseStartFailedSaysWhy() throws {
        let failed = item("held", "Report", says: "start failed: no room", more: #","after":[{"title":"One"}]"#)
            .replacingOccurrences(of: #""failed":false,"after":[]"#, with: #""failed":true"#)
        let card = AutopilotBoard(try control([("Blocked", [failed])]).sections(of: "autopilot")).columns[1].rows[0].card
        XCTAssertEqual(card?.says, ["Start failed: no room"])
        XCTAssertEqual(card?.after.count, 1)
    }

    func testWhatIsTypedForAnAddressIsOneOrASearch() throws {
        let typed = { try PageAddress.typed($0, search: "https://find.example.com/?q=%s") }
        XCTAssertEqual(try typed("https://example.com/a"), "https://example.com/a")
        XCTAssertEqual(try typed("example.com/a"), "https://example.com/a")
        XCTAssertEqual(try typed("localhost:3000"), "http://localhost:3000")
        XCTAssertEqual(try typed("example.com:8443/job"), "https://example.com:8443/job")
        XCTAssertEqual(try typed("retry a hook"), "https://find.example.com/?q=retry%20a%20hook")
        XCTAssertEqual(try typed("why: a hook"), "https://find.example.com/?q=why%3A%20a%20hook")
        for refused in ["", "buildbox:8080/job", "mailto:someone@example.com", "http://example.com", "file:///etc/hosts"] {
            XCTAssertThrowsError(try typed(refused), refused)
        }
        XCTAssertThrowsError(try PageAddress.typed("a hook", search: "https://find.example.com/"))
    }
}
