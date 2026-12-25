import XCTest

@testable import SwitchboardKit

/// The Work map's nodes, their links and its keys, from a `work-map` view as
/// the server sends it.
final class WorkMapTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_000)

    private func item(
        _ id: String, tab: Int? = nil, repository: String = "/web", tree: Bool = true, branch: String,
        worktree: String? = nil, counts: String = "null", pr: String = "null", ticket: String? = nil,
        merged: Bool = false
    ) -> String {
        """
        {"id":"\(id)","title":"\(branch)","detail":"","state":"idle","search_text":"","tab":\(tab.map { "\($0)" } ?? "null"),
         "mapped":{"repository":"\(repository)","worktree":\(tree ? #""\#(worktree ?? id)""# : "null"),
          "branch":"\(branch)","place":"~/code/\(branch)","counts":\(counts),"pr":\(pr),
          "ticket":\(ticket.map { #""\#($0)""# } ?? "null"),"prompt":"Do \(branch).","used_at":1789999820000,"merged":\(merged)},
         "offers":[{"action":"go-to-tab","words":"Go to it","allowed":true,"asks":false,"choices":{}},
          {"action":"act-on-item","words":"Not now","allowed":false,"asks":false,"choices":{}},
          {"action":"act-on-item","words":"Its diff","allowed":true,"asks":false,"choices":{}},
          {"action":"act-on-item","words":"lazygit","allowed":true,"asks":false,"choices":{}}]}
        """
    }

    private func tab(_ id: Int, _ number: Int, _ name: String, _ group: String) -> String {
        """
        {"id":\(id),"number":\(number),"name":"\(name)","session":"main","group":"\(group)","place":\(number),
         "claude":"working","badge":"working","says":"","seen":true,"flagged":false,"panes":[],
         "since":\(1_790_000_000_000 - 180_000)}
        """
    }

    /// Two repositories and a tab in none: a worktree with a PR and two tabs,
    /// one with a tab alone, one with neither, and one that has merged.
    private func control(
        secondPr: String = #"{"number":12,"words":"1 check failing","state":"failed"}"#
    ) throws -> MissionControl {
        let web = [
            item(
                "/web/login", tab: 1, branch: "login", counts: #"{"ahead":3,"to_push":1}"#,
                pr: #"{"number":12,"words":"1 check failing","state":"failed"}"#, ticket: "ABC-12"),
            item("/web/notes", tab: 3, branch: "notes", counts: #"{"ahead":2,"to_push":0}"#),
            item("tab:2", tab: 2, branch: "login", worktree: "/web/login", pr: secondPr),
            item("/web/later", branch: "later", ticket: "ABC-9"),
            item("/web/old", branch: "old", merged: true),
        ]
        let api = [item("/api/main", repository: "/api", branch: "main")]
        let other = [item("tab:4", tab: 4, repository: "other", tree: false, branch: "tmp")]
        let group = { (title: String, items: [String]) in
            #"{"title":"\#(title)","is_folded":false,"items":[\#(items.joined(separator: ","))]}"#
        }
        let views = """
            {"type":"views","views":[{"id":"work-map","heading":"Work","title":"Map",
             "line":"2 repositories · 4 worktrees · 4 tabs","needs_you":0,"state":"idle",
             "groups":[\([group("web", web), group("api", api), group("Other tabs", other)].joined(separator: ","))],
             "offers":[],"standing":{"type":"loaded"},
             "holds":{"type":"work_map","repositories":[
              {"key":"/web","name":"web","place":"~/code/web","lands":"Switchboard's queue"},
              {"key":"/api","name":"api","place":"~/code/api","lands":null},
              {"key":"other","name":"Other tabs","place":null,"lands":null}]}}]}
            """
        let tabs = """
            {"type":"tabs","groups":[{"key":"needs","name":"Needs you"},{"key":"working","name":"Working"}],
             "tabs":[\([tab(1, 1, "sign in", "needs"), tab(2, 2, "review", "working"), tab(3, 7, "notes", "working"),
                tab(4, 9, "scratch", "idle")].joined(separator: ","))]}
            """
        var parts = Core.Parts()
        parts.listed = ["work-map"]
        for holds in [views, tabs] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(holds.utf8)))
        }
        var control = MissionControl()
        control.clock = now
        control.hold(parts)
        control.show(MissionControl.workMap)
        return control
    }

    private func map(_ control: MissionControl) -> WorkMap { control.map(of: control.listing(of: MissionControl.workMap)) }

    private func press(_ keys: String, in control: inout MissionControl) {
        for key in keys.unicodeScalars { _ = control.press(Key(.char(key))) }
    }

    func testEachRepositoryLeadsToItsBranchesTheirPrsAndTheirTabs() throws {
        let map = map(try control())
        let titles = { (column: WorkMap.Column) in map.nodes.filter { $0.column == column }.map(\.title) }
        XCTAssertEqual(titles(.repository), ["web", "api", "Other tabs"])
        XCTAssertEqual(titles(.branch), ["login", "notes", "later", "main"])
        XCTAssertEqual(titles(.pr), ["PR 12"])
        XCTAssertEqual(titles(.tab), ["1 sign in", "2 review", "7 notes", "9 scratch"])
        let named = Dictionary(uniqueKeysWithValues: map.nodes.map { ($0.id, $0.title) })
        let links = Set(map.links.map { "\(named[$0.from]!) > \(named[$0.to]!)" })
        XCTAssertEqual(
            links,
            [
                "web > login", "login > PR 12", "PR 12 > 1 sign in", "PR 12 > 2 review", "web > notes",
                "notes > 7 notes", "web > later", "api > main", "Other tabs > 9 scratch",
            ])
    }

    func testNodesSayWhereTheyStandAndOverlapNone() throws {
        let map = map(try control())
        let under = Dictionary(map.nodes.map { ($0.title, $0.under) }) { first, _ in first }
        XCTAssertEqual(under["web"], "3 worktrees")
        XCTAssertEqual(under["Other tabs"], "1 tab")
        XCTAssertEqual(under["login"], "1 commit to push")
        XCTAssertEqual(under["notes"], "2 commits ahead")
        XCTAssertEqual(under["later"], "ABC-9")
        XCTAssertEqual(under["main"], "Used 3 minutes ago")
        XCTAssertEqual(under["1 sign in"], "Needs you")
        let tones = Dictionary(map.nodes.map { ($0.title, $0.tone) }) { first, _ in first }
        XCTAssertEqual(tones["PR 12"], .failed)
        XCTAssertEqual(tones["2 review"], .working)
        for (at, node) in map.nodes.enumerated() {
            XCTAssertFalse(map.nodes.dropFirst(at + 1).contains { $0.frame.intersects(node.frame) }, node.title)
        }
        XCTAssertTrue(map.nodes.allSatisfy { CGRect(origin: .zero, size: map.size).contains($0.frame) })
    }

    func testTabsInOneWorktreeAreEachLinkedToTheirOwnPr() throws {
        let leadsTo = { (secondPr: String) in
            let map = self.map(try self.control(secondPr: secondPr))
            let review = try XCTUnwrap(map.nodes.first { $0.title == "2 review" })
            let signIn = try XCTUnwrap(map.nodes.first { $0.title == "1 sign in" })
            XCTAssertEqual(map.parent(of: signIn)?.title, "PR 12")
            for column in [WorkMap.Column.branch, .pr, .tab] {
                let its = map.nodes.filter { $0.column == column }
                for (one, next) in zip(its, its.dropFirst()) { XCTAssertLessThan(one.frame.maxY, next.frame.minY) }
            }
            return map.parent(of: review)?.title
        }
        XCTAssertEqual(try leadsTo(#"{"number":13,"words":"Open","state":"passed"}"#), "PR 13")
        XCTAssertEqual(try leadsTo("null"), "login")
    }

    func testKeysGoAlongTheLinksAndDownAColumn() throws {
        var control = try control()
        XCTAssertEqual(control.chosenNode?.title, "1 sign in")
        press("j", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "2 review")
        press("h", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "PR 12")
        press("l", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "2 review", "back to the tab it came from")
        press("hhj", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "notes")
        press("hh", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "web")
        press("j", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "api")
        press("G", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "Other tabs")
        press("l", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "9 scratch")
        press("g", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "1 sign in")
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)
        XCTAssertEqual(control.press(Key(.char("m"))), .viewMenu)
        XCTAssertEqual(control.viewing.item, "/web/login")
    }

    func testTabGoesByRepository() throws {
        var control = try control()
        _ = control.press(Key(.named("Tab")))
        XCTAssertEqual(control.chosenNode?.title, "api")
        _ = control.press(Key(.char("w"), Mods(ctrl: true)))
        press("j", in: &control)
        XCTAssertEqual(control.chosenNode?.title, "Other tabs")
    }

    func testMergedWorktreesShowOnceAskedForOrFiltered() throws {
        var control = try control()
        let web = try XCTUnwrap(control.listing(of: MissionControl.workMap).sections[0].rows[0].work?.repository)
        XCTAssertEqual(control.mergedWords(of: web), "Show its 1 merged worktree")
        control.toggleMerged(of: web.key)
        XCTAssertTrue(map(control).nodes.contains { $0.title == "old" })
        XCTAssertEqual(control.mergedWords(of: web), "Hide its 1 merged worktree")
        control.choose("/web/old", in: MissionControl.workMap)
        control.toggleMerged(of: web.key)
        XCTAssertFalse(map(control).nodes.contains { $0.title == "old" })
        XCTAssertEqual(control.chosenNode?.title, "web")
        press("/old", in: &control)
        XCTAssertEqual(map(control).nodes.map(\.title), ["web", "old"])
        XCTAssertEqual(control.chosenNode?.title, "old")
        let row = try XCTUnwrap(control.chosen(in: MissionControl.workMap))
        XCTAssertNil(try XCTUnwrap(control.facts(of: row)).foot, "none of them is hidden")
        _ = control.press(Key(.named("Enter")))
        _ = control.press(Key(.named("Esc")))
        press("/web", in: &control)
        XCTAssertTrue(map(control).nodes.contains { $0.title == "old" }, "found by its repository's name")
    }

    func testTheChosenNodeStaysInAWindowThatNarrows() throws {
        var control = try control()
        control.mapWindow(is: CGSize(width: 790, height: 400))
        press("/nothing like it", in: &control)
        XCTAssertNil(control.chosenNode)
        _ = control.press(Key(.named("Enter")))
        _ = control.press(Key(.named("Esc")))
        control.mapWindow(is: CGSize(width: 490, height: 400))
        XCTAssertTrue(control.camera.shown.contains(try XCTUnwrap(control.chosenNode).frame))
    }

    func testBesideIsWhatTheChosenNodeIs() throws {
        var control = try control()
        control.choose("/web/notes", in: MissionControl.workMap)
        let row = try XCTUnwrap(control.chosen(in: MissionControl.workMap))
        let facts = try XCTUnwrap(control.facts(of: row))
        XCTAssertEqual([facts.title, facts.about, facts.state], ["notes", "Tab 7 · web", "Working, 3 minutes"])
        XCTAssertEqual(facts.prompt, "Do notes.")
        XCTAssertEqual(facts.parts.map(\.title), ["Branch", "Pull Request", "Ticket"])
        XCTAssertEqual(
            facts.parts[0].lines.map { "\($0.name): \($0.words)" },
            ["Name: notes", "Ahead: 2 commits", "To push: Nothing", "Used: 3 minutes ago", "Folder: ~/code/notes"])
        XCTAssertTrue(facts.parts[1].lines.isEmpty)
        XCTAssertEqual(facts.offers.map(\.words), ["Go to it", "Its diff"])
        XCTAssertEqual(facts.foot, "1 merged worktree of web is hidden.")
        XCTAssertNotNil(control.reading, "read beside the map")
    }

    func testABranchWithNothingToCompareWithIsNotSaidToBeUnpushed() throws {
        let toPush = { (counts: String) in
            let views = """
                {"type":"views","views":[{"id":"work-map","heading":"Work","title":"Map","line":"","needs_you":0,
                 "state":"idle","groups":[{"title":"web","is_folded":false,"items":[\(self.item("/web/a", repository: "/web", branch: "a", counts: counts))]}],
                 "offers":[],"standing":{"type":"loaded"},
                 "holds":{"type":"work_map","repositories":[{"key":"/web","name":"web","place":"~/web","lands":null}]}}]}
                """
            var parts = Core.Parts()
            parts.listed = ["work-map"]
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
            var control = MissionControl()
            control.hold(parts)
            control.show(MissionControl.workMap)
            let row = try XCTUnwrap(control.chosen(in: MissionControl.workMap))
            return control.facts(of: row)?.parts[0].lines.first { $0.name == "To push" }?.words
        }
        XCTAssertEqual(try toPush(#"{"ahead":2,"to_push":null}"#), "No upstream")
        XCTAssertEqual(try toPush(#"{"ahead":null,"to_push":null}"#), "Not known")
    }

    func testAmongSeveralViewsItIsAListOfItsWork() throws {
        var control = try control()
        control.showSeveral(MissionControl.Several(views: ["work-map", "tabs"], layout: .side))
        XCTAssertFalse(control.showsMap)
        let rows = control.sections(of: MissionControl.workMap).flatMap(\.rows)
        XCTAssertEqual(rows.map(\.title), ["sign in", "notes", "review", "later", "main", "scratch"])
    }

    func testTheCameraZoomsAboutAPointFitsAndStaysOnTheMap() {
        var camera = MapCamera()
        camera.holds(CGSize(width: 700, height: 2000))
        camera.sized(CGSize(width: 700, height: 500))
        camera.pan(CGSize(width: 0, height: 100))
        XCTAssertEqual(camera.offset, .zero, "nothing above the top")
        camera.pan(CGSize(width: 0, height: -300))
        let point = CGPoint(x: 0, y: 200)
        let before = camera.shown.minY + point.y / camera.zoom
        camera.zoom(to: 2, at: point)
        XCTAssertEqual(camera.shown.minY + point.y / camera.zoom, before, accuracy: 0.01)
        camera.zoom(to: 9, at: point)
        XCTAssertEqual(camera.percent, 200)
        camera.fit()
        XCTAssertEqual(camera.percent, 25)
        XCTAssertEqual(camera.shown.origin, .zero)
        camera.zoom(to: 1, at: .zero)
        camera.show(CGRect(x: 100, y: 1500, width: 150, height: 44))
        XCTAssertTrue(camera.shown.contains(CGRect(x: 100, y: 1500, width: 150, height: 44)))
        let there = camera.offset
        camera.show(CGRect(x: 100, y: 1450, width: 150, height: 44))
        XCTAssertEqual(camera.offset, there, "it stays while the node is in the window")
    }

    func testTheChosenNodeIsBroughtIntoView() throws {
        var control = try control()
        control.mapWindow(is: CGSize(width: 700, height: 200))
        press("G", in: &control)
        let node = try XCTUnwrap(control.chosenNode)
        XCTAssertEqual(node.title, "9 scratch")
        XCTAssertTrue(control.camera.shown.contains(node.frame))
        press("/scratch", in: &control)
        XCTAssertTrue(control.camera.shown.contains(try XCTUnwrap(control.chosenNode).frame), "the filtered map")
        control.hold(control.parts)
        _ = control.press(Key(.named("Enter")))
        _ = control.press(Key(.named("Esc")))
        XCTAssertEqual(control.chosenNode?.title, "9 scratch")
        XCTAssertTrue(control.camera.shown.contains(node.frame), "the whole map again")
        control.panMap(CGSize(width: 0, height: 5000))
        XCTAssertFalse(control.camera.shown.contains(node.frame))
        control.hold(control.parts)
        XCTAssertFalse(control.camera.shown.contains(node.frame), "left where it was panned to")
        control.zoomMap(.larger)
        XCTAssertFalse(control.camera.shown.contains(node.frame), "nor does zooming go back to it")
        control.show(MissionControl.workMap)
        XCTAssertFalse(control.camera.shown.contains(node.frame), "nor its menu, over the view in front")
        control.fitMap()
        XCTAssertTrue(control.camera.shown.contains(node.frame))
    }
}
