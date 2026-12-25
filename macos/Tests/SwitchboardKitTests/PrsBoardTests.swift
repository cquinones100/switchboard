import XCTest

@testable import SwitchboardKit

/// The PRs view's board and the page beside it, from a `prs` view as the
/// server sends it.
final class PrsBoardTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_000)

    private func pr(_ number: Int, _ title: String, checks: String = #"{"passed":1,"failed":0,"running":0}"#) -> String {
        """
        {"id":"acme/web#\(number)","title":"\(title)","url":"https://github.com/acme/web/pull/\(number)","line":"",
         "state":"open","in_merge_queue":false,"checks":\(checks),"read":{"at":1790000000000,"reading":false}}
        """
    }

    private func item(_ number: Int, _ column: String, more: String = "", daysAgo: Int? = nil, asked: String = "[]", approved: String = "[]") -> String {
        let time = daysAgo.map { ",\"time\":\(1_790_000_000_000 - $0 * 86_400_000)" } ?? ""
        return """
            {"id":"pr-\(number)","title":"#\(number) A change","detail":"web","state":"idle","search_text":"","offers":[],
             "pr":"acme/web#\(number)"\(time),"board":{"column":"\(column)","asked":\(asked),"approved_by":\(approved)\(more)}}
            """
    }

    private func control() throws -> MissionControl {
        let groups = [
            ("Draft", [item(1, "draft"), item(9, "draft", asked: #"["kim"]"#)]),
            ("In review", [item(2, "in_review", asked: #"["ben"]"#), item(3, "in_review")]),
            ("Approved", [item(4, "approved", approved: #"["ana","sam"]"#)]),
            ("Landing", [item(5, "landing", more: #","landing":"train 1a2b""#), item(6, "landing", more: #","landing":"GitHub's, 3rd""#)]),
            (
                "Merged",
                [
                    item(7, "merged", more: #","merged_by":{"name":"alex","you":true}"#, daysAgo: 0),
                    item(8, "merged", more: #","merged_by":{"name":"ana","you":false}"#, daysAgo: 1),
                ]
            ),
        ].map { #"{"title":"\#($0.0)","is_folded":false,"items":[\#($0.1.joined(separator: ","))]}"# }
        let tabs = [(3, "needs", 3), (12, "working", 5), (5, "working", 5)].map { number, group, pr in
            """
            {"id":\(number),"number":\(number),"name":"t","session":"main","group":"\(group)","place":0,"claude":"idle",
             "badge":"idle","says":"","seen":true,"flagged":false,"panes":[],"pr":"acme/web#\(pr)"}
            """
        }
        let prs = [
            pr(1, "Undo", checks: #"{"passed":0,"failed":0,"running":0}"#), pr(2, "Keep every waiter"),
            pr(3, "Sidebar header", checks: #"{"passed":0,"failed":1,"running":0}"#), pr(4, "Show changes"), pr(5, "Calendar"),
            pr(6, "Billing"), pr(7, "Alerts"), pr(8, "Notes"),
        ]
        var parts = Core.Parts()
        parts.listed = ["prs"]
        for part in [
            #"{"type":"tabs","groups":[{"key":"needs","name":"Needs you"},{"key":"working","name":"Working"}],"tabs":[\#(tabs.joined(separator: ","))]}"#,
            #"{"type":"prs","prs":[\#(prs.joined(separator: ","))]}"#,
            #"{"type":"views","views":[{"id":"prs","heading":"Code","title":"PRs","line":"6 open","needs_you":2,"state":"needs_you","groups":[\#(groups.joined(separator: ","))],"offers":[],"standing":{"type":"loaded"},"read_at":1}]}"#,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        var control = MissionControl()
        control.clock = now
        control.calendar = Calendar(identifier: .gregorian)
        control.hold(parts)
        control.show("prs")
        return control
    }

    private func board(_ control: MissionControl) throws -> PrsBoard {
        try XCTUnwrap(control.prsBoard(of: "prs", control.listing(of: "prs")))
    }

    private func press(_ keys: String, in control: inout MissionControl) {
        for key in KeyMap.keys(typing: keys) { _ = control.press(key) }
    }

    func testEachPrIsACardInItsColumn() throws {
        let board = try board(control())
        XCTAssertEqual(board.columns.map(\.place.title), ["Draft", "In Review", "Changes Asked", "Approved", "Landing"])
        XCTAssertEqual(board.columns.map(\.cards.count), [2, 2, 0, 1, 2], "an empty column is there too")
        let cards = board.columns.flatMap(\.cards)
        XCTAssertEqual(cards[0].name, "PR 1")
        XCTAssertEqual(cards[0].title, "Undo")
        XCTAssertEqual(cards.prefix(4).map(\.checks), [nil, nil, .passed, .failed])
        XCTAssertEqual(cards.map(\.about), ["web", "web", "web", "web", "web", "Train 1a2b · M-5", "GitHub's, 3rd"])
        XCTAssertEqual(cards.map(\.foot), ["No tab", "kim to review", "ben to review", "M-3 Needs you", "By ana, sam", nil, nil])
        XCTAssertEqual(cards[3].footState, .needsYou)
        XCTAssertEqual(board.merged.map(\.about), ["Today, by you", "1 day ago, by ana"])
    }

    func testItsColumnsAndTheMergedRowAreGoneAlongSideways() throws {
        var control = try control()
        var seen: [String?] = []
        for key in ["l", "j", "l", "l", "l", "l", "l", "h", "h"] {
            press(key, in: &control)
            seen.append(control.chosen(in: "prs")?.id)
        }
        XCTAssertEqual(seen, ["pr-2", "pr-3", "pr-4", "pr-5", "pr-7", "pr-8", "pr-8", "pr-7", "pr-5"])
        XCTAssertFalse(control.canSkipSections)
    }

    func testAFilterFindsWhatACardSays() throws {
        var control = try control()
        press("/pr 5", in: &control)
        XCTAssertEqual(try board(control).columns.flatMap(\.cards).map(\.id), ["pr-5"])
        control.show("tabs")
        control.show("prs", filteredBy: "ben")
        XCTAssertEqual(control.chosen(in: "prs")?.id, "pr-2")
        for (words, id) in [("needs you", "pr-3"), ("ana", "pr-4"), ("alex", "pr-7")] {
            control.show("prs", filteredBy: words)
            XCTAssertEqual(control.chosen(in: "prs")?.id, id, words)
        }
    }

    func testItIsAListAmongSeveralViews() throws {
        var control = try control()
        control.showSeveral(.init(views: ["prs", "tabs"], layout: .side))
        let listing = control.listing(of: "prs")
        XCTAssertNil(control.prsBoard(of: "prs", listing))
        XCTAssertEqual(listing.sections.map(\.state), [.idle, .working, .passed, .landing, .idle])
    }

    func testTheChosenPrIsReadBesideIt() throws {
        var control = try control()
        press("lj", in: &control)
        XCTAssertEqual(control.reading, .pr("acme/web#3"))
        let checks = [("fmt", "passed", 22000), ("clippy", "failed", 63000)].map {
            #"{"name":"\#($0.0)","state":"\#($0.1)","took":\#($0.2)}"#
        }
        let about = """
            {"by":{"name":"alex","is_bot":false},"base":"main","head":"header","commits":1,"added":1,"removed":1,
             "checks":{"passed":7,"failed":2,"running":0},"threads":[],"threads_left":0,"reviewers":[],"files":[],"files_in_all":0,
             "comments":[{"id":"c","by":{"name":"ana","is_bot":false},"by_author":false,"text":"It covers a tab.","replies":[],"replies_in_all":0}]}
            """
        let json = #"{"pr":\#(pr(3, "Sidebar header")),"checks":[\#(checks.joined(separator: ","))],"text":"Keep it.\n","about":\#(about)}"#
        let whole = try Core.decoder.decode(Core.WholePr.self, from: Data(json.utf8))
        let page = try XCTUnwrap(control.prPage(whole, chosenIn: control.listing(of: "prs")))
        XCTAssertEqual(page.line, "PR 3 · web · tab 3")
        XCTAssertEqual(page.chips.map(\.words), ["In review", "2 of 9 checks failed"])
        XCTAssertEqual(page.text, "Keep it.")
        XCTAssertEqual(page.cards.map(\.name), ["ana"])
        let part = try XCTUnwrap(page.facts.first)
        XCTAssertEqual([part.title, part.count, part.more], ["Checks", "2 failed, 7 passed", "and 7 more"])
        XCTAssertEqual(part.groups[0].rows.map(\.words), ["clippy", "fmt"], "what failed first")
        XCTAssertEqual(part.groups[0].rows[0].end, .words("1m 3s", .dim))
    }
}
