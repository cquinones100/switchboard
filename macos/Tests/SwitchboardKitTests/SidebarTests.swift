import XCTest

@testable import SwitchboardKit

/// The sidebar's list and a tab's menu, from parts as the server sends them.
final class SidebarTests: XCTestCase {
    private func tab(
        _ id: Int, _ name: String, in group: String, at place: Int = 0, session: String = "main", panes: [Int]? = nil,
        color: String = "null"
    ) -> String {
        """
        {"id":\(id),"number":\(id),"name":"\(name)","session":"\(session)","group":"\(group)","place":\(place),
         "claude":"idle","badge":"idle","color":\(color),"says":"","seen":true,"flagged":false,"panes":\(panes ?? [id * 10])}
        """
    }

    private func prompt(
        _ id: String, in pane: Int, _ question: String, words: Int? = nil, more: String = #""several":false,"more_in_pane":false"#
    ) -> String {
        let own = words.map { #","words":\#($0)"# } ?? ""
        return """
            {"id":"\(id)","pane":\(pane),"before_session":false,"question":"\(question)","options":[
             {"number":1,"words":"Yes","detail":""},{"number":2,"words":"No","detail":"Stops"},
             {"number":3,"words":"Type something","detail":""}],\(more),"steps":[],"answers":[]\(own)}
            """
    }

    private static let usualGroups = [
        #"{"key":"needs","name":"Needs you"}"#, #"{"key":"working","name":"Working"}"#, #"{"key":"idle","name":"Idle"}"#,
    ]

    private func parts(_ tabs: [String], prompts: [String] = [], groups: [String] = usualGroups) throws -> Core.Parts {
        var parts = Core.Parts()
        for part in [
            #"{"type":"tabs","groups":[\#(groups.joined(separator: ","))],"tabs":[\#(tabs.joined(separator: ","))]}"#,
            #"{"type":"prompts","prompts":[\#(prompts.joined(separator: ","))]}"#,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        return parts
    }

    private func usual() throws -> Core.Parts {
        try parts([
            tab(1, "planning", in: "working", at: 1), tab(2, "note ids", in: "needs", panes: [5, 6]),
            tab(3, "review", in: "working"), tab(4, "elsewhere", in: "idle", session: "other"),
        ])
    }

    func testItListsTheTabsOfTheSessionInFrontInTheServersGroups() throws {
        var sidebar = Sidebar()
        sidebar.hold(try usual(), front: 1)
        XCTAssertEqual(sidebar.sections.map(\.group.name), ["Needs you", "Working"], "none left empty")
        XCTAssertEqual(sidebar.rows, [.group("needs"), .tab(2), .group("working"), .tab(3), .tab(1)])
        sidebar.hold(try usual(), front: 2)
        XCTAssertEqual(sidebar.rows.prefix(4), [.group("needs"), .tab(2), .pane(5, of: 2), .pane(6, of: 2)])
        sidebar.hold(try usual(), front: 4)
        XCTAssertEqual(sidebar.rows, [.group("idle"), .tab(4)])
    }

    func testATabHasTheColorATerminalDrawsItIn() throws {
        let hue = { (hue: Int, step: String, shade: String) in
            #"{"type":"hue","hue":\#(hue),"step":"\#(step)","shade":"\#(shade)"}"#
        }
        // As src/tabs/color.rs has them in a test of its own.
        let drawn: [(String, Int, isDark: Bool)] = [
            (hue(315, "light", "soft"), 0xEBA2C6, false),
            (hue(129, "deep", "soft"), 0x5FDD84, false),
            (hue(243, "light", "vivid"), 0x5B48FF, true),
            (hue(199, "deep", "vivid"), 0x187CB8, true),
            (hue(64, "light", "vivid"), 0x3EEF23, false),
            (#"{"type":"gray"}"#, 0x8A8A8A, true),
        ]
        var sidebar = Sidebar()
        for (color, hex, isDark) in drawn {
            sidebar.hold(try parts([tab(1, "planning", in: "idle", color: color)]), front: 1)
            let its = try XCTUnwrap(sidebar.sections.first?.tabs.first?.color)
            XCTAssertEqual(its.rgb, RGB(hex), color)
            XCTAssertEqual(its.takesDarkWords, !isDark, color)
        }
        sidebar.hold(try usual(), front: 1)
        XCTAssertNil(sidebar.sections.first?.tabs.first?.color)
    }

    func testItsKeysMoveGoAndOpenMenus() throws {
        var sidebar = Sidebar()
        sidebar.hold(try usual(), front: 2)
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .notIts)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.chosen, .tab(2))
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .menu(2, toGo: true))
        XCTAssertEqual(sidebar.press(Key(.char("m"))), .menu(2, toGo: false))
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(2, 5))
        XCTAssertEqual(sidebar.on, On(tab: 2, pane: 5))
        XCTAssertEqual(sidebar.press(Key(.char("x"))), .takeOff(5))
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .go(2, 5))
        sidebar.hold(try usual(), front: 1)
        XCTAssertEqual(sidebar.chosen, .group("working"), "the nearest row left")
        XCTAssertNil(sidebar.on)
        XCTAssertEqual(sidebar.press(Key(.char("G"))), .bring(1, nil))
        XCTAssertEqual(sidebar.press(Key(.char("l"))), .go(1, nil))
        XCTAssertEqual(sidebar.press(Key(.named("Right"))), .go(1, nil))
        XCTAssertEqual(sidebar.press(Key(.named("Esc"))), .leave)
        // A tab that moves to another group stays the one lit.
        sidebar.leave()
        let moved = try parts([tab(1, "planning", in: "needs"), tab(3, "review", in: "working")])
        sidebar.hold(moved, front: 1)
        sidebar.takeKeys()
        sidebar.hold(moved, front: 3)
        XCTAssertEqual(sidebar.chosen, .tab(1))
        XCTAssertEqual(sidebar.rows, [.group("needs"), .tab(1), .group("working"), .tab(3)])
        // As it does while its new group is yet to come.
        let early = try parts([tab(1, "planning", in: "flagged"), tab(3, "review", in: "working")])
        sidebar.hold(early, front: 3)
        XCTAssertEqual(sidebar.chosen, .tab(1))
    }

    func testMovingOntoATabBringsItToTheFrontAndKeepsTheKeys() throws {
        var sidebar = Sidebar()
        sidebar.hold(try usual(), front: 1)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.press(Key(.char("k"))), .bring(3, nil))
        XCTAssertTrue(sidebar.hasKeys)
        sidebar.hold(try usual(), front: 3)
        XCTAssertEqual(sidebar.chosen, .tab(3))
        XCTAssertEqual(sidebar.press(Key(.named("Up"))), .moved, "a heading brings nothing")
        XCTAssertEqual(sidebar.chosen, .group("working"))
        XCTAssertEqual(sidebar.press(Key(.char("p"), Mods(ctrl: true))), .bring(2, nil))
        // In front, its panes are listed under it, and stepped through next.
        sidebar.hold(try usual(), front: 2)
        XCTAssertEqual(sidebar.press(Key(.named("Down"))), .bring(2, 5))
        XCTAssertEqual(sidebar.press(Key(.char("n"), Mods(ctrl: true))), .bring(2, 6))
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .moved)
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(3, nil))
        sidebar.hold(try usual(), front: 3)
        XCTAssertEqual(sidebar.chosen, .tab(3))
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(1, nil), "on from it")
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .moved, "no further")
        XCTAssertTrue(sidebar.hasKeys)
    }

    func testTheTabsHoldStillWhileItHasTheKeys() throws {
        let asking = ["a", "b"].enumerated().map { tab($0 + 1, $1, in: "needs", at: $0) }
        var sidebar = Sidebar()
        sidebar.hold(try parts(asking + [tab(3, "c", in: "idle")]), front: 3)
        sidebar.takeKeys()
        let rows = sidebar.rows
        XCTAssertEqual(rows, [.group("needs"), .tab(1), .tab(2), .group("idle"), .tab(3)])
        XCTAssertEqual(sidebar.press(Key(.char("g"))), .moved)
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(1, nil))
        // Seen, each is idle, their group no longer sent, and one is opened.
        let idle = [#"{"key":"idle","name":"Idle"}"#], waiting = [#"{"key":"waiting","name":"Waiting on a tab"}"#]
        let (c, d) = (tab(3, "c", in: "idle"), tab(4, "d", in: "idle", at: 1))
        let seen = try parts([c, d, tab(1, "a", in: "idle", at: 2), tab(2, "b", in: "idle", at: 3)], groups: idle)
        sidebar.hold(seen, front: 1)
        XCTAssertEqual(sidebar.rows, rows + [.tab(4)])
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(2, nil), "none skipped")
        // One whose status is set by hand goes where it is filed.
        var filed = sidebar
        filed.letGo(1)
        XCTAssertEqual(filed.rows, [.group("needs"), .tab(2), .group("idle"), .tab(3), .tab(4), .tab(1)])
        // One that starts to wait on another tab goes where it does.
        let waits = [c, d, tab(1, "a", in: "waiting"), tab(2, "b", in: "idle", at: 3)]
        sidebar.hold(try parts(waits, groups: waiting + idle), front: 2)
        XCTAssertEqual(sidebar.sections.first { $0.id == "waiting" }?.tabs.map(\.id), [1])
        sidebar.hold(seen, front: 2)
        sidebar.leave()
        XCTAssertEqual(sidebar.rows.first, .group("idle"))
        XCTAssertEqual(sidebar.sections.count, 1)
    }

    func testGroupsFoldAndATabGoneToUnfoldsItsOwn() throws {
        var sidebar = Sidebar()
        sidebar.hold(try usual(), front: 1)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.press(Key(.char("z"))), .moved)
        XCTAssertEqual(sidebar.rows, [.group("needs"), .tab(2), .group("working")])
        XCTAssertEqual(sidebar.chosen, .group("working"))
        XCTAssertEqual(sidebar.press(Key(.char("l"))), .bring(3, nil))
        XCTAssertEqual(sidebar.chosen, .tab(3), "its first tab, which stays where it is")
        XCTAssertEqual(sidebar.fold("working"), .moved)
        XCTAssertEqual(sidebar.fold("working"), .bring(3, nil), "by a click too")
        sidebar.fold("working")
        sidebar.leave()
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.chosen, .group("working"), "which has the tab in front")
        XCTAssertEqual(Sidebar(folded: sidebar.folded).folded, ["working"])
        sidebar.reveal(3)
        XCTAssertEqual(sidebar.folded, [])
        XCTAssertTrue(sidebar.rows.contains(.tab(3)))
        // One just opened is listed a moment after it is gone to.
        sidebar.fold("working")
        sidebar.reveal(9)
        XCTAssertEqual(sidebar.folded, ["working"])
        sidebar.hold(try parts([tab(1, "planning", in: "working"), tab(9, "new", in: "working")]), front: 9)
        XCTAssertEqual(sidebar.folded, [])
        sidebar.fold("working")
        sidebar.hold(try usual(), front: 1)
        XCTAssertEqual(sidebar.folded, ["working"], "once")
    }

    func testFindATabFiltersByName() throws {
        var sidebar = Sidebar(folded: ["working"])
        sidebar.hold(try usual(), front: 2)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(2, 5))
        XCTAssertEqual(sidebar.press(Key(.char("/"))), .bring(2, nil), "from its pane's row")
        XCTAssertEqual(sidebar.chosen, .tab(2), "where it was until something is typed")
        XCTAssertEqual(sidebar.press(Key(.char("N"))), .moved, "still the first")
        XCTAssertEqual(sidebar.press(Key(.char("N"))), .bring(1, nil))
        XCTAssertEqual(sidebar.filter?.text, "NN")
        XCTAssertEqual(sidebar.rows, [.tab(1)], "folded or not")
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .go(1, nil))
        sidebar.fold("needs")
        XCTAssertEqual(sidebar.folded, ["working"], "not out of sight")
        XCTAssertEqual(sidebar.press(Key(.char("x"))), .moved)
        XCTAssertEqual(sidebar.rows, [])
        XCTAssertTrue(sidebar.hasKeys)
        XCTAssertEqual(sidebar.press(Key(.named("Esc"))), .moved)
        XCTAssertNil(sidebar.filter)
        XCTAssertNotNil(sidebar.chosen)
        sidebar.find()
        XCTAssertEqual(sidebar.paste("rev"), .bring(3, nil))
        XCTAssertEqual(sidebar.rows, [.tab(3)])
        sidebar.leave()
        XCTAssertEqual(sidebar.rows.first, .group("needs"), "every tab again")
    }

    /// The usual tabs, and a Notifications view of two sources: Slack's, whose
    /// newest was dealt with, then the PRs'.
    private func notified(isOn: Bool = true, more: (id: String, title: String, detail: String)? = nil) throws -> Core.Parts {
        let item = { (id: String, title: String, detail: String, at: Int) in
            #"{"id":"\#(id)\u001f\#(at)","title":"\#(title)","detail":"\#(detail)","time":\#(at),"state":"idle","search_text":"","offers":[]}"#
        }
        let told = { (id: String) in #"{"id":"\#(id)","title":"","text":"","at":0,"read":false}"# }
        let slack = [
            item(#"slack\tD1"#, "@ Cy · #ops", "Done", 90), item(#"slack\tD2"#, "@ Ada · #general", "Ship it?", 40),
            item(#"slack\tD3"#, "DM Bo", "Hi", 30), item(#"slack\tD2"#, "@ Ada · #general", "Before", 20),
        ]
        let prs = [item(#"prs\tmerged:7"#, "PR 7 merged, web", "Keep IDs", 60)]
        let notes = more.map { [item($0.id, $0.title, $0.detail, 99)] } ?? []
        let ids = [#"slack\tD2"#, #"slack\tD3"#, #"prs\tmerged:7"#, "told:1"] + (more.map { [$0.id] } ?? [])
        var parts = try usual()
        for part in [
            """
            {"type":"views","views":[{"id":"notifications","heading":"Day","title":"Notifications","line":"","needs_you":3,
             "state":"idle","groups":[{"title":"Slack","is_folded":false,"items":[\(slack.joined(separator: ","))]},
             {"title":"PRs","is_folded":false,"items":[\(prs.joined(separator: ","))]},
             {"title":"Notes","is_folded":false,"items":[\(notes.joined(separator: ","))]}],"offers":[],"standing":{"type":"loaded"}}]}
            """,
            #"{"type":"notifications","notifications":[\#(ids.map(told).joined(separator: ","))]}"#,
            """
            {"type":"settings","settings":[{"name":"sidebar_notifications","category":"","words":"","detail":"","kind":"on_off",
             "choices":[],"value":\(isOn),"scope":"everywhere"}]}
            """,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        return parts
    }

    func testTheNotificationsAreALineASourceByTheirNewest() throws {
        var sidebar = Sidebar()
        sidebar.hold(try notified(), front: 1)
        XCTAssertEqual(sidebar.notices.map(\.title), ["PRs", "Slack"], "those dealt with order nothing")
        XCTAssertEqual(sidebar.notices.map(\.count), [1, 2])
        XCTAssertEqual(sidebar.notices.map(\.words), ["PR 7 merged, web · Keep IDs", "Ada · #general · Ship it?"])
        let written = try notified(more: (#"new-notes\tn"#, "Standup", "Written from Fathom into ~/Notes/Standup.md"))
        XCTAssertEqual(written.noticeLines.first?.words, "from Fathom · Standup")
        sidebar.hold(try notified(isOn: false), front: 1)
        XCTAssertEqual(sidebar.notices, [])
        sidebar.hold(try usual(), front: 1)
        XCTAssertEqual(sidebar.notices, [])
        XCTAssertEqual(sidebar.rows.last, .tab(1))
    }

    private func restarting(_ state: String, from started: Int = 1000, steps: Int = 2) throws -> Core.Parts {
        let all = [
            #"{"stage":"update","state":"done","detail":"3 commits, 2s","since":null}"#,
            #"{"stage":"build","state":"going","detail":"212 of ~415","since":3000}"#,
        ]
        let part = """
            {"type":"restart","restart":{"started":\(started),"head":"main at 1a2b3c4","state":\(state),
             "steps":[\(all.prefix(steps).joined(separator: ","))]}}
            """
        var parts = try usual()
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        return parts
    }

    private let building = #"{"type":"going","stage":"build","built":{"done":212,"of":415}}"#
    private let failed = #"{"type":"failed","cargo":true,"why":"cargo build failed","lines":["error: one","  --> a.rs"]}"#

    func testItsRestartIsAtTheTopThroughItsStagesAndWhatItCameTo() throws {
        var sidebar = Sidebar()
        sidebar.hold(try usual(), front: 1)
        XCTAssertNil(sidebar.restart)
        XCTAssertFalse(sidebar.rows.contains(.restart))

        sidebar.hold(try restarting(building), front: 1)
        XCTAssertEqual(sidebar.rows.first, .restart)
        var restart = try XCTUnwrap(sidebar.restart)
        XCTAssertEqual(restart.words, "Building")
        XCTAssertEqual(try XCTUnwrap(restart.portion), 212.0 / 415, accuracy: 0.001)
        XCTAssertEqual(restart.taken(by: Date(timeIntervalSince1970: 42)), "41s")
        XCTAssertEqual(restart.taken(by: Date(timeIntervalSince1970: 126)), "2m 05s")
        XCTAssertEqual(restart.steps.map(\.words), ["Fetched", "Building"])
        XCTAssertEqual(
            restart.steps.map { $0.note(by: Date(timeIntervalSince1970: 42)) }, ["3 commits, 2s", "212 of ~415, 39s"])

        sidebar.hold(try restarting(#"{"type":"going","stage":"restart","built":null}"#), front: 1)
        restart = try XCTUnwrap(sidebar.restart)
        XCTAssertEqual([restart.words, restart.note], ["Restarting", "every pane kept"])
        XCTAssertNil(restart.portion)
        XCTAssertNil(restart.taken(by: .now))

        sidebar.hold(try restarting(#"{"type":"done","commit":"1a2b3c4"}"#, from: 9000, steps: 0), front: 1)
        XCTAssertEqual(sidebar.restart?.words, "Restarted on 1a2b3c4")
        sidebar.openSteps()
        XCTAssertFalse(sidebar.areStepsOpen, "it has none")
        sidebar.find()
        XCTAssertFalse(sidebar.rows.contains(.restart), "a tab is what is found")
    }

    func testItsRestartsStepsOpenAndAFailureReadIsToBeCleared() throws {
        var sidebar = Sidebar()
        sidebar.hold(try restarting(building), front: 1)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.press(Key(.char("g"))), .moved)
        XCTAssertEqual(sidebar.chosen, .restart)
        XCTAssertNil(sidebar.on)
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .restart)
        sidebar.openSteps()
        XCTAssertTrue(sidebar.areStepsOpen)
        XCTAssertFalse(sidebar.closeSteps(), "nothing to clear while it goes")

        sidebar.openSteps()
        sidebar.hold(try restarting(failed), front: 1)
        XCTAssertFalse(sidebar.areStepsOpen, "they close as it ends")
        let restart = try XCTUnwrap(sidebar.restart)
        XCTAssertEqual([restart.words, restart.note], ["Build failed", "click for why"])
        XCTAssertEqual(restart.failure, "error: one\n  --> a.rs")
        XCTAssertFalse(sidebar.closeSteps(), "not read yet")
        sidebar.openSteps()
        XCTAssertTrue(sidebar.closeSteps())
    }

    func testItsRestartHiddenComesBackAsItEnds() throws {
        var sidebar = Sidebar()
        sidebar.hold(try restarting(building), front: 1)
        sidebar.openSteps()
        sidebar.hideRestart()
        XCTAssertFalse(sidebar.areStepsOpen)
        XCTAssertFalse(sidebar.rows.contains(.restart))
        sidebar.hold(try restarting(#"{"type":"going","stage":"install","built":null}"#), front: 1)
        XCTAssertNil(sidebar.restart)
        sidebar.openSteps()
        XCTAssertEqual(sidebar.rows.first, .restart, "asked for again")
        sidebar.hideRestart()
        sidebar.hold(try restarting(failed), front: 1)
        XCTAssertEqual(sidebar.rows.first, .restart, "how it ended")
        sidebar.hideRestart()
        XCTAssertNotNil(sidebar.restart)
        sidebar.hold(try restarting(building, from: 5000), front: 1)
        XCTAssertNotNil(sidebar.restart, "another one")
    }

    func testItsKeysStepOntoTheNotificationsAfterTheLastTab() throws {
        var sidebar = Sidebar()
        sidebar.hold(try notified(), front: 1)
        sidebar.takeKeys()
        XCTAssertEqual(sidebar.chosen, .tab(1), "the last tab")
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .moved)
        XCTAssertEqual(sidebar.chosen, .notices("PRs"))
        XCTAssertNil(sidebar.on)
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .moved)
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .notifications("slack\tD2\u{1f}40"))
        XCTAssertEqual(sidebar.go(.notices("PRs")), .notifications("prs\tmerged:7\u{1f}60"))
        XCTAssertEqual(sidebar.press(Key(.char("m"))), .moved, "a tab's alone")
        XCTAssertEqual(sidebar.press(Key(.char("k"))), .moved)
        XCTAssertEqual(sidebar.press(Key(.char("k"))), .bring(1, nil))
        XCTAssertEqual(sidebar.chosen, .tab(1))
        sidebar.find()
        XCTAssertFalse(sidebar.rows.contains(.notices("PRs")), "a tab is what is found")
        XCTAssertEqual(sidebar.notices.count, 2, "though they still show")
    }

    func testATabsMenuAnswersWhatItsClaudeAsks() throws {
        let parts = try parts(
            [tab(1, "planning", in: "working"), tab(2, "note ids", in: "needs", panes: [5, 6])],
            prompts: [
                prompt("b", in: 6, "Second?"),
                prompt("a", in: 5, "Claude wants to run a command\\ngit push origin", words: 3),
            ])
        let (quiet, asking) = (try XCTUnwrap(parts.tabs[1]), try XCTUnwrap(parts.tabs[2]))
        XCTAssertNil(parts.prompt(of: quiet))
        XCTAssertEqual(OptionsMenu(of: quiet, asking: nil).title, "1 planning")
        XCTAssertEqual(OptionsMenu.first(of: quiet, asking: nil, keys: nil).map(\.does), [.goTo(1)])

        let prompt = try XCTUnwrap(parts.prompt(of: asking))
        XCTAssertEqual(prompt.id, "a", "the first pane's")
        var menu = OptionsMenu(of: asking, asking: prompt)
        XCTAssertEqual(menu.title, "Claude wants to run a command")
        XCTAssertEqual(menu.detail, "git push origin")
        menu.start(OptionsMenu.first(of: asking, asking: prompt, keys: nil), choosing: 2)
        XCTAssertEqual(menu.options?.map(\.words), ["Yes", "No", "Go to tab"], "but the one in words of your own")
        guard case .take(let gone) = menu.press(Key(.named("Enter"))) else { return XCTFail("not taken") }
        XCTAssertEqual(gone.does, .goTo(2))
        guard case .take(let answered) = menu.press(Key(.char("2"))) else { return XCTFail("not taken") }
        XCTAssertEqual(answered.does, .answer("a", 2))
        XCTAssertNil(menu.press(Key(.char("3"))), "a number is an answer's alone")
    }

    func testAPromptTheMenuCantShowWholeIsAnsweredInTheTab() throws {
        let asking = tab(2, "note ids", in: "needs", panes: [5])
        for its in [
            prompt("a", in: 5, "Which?", more: #""several":true,"more_in_pane":false"#),
            prompt("a", in: 5, "Which?", more: #""several":false,"more_in_pane":true"#),
            prompt("a", in: 5, "Run?\\n" + String(repeating: "x", count: 600)),
        ] {
            let parts = try parts([asking], prompts: [its])
            let tab = try XCTUnwrap(parts.tabs[2]), prompt = parts.prompt(of: tab)
            XCTAssertNotNil(prompt)
            XCTAssertEqual(OptionsMenu.first(of: tab, asking: prompt, keys: nil).map(\.does), [.goTo(2)])
            XCTAssertFalse(OptionsMenu(of: tab, asking: prompt).note.isEmpty)
        }
    }

    func testWhatIsOfferedOfATabHasItsKeyOrWhyNot() throws {
        let decoder = Core.decoder
        let offers = try decoder.decode(
            [Core.Offer].self,
            from: Data(
                """
                [{"action":"unflag","words":"Unflag","allowed":false,"why_not":"It isn't flagged.","asks":false,"choices":{}},
                 {"action":"flag","words":"Flag","allowed":true,"asks":false,"choices":{}},
                 {"action":"rename-tab","words":"Rename it","allowed":true,"asks":false,"choices":{}},
                 {"action":"open-diff","words":"Its diff (M-d)","allowed":true,"asks":false,"choices":{}}]
                """.utf8))
        let commands = try JSONDecoder().decode(
            [Command].self,
            from: Data(
                """
                [{"name":"toggle-pin","words":"Flag","menu":"tabs","written":"⌥F",
                  "key":{"code":{"Char":"f"},"mods":{"shift":false,"alt":true,"ctrl":false}},
                  "hidden":false,"detail":"","tags":[],"actions":["flag","unflag"],"own":false,"in_app":null},
                 {"name":"diff","words":"Open the diff","menu":"git","written":"⌥D",
                  "key":{"code":{"Char":"d"},"mods":{"shift":false,"alt":true,"ctrl":false}},
                  "hidden":false,"detail":"","tags":[],"actions":[],"own":false,"in_app":null}]
                """.utf8))
        let options = OptionsMenu.offered(offers, of: 2, actions: [], commands: commands, keys: nil)
        XCTAssertEqual(options.map(\.words), ["Flag", "Rename it", "Its diff", "Unflag"])
        XCTAssertEqual(options.map(\.key), ["⌥F", "", "⌥D", ""])
        XCTAssertEqual(options.map(\.whyNot), [nil, nil, nil, "It isn't flagged."])
        // Of a pane, only what its Claude is told is in the menu too.
        let ofPane = try decoder.decode(
            [Core.Offer].self,
            from: Data(
                """
                [{"action":"message","words":"Send Claude a message","allowed":true,"asks":false,"choices":{}},
                 {"action":"stop","words":"Stop","allowed":false,"why_not":"It isn't working.","asks":false,"choices":{}},
                 {"action":"end-pane","words":"Close it","allowed":true,"asks":true,"choices":{}}]
                """.utf8))
        let told = OptionsMenu.Option.offered(ofPane, on: .pane(5)).filter(OptionsMenu.isTold)
        XCTAssertEqual(told.map(\.words), ["Send Claude a message"])
        XCTAssertFalse(OptionsMenu.isTold(options[0]))
        var menu = OptionsMenu("2 note ids")
        menu.start([], choosing: 0)
        menu.add(options)
        XCTAssertEqual(menu.option(by: "⌥F"), options[0])
        XCTAssertNil(menu.option(by: ""))
    }
}
