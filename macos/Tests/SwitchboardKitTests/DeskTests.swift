import XCTest

@testable import SwitchboardKit

final class DeskTests: XCTestCase {
    private let room = CGRect(x: 0, y: 0, width: 1010, height: 610)

    private func tab(_ id: Int, _ panes: [Int]) throws -> Core.Tab {
        let json = """
            {"id":\(id),"number":\(id),"name":"tab \(id)","session":"main","group":"idle","place":0,
            "claude":"idle","badge":"idle","says":"","seen":true,"flagged":false,"panes":\(panes)}
            """
        return try Core.decoder.decode(Core.Tab.self, from: Data(json.utf8))
    }

    private func panes(_ of: [Int: [Int]], claude: Set<Int> = []) throws -> [Int: Core.Pane] {
        var panes: [Int: Core.Pane] = [:]
        for (tab, ids) in of {
            for id in ids {
                let json = """
                    {"id":\(id),"tab":\(tab),"program":"sh","runs_claude":\(claude.contains(id)),
                    "shown":[],"commands":[],"can_stop":false,"asks_unread":false}
                    """
                panes[id] = try Core.decoder.decode(Core.Pane.self, from: Data(json.utf8))
            }
        }
        return panes
    }

    private func desk(_ of: [Int: [Int]], claude: Set<Int> = []) throws -> Desk {
        var desk = Desk()
        desk.hold(try of.keys.sorted().map { try tab($0, of[$0]!) }, try panes(of, claude: claude))
        return desk
    }

    func testPanesAreSplitResizedAndTakenOff() {
        var its = Arrangement()
        its.focus(1)
        its.show(2, .beside(1, .right))
        its.show(3, .beside(2, .down))
        XCTAssertEqual(its.panes, [1, 2, 3])
        XCTAssertEqual(its.focused, 1)
        var places = its.places(in: room)
        XCTAssertEqual(places.panes[1], CGRect(x: 0, y: 0, width: 500, height: 610))
        XCTAssertEqual(places.panes[2], CGRect(x: 510, y: 0, width: 500, height: 300))
        XCTAssertEqual(places.panes[3], CGRect(x: 510, y: 310, width: 500, height: 300))
        its.move(places.dividers[0], by: 100)
        places = its.places(in: room)
        XCTAssertEqual(places.panes[1]?.width, 600)
        XCTAssertEqual(places.panes[3]?.width, 400)
        // The last pane's edge is the one before it.
        its.focus(3)
        its.resize(.up, by: 60, in: room)
        XCTAssertEqual(its.places(in: room).panes[3]?.height, 360)
        its.move(its.places(in: room).dividers[0], by: 10_000)
        XCTAssertEqual(its.places(in: room).panes[2]?.width ?? 0, 90, accuracy: 1)

        its.takeOff(3)
        XCTAssertEqual(its.panes, [1, 2])
        XCTAssertEqual(its.focused, 1)
        its.takeOff(2)
        its.takeOff(1)
        XCTAssertEqual(its.panes, [1], "the only one stays")
    }

    func testAPaneOpenedBesideAnotherTakesTheShareItIsGiven() {
        var its = Arrangement()
        its.focus(1)
        its.show(2, .beside(1, .right, share: 0.75))
        XCTAssertEqual(its.places(in: room).panes[2]?.width, 750)
        its.show(3, .beside(2, .right, share: 0.2))
        XCTAssertEqual(its.places(in: room).panes[1]?.width ?? 0, 247.5, accuracy: 1)
        XCTAssertEqual(its.places(in: room).panes[3]?.width ?? 0, 148.5, accuracy: 1)
    }

    func testTheKeysGoToThePaneOnASide() {
        var its = Arrangement()
        its.focus(1)
        its.show(2, .beside(1, .right))
        its.show(3, .beside(2, .down))
        XCTAssertEqual(its.neighbor(.down, in: room), nil)
        its.focus(3)
        XCTAssertEqual(its.neighbor(.up, in: room), 2)
        XCTAssertEqual(its.neighbor(.left, in: room), 1)
        its.focusLast()
        XCTAssertEqual(its.focused, 1)
        its.zoom()
        XCTAssertEqual(its.shown, [1])
        XCTAssertEqual(its.places(in: room).panes, [1: room])
        its.focusNext()
        XCTAssertEqual(its.shown, [1, 2, 3])
    }

    /// 1 at the left, 2 over 3 at the right.
    func testTheKeysComeRoundPastAnEdgeAndOutOfAZoomedPane() {
        var its = Arrangement()
        its.focus(1)
        its.show(2, .beside(1, .right))
        its.show(3, .beside(2, .down))
        XCTAssertEqual(its.wrapped(.left, in: room), 2)
        XCTAssertNil(its.wrapped(.right, in: room), "at that end itself")
        XCTAssertNil(its.wrapped(.up, in: room))
        its.zoom()
        XCTAssertNotNil(its.neighbor(.right, in: room))
        its.focus(3)
        XCTAssertEqual(its.wrapped(.down, in: room), 2, "never one beside it")
        XCTAssertEqual(its.wrapped(.right, in: room), 1)
        its.enterFromLeft(in: room)
        XCTAssertEqual(its.focused, 1)
    }

    func testAPaneLeftAloneIsZoomedNoMore() {
        var its = Arrangement()
        its.focus(1)
        its.show(2, .beside(1, .right))
        its.zoom()
        XCTAssertEqual(its.shown, [1])
        its.hold(to: { $0 == 1 }, first: 1)
        XCTAssertFalse(its.isZoomed)
    }

    func testAToolInAPanesPlaceGivesItBack() {
        var its = Arrangement()
        its.focus(1)
        its.show(9, .instead(1))
        XCTAssertEqual(its.panes, [9])
        XCTAssertEqual(its.focused, 9)
        its.putBeside(true)
        XCTAssertEqual(its.panes, [1, 9])
        its.putBeside(false)
        XCTAssertEqual(its.panes, [9])
        its.hold(to: { $0 == 1 }, first: 1)
        XCTAssertEqual(its.panes, [1])
        XCTAssertEqual(its.focused, 1)
        // One that opened beside it has the room alone when asked to.
        its.show(9, .beside(1, .right, standsIn: true))
        XCTAssertEqual(its.panes, [1, 9])
        its.focus(9)
        its.putBeside(false)
        XCTAssertEqual(its.panes, [9])
        its.hold(to: { $0 == 1 }, first: 1)
        // Going to the pane it stands in for ends the standing in.
        its.show(9, .instead(1))
        its.focus(1)
        XCTAssertEqual(its.panes, [1])
    }

    func testAPaneOpenedElsewhereIsListedNotShown() throws {
        var its = try desk([1: [1], 2: [5, 6]], claude: [6])
        XCTAssertEqual(its.on, On(tab: 1, pane: 1))
        its.hold([try tab(1, [1, 2]), try tab(2, [5, 6])], try panes([1: [1, 2], 2: [5, 6]], claude: [6]))
        XCTAssertEqual(its.arrangement?.panes, [1])
        its.go(to: 1, 2)
        XCTAssertEqual(its.arrangement?.panes, [1, 2])
        its.go(to: 2)
        XCTAssertEqual(its.on, On(tab: 2, pane: 6), "its Claude's pane first")
    }

    func testWhatIsToldBeforeItIsListedIsAwaited() throws {
        var its = try desk([1: [1]])
        its.show(2, of: 1, .beside(1, .right))
        its.go(to: 1, 2)
        XCTAssertEqual(its.arrangement?.panes, [1, 2])
        XCTAssertEqual(its.on?.pane, 2, "what is typed at once is for it")
        its.go(to: 7, 8)
        XCTAssertEqual(its.front, 1)
        // One whose program ended at once never is.
        its.show(9, of: 1, .beside(1, .down))
        its.hold([try tab(1, [1, 2])], try panes([1: [1, 2]]), at: .now + Desk.patience + 1)
        XCTAssertEqual(its.arrangement?.panes, [1, 2])
        its.go(to: 7, 8)
        its.hold([try tab(1, [1, 2]), try tab(7, [8])], try panes([1: [1, 2], 7: [8]]))
        XCTAssertEqual(its.on, On(tab: 7, pane: 8))
        // Closed, the one before is back in front, as it was arranged.
        its.hold([try tab(1, [1, 2])], try panes([1: [1, 2]]))
        XCTAssertEqual(its.on, On(tab: 1, pane: 2))
        XCTAssertEqual(its.arrangement?.panes, [1, 2])
    }

    func testAViewOpensBesideATabsPaneBeforeTheTabIsListed() throws {
        for isGoneTo in [false, true] {
            var its = try desk([1: [1]])
            if isGoneTo { its.go(to: 7) }
            its.show(9, of: 7, .beside(8, .right, share: 0.4, standsIn: true))
            if isGoneTo { its.go(to: 7, 8) }
            its.hold([try tab(1, [1])], try panes([1: [1]]))
            its.hold([try tab(1, [1]), try tab(7, [8, 9])], try panes([1: [1], 7: [8, 9]]))
            its.go(to: 7)
            XCTAssertEqual(its.arrangement?.panes, [8, 9])
            XCTAssertEqual(its.on, On(tab: 7, pane: 8))
        }
    }

    func testAnArrangementIsKeptForTheNextRun() throws {
        var its = try desk([1: [1, 2], 2: [5]])
        its.go(to: 1, 2)
        its.go(to: 2)
        let kept = try JSONDecoder().decode(Desk.Kept.self, from: try JSONEncoder().encode(its.kept))
        XCTAssertEqual(kept, its.kept)
        var next = Desk(kept)
        next.hold([try tab(1, [2]), try tab(2, [5])], try panes([1: [2], 2: [5]]))
        XCTAssertEqual(next.front, 2)
        next.go(to: 1)
        XCTAssertEqual(next.arrangement?.panes, [2], "the pane closed since is gone")
    }

    func testTheListOfTabsGoesByItsKeys() throws {
        let tabs = [try tab(1, [1]), try tab(2, [5, 6])]
        var list = TabList()
        list.hold(tabs, front: 2)
        XCTAssertEqual(list.rows, [.tab(1), .tab(2), .pane(5, of: 2), .pane(6, of: 2)])
        XCTAssertEqual(list.press(Key(.char("j"))), .notIts)
        list.takeKeys(at: 2)
        XCTAssertEqual(list.press(Key(.char("j"))), .moved)
        XCTAssertEqual(list.on, On(tab: 2, pane: 5))
        XCTAssertEqual(list.press(Key(.char("x"))), .takeOff(5))
        XCTAssertEqual(list.press(Key(.named("Enter"))), .go(2, 5))
        list.hold(tabs, front: 1)
        XCTAssertEqual(list.chosen, .tab(2), "the nearest row left")
        XCTAssertEqual(list.press(Key(.char("k"))), .moved)
        XCTAssertEqual(list.press(Key(.named("Enter"))), .go(1, nil))
        XCTAssertEqual(list.press(Key(.named("Esc"))), .leave)
    }
}
