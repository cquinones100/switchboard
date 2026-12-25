import XCTest

@testable import SwitchboardKit

/// The sidebar filtered to a repository, and with the reminders to come left out.
final class RepositoriesTests: XCTestCase {
    private static let web = "/home/sam/web", other = "/home/sam/other/web", notes = "/home/sam/notes"

    private func tab(
        _ id: Int, in group: String, at place: Int = 0, of key: String = web, due: Bool? = nil, session: String = "main"
    ) -> String {
        let reminder = due.map { #","reminder":{"at":1,"note":"","due":\#($0)}"# } ?? ""
        return """
            {"id":\(id),"number":\(id),"name":"tab \(id)","session":"\(session)","repository":"\(Repositories.name(of: key))",
             "repository_key":"\(key)","group":"\(group)","place":\(place),"claude":"idle","badge":"idle","says":"",
             "seen":true,"flagged":false,"panes":[\(id * 10)]\(reminder)}
            """
    }

    private func parts(_ tabs: [String], reminders: Bool = true) throws -> Core.Parts {
        let groups = ["needs", "working", "later", "idle"].map { #"{"key":"\#($0)","name":"\#($0)"}"# }
        var parts = Core.Parts()
        for part in [
            #"{"type":"tabs","groups":[\#(groups.joined(separator: ","))],"tabs":[\#(tabs.joined(separator: ","))]}"#,
            """
            {"type":"settings","settings":[{"name":"sidebar_reminders","category":"Sidebar","words":"","detail":"",
             "kind":"on_off","choices":[],"value":\(reminders),"scope":"everywhere"}]}
            """,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        return parts
    }

    /// Two of web's, then the others': one idle, one working, one whose
    /// reminder is due and one whose reminder is to come.
    private func usual(reminders: Bool = true) throws -> Core.Parts {
        try parts(
            [
                tab(1, in: "working"), tab(2, in: "needs"), tab(3, in: "idle", of: Self.other),
                tab(4, in: "working", at: 1, of: Self.notes), tab(5, in: "needs", at: 1, of: Self.notes, due: true),
                tab(6, in: "later", of: Self.notes, due: false), tab(7, in: "later", at: 1, due: false),
            ], reminders: reminders)
    }

    private func sidebar(_ parts: Core.Parts, filteredTo key: String? = web) -> Sidebar {
        var sidebar = Sidebar()
        sidebar.hold(parts, front: 1)
        if let key { sidebar.filter(to: key) }
        return sidebar
    }

    private func listed(_ sidebar: Sidebar) -> [String: [Core.TabId]] {
        Dictionary(uniqueKeysWithValues: sidebar.sections.map { ($0.id, $0.tabs.map(\.id)) })
    }

    func testTheOtherRepositoriesTabsAreInGroupsOfTheirOwn() throws {
        var sidebar = sidebar(try usual())
        XCTAssertEqual(
            sidebar.sections.map(\.id), ["needs", "working", "later", "reminders-elsewhere", "other-repos"])
        XCTAssertEqual(
            listed(sidebar),
            ["needs": [2], "working": [1], "later": [7], "reminders-elsewhere": [5], "other-repos": [4, 6, 3]])
        XCTAssertEqual(sidebar.sections.last?.repositories, ["notes", "other/web"])
        XCTAssertEqual(sidebar.sections.map(\.namesRepository), [false, false, false, true, false])
        XCTAssertEqual(sidebar.repositoryName, "sam/web")
        XCTAssertEqual(sidebar.share, Sidebar.Share(its: 3, all: 7))
        XCTAssertEqual(sidebar.rows.suffix(2), [.tab(5), .group("other-repos")], "folded")

        sidebar.filter(to: nil)
        XCTAssertEqual(listed(sidebar), ["needs": [2, 5], "working": [1, 4], "later": [6, 7], "idle": [3]])
        XCTAssertNil(sidebar.repository)
    }

    func testOtherReposUnfoldsByItsKeysAndForATabGoneTo() throws {
        var sidebar = sidebar(try usual())
        sidebar.takeKeys()
        _ = sidebar.press(Key(.char("G")))
        XCTAssertEqual(sidebar.chosen, .group("other-repos"))
        XCTAssertEqual(sidebar.press(Key(.named("Enter"))), .bring(4, nil))
        XCTAssertEqual(sidebar.rows.suffix(3), [.tab(4), .tab(6), .tab(3)])
        XCTAssertEqual(sidebar.folded, [], "the filter's own")
        _ = sidebar.press(Key(.char("z")))
        XCTAssertEqual(sidebar.chosen, .group("other-repos"))
        sidebar.leave()

        sidebar.reveal(2)
        XCTAssertEqual(sidebar.rows.last, .group("other-repos"))
        sidebar.reveal(3)
        XCTAssertEqual(sidebar.rows.last, .tab(3))
        sidebar.filter(to: Self.notes)
        XCTAssertEqual(sidebar.sections.last?.isFolded, true, "folded for another")

        sidebar.find()
        for key in "tab 3".map({ Key(.char($0.unicodeScalars.first!)) }) { _ = sidebar.press(key) }
        XCTAssertEqual(sidebar.rows, [.tab(3)], "found under it")
    }

    func testEachSessionHasItsOwnWhichIsKept() throws {
        let both = try parts([
            tab(1, in: "idle"), tab(2, in: "idle", at: 1, of: Self.notes), tab(3, in: "idle", at: 2, session: "b"),
            tab(4, in: "idle", at: 3, of: Self.notes, session: "b"),
        ])
        var sidebar = sidebar(both)
        sidebar.hold(both, front: 3)
        XCTAssertNil(sidebar.repository)
        XCTAssertEqual(listed(sidebar), ["idle": [3, 4]])
        sidebar.hold(both, front: 1)
        sidebar.reveal(4)
        XCTAssertEqual(sidebar.sections.last?.isFolded, true, "a tab of another session is under its own")
        sidebar.fold("other-repos")

        let kept = try JSONDecoder().decode(
            [String: RepositoryFilter].self, from: try JSONEncoder().encode(sidebar.filters))
        var again = Sidebar(filters: kept)
        again.hold(both, front: 1)
        XCTAssertEqual(again.rows, [.group("idle"), .tab(1), .group("other-repos"), .tab(2)])

        // Kept with none of its tabs left.
        let gone = try parts([tab(2, in: "idle", of: Self.notes)])
        again.hold(gone, front: 2)
        XCTAssertEqual([again.repositoryName, again.sections.last?.id], ["web", "other-repos"])
        XCTAssertEqual(again.share, Sidebar.Share(its: 0, all: 1))
    }

    func testTheListOpensOnTheRepositoryBefore() throws {
        var sidebar = sidebar(try usual(), filteredTo: nil)
        var menu = sidebar.repositories(fronted: [1, 5])
        XCTAssertEqual(menu.shown.map(\.words), ["sam/web", "notes", "other/web", "Every repository"])
        XCTAssertEqual(menu.shown.map(\.detail), ["3 tabs", "3 tabs", "1 tab", "Now"])
        XCTAssertEqual(menu.chosen, 0)

        sidebar.filter(to: Self.other)
        XCTAssertEqual(listed(sidebar)["idle"], [3])
        XCTAssertEqual(listed(sidebar)["other-repos"]?.contains(1), true, "the other of its name")
        sidebar.filter(to: Self.notes)
        menu = sidebar.repositories(fronted: [1, 5])
        XCTAssertEqual(menu.shown.map(\.words), ["Every repository", "notes", "other/web", "sam/web"])
        XCTAssertEqual(menu.shown[1].detail, "3 tabs · now")
        guard case .take(let option) = menu.press(Key(.named("Enter"))) else { return XCTFail("nothing taken") }
        XCTAssertEqual(option.does, .repository(Self.other))
    }

    func testRemindersToComeAreLeftOutAndCountedAsTheSettingSays() throws {
        var sidebar = sidebar(try usual(reminders: false), filteredTo: nil)
        XCTAssertEqual(listed(sidebar), ["needs": [2, 5], "working": [1, 4], "idle": [3]])
        XCTAssertEqual(sidebar.leftOut, 2)
        sidebar.filter(to: Self.web)
        XCTAssertEqual(
            listed(sidebar), ["needs": [2], "working": [1], "reminders-elsewhere": [5], "other-repos": [4, 3]])
        let folded = sidebar.sections.last?.isFolded
        for tab in try usual(reminders: false).tabs.values where tab.reminder?.due == false { sidebar.reveal(tab.id) }
        XCTAssertEqual(sidebar.sections.last?.isFolded, folded, "gone to, though it isn't listed there")
        XCTAssertEqual(sidebar.leftOut, 2, "another repository's too")
        XCTAssertEqual(sidebar.share, Sidebar.Share(its: 2, all: 5))

        sidebar.hold(try usual(), front: 1)
        XCTAssertEqual(sidebar.leftOut, 0)
        XCTAssertEqual(listed(sidebar)["later"], [7])
    }

    func testAReminderComingDueIsListedWhileTheSidebarHasTheKeys() throws {
        let set = { (due: Bool?, group: String) in
            try self.parts([self.tab(1, in: "working"), self.tab(2, in: group, due: due)], reminders: false)
        }
        var sidebar = sidebar(try set(nil, "idle"), filteredTo: nil)
        sidebar.takeKeys()
        sidebar.hold(try set(false, "later"), front: 1)
        XCTAssertEqual(listed(sidebar), ["working": [1]])
        sidebar.hold(try set(true, "needs"), front: 1)
        XCTAssertEqual(listed(sidebar), ["needs": [2], "working": [1]])
    }

    func testTheTabsOfAnotherRepositoryHoldStillUntilTheirReminderIsDue() throws {
        let now = { (due: Bool?) in
            try self.parts([self.tab(1, in: "working"), self.tab(2, in: "idle", of: Self.notes, due: due)])
        }
        var sidebar = sidebar(try now(nil))
        sidebar.takeKeys()
        sidebar.hold(try now(true), front: 1)
        XCTAssertEqual(listed(sidebar), ["working": [1], "reminders-elsewhere": [2]])
        _ = sidebar.press(Key(.char("j")))
        XCTAssertEqual(sidebar.press(Key(.char("j"))), .bring(2, nil))
        sidebar.hold(try now(nil), front: 2)
        XCTAssertEqual(listed(sidebar), ["working": [1], "reminders-elsewhere": [2]], "seen under the lit row")
        XCTAssertEqual(sidebar.chosen, .tab(2))
        sidebar.leave()
        XCTAssertEqual(listed(sidebar), ["working": [1], "other-repos": [2]])
    }

    func testMissionControlsTabsAreGroupedByTheFilter() throws {
        var control = MissionControl()
        control.hold(try usual(reminders: false))
        control.filter(to: Self.web)
        XCTAssertEqual(
            control.sections(of: MissionControl.tabs).map(\.title),
            ["needs", "working", "later", "Reminders elsewhere", "Other repos"])
        XCTAssertEqual(control.line(of: MissionControl.tabs), "7 open · 2 need you")
        control.filter(to: nil)
        XCTAssertEqual(control.sections(of: MissionControl.tabs).map(\.title), ["needs", "working", "later", "idle"])
    }
}
