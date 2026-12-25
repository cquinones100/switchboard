import XCTest

@testable import SwitchboardKit

/// The Inbox as board 263 draws it, from the `inbox` view as the server sends
/// it.
final class InboxRowsTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_120)

    private func item(_ id: String, _ ticket: String, _ news: String, tab: Int? = nil) -> String {
        let goes = tab.map {
            #"{"action":"go-to-tab","words":"Go","allowed":true,"asks":false,"choices":{"tab":[{"value":"\#($0)","words":"","detail":""}]}}"#
        }
        return """
            {"id":"\(id)","title":"\(ticket) Fix it","detail":"","time":1790000000000,"state":"working",
             "ticket":"\(ticket)","search_text":"","news":\(news),"offers":[\(goes ?? "")]}
            """
    }

    private func control() throws -> MissionControl {
        let landed = #"{"hash":"3f2a91c","subject":"Retry once","at":1789996400000,"files":["src/hooks.rs","a.rs"]}"#
        let today = [
            item("n1", "ABC-121", #"{"by":"Sam","did":"commented","said":"How often?","comment":"c1","landed":\#(landed)}"#, tab: 2),
            item("n2", "ABC-121", #"{"by":"Ada","did":"mentioned","said":"this one?","comment":"c2"}"#),
        ]
        let later = item("n4", "ABC-121", #"{"by":"Ada","did":"commented","said":"And?","comment":"c4"}"#)
            .replacingOccurrences(of: "1790000000000", with: "1790000060000")
        let older = [item("n3", "ABC-9", #"{"by":"Priya","did":"assigned"}"#), later]
        let views = """
            {"type":"views","views":[{"id":"inbox","heading":"Day","title":"Inbox","line":"Linear · 4 unread",
             "needs_you":1,"state":"needs_you","groups":[{"title":"Today","heading":null,"is_folded":false,"items":[\(today.joined(separator: ","))]},
             {"title":"Yesterday","heading":null,"is_folded":false,"items":[\(older.joined(separator: ","))]}],"offers":[],"standing":{"type":"loaded"}}]}
            """
        let tabs = """
            {"type":"tabs","groups":[{"key":"working","name":"Working","color":4}],"tabs":[{"id":2,"number":2,"name":"Retry hooks","session":"main",
             "group":"working","place":0,"claude":"idle","badge":"idle","says":"","seen":true,"flagged":false,"panes":[]}]}
            """
        var parts = Core.Parts()
        parts.listed = ["inbox"]
        for part in [views, tabs] { parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8))) }
        var control = MissionControl()
        control.hold(parts)
        control.show("inbox")
        return control
    }

    private func press(_ name: String, _ control: inout MissionControl) -> MissionControl.Effect? {
        control.press(name.count == 1 ? Key(.char(name.unicodeScalars.first!)) : Key(.named(name)))
    }

    func testEachNotificationSaysWhoWhatAndWhichTicketUnderItsDay() throws {
        let control = try control()
        let sections = control.sections(of: "inbox")
        XCTAssertEqual(control.line(of: "inbox"), "Linear · 4 unread")
        XCTAssertEqual(sections.map(\.title), ["Today", "Yesterday"])
        let rows = sections.flatMap(\.rows)
        XCTAssertEqual(rows.compactMap(\.inbox?.news.by), ["Sam", "Ada", "Priya", "Ada"])
        XCTAssertEqual(rows.map(\.under), [["How often?"], ["You were mentioned: this one?"], ["Assigned it to you"], ["And?"]])
        XCTAssertEqual(rows[0].title, "ABC-121 Fix it")
        XCTAssertEqual(rows[2].beside, .whole(.ticket("ABC-9")))
    }

    func testAnAgeIsAsShortAsItIsSaid() {
        let ages = [30, 300, 3 * 3600, 26 * 3600].map {
            Core.age(Core.Millis((now.timeIntervalSince1970 - Double($0)) * 1000), now: now)
        }
        XCTAssertEqual(ages, ["now", "5m", "3h", "1d"])
    }

    func testItsKeysMoveScrollTheTicketFilterAndOpenTheMenus() throws {
        var control = try control()
        XCTAssertEqual(control.reading, .ticket("ABC-121"))
        control.besideFits(last: 40, rows: 10)
        control.startBeside(at: 20)
        XCTAssertGreaterThan(control.beside.top, 0)
        // Another notification of the same ticket starts at its own comment.
        _ = press("j", &control)
        XCTAssertEqual(control.chosen(in: "inbox")?.id, "n2")
        XCTAssertEqual(control.beside.top, 0)
        control.besideFits(last: 40, rows: 10)
        _ = press("J", &control)
        XCTAssertEqual(control.beside.top, 1)
        XCTAssertEqual(press("Enter", &control), .itemMenu)
        XCTAssertEqual(press("m", &control), .viewMenu)
        _ = press("/", &control)
        for letter in ["p", "r", "i"] { _ = press(letter, &control) }
        XCTAssertTrue(control.isFiltering)
    }

    func testTheTicketMarksTheCommentAndSaysItsTabAndWork() throws {
        let file = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../crates/protocol/examples/server/reply.json").standardizedFileURL
        let all = try Core.decoder.decode([Core.ServerMessage].self, from: Data(contentsOf: file))
        let tickets: [Core.WholeTicket] = all.compactMap {
            if case .reply(_, .ticket(let whole)) = $0 { whole } else { nil }
        }
        let row = try XCTUnwrap(try control().sections(of: "inbox").first?.rows.first?.inbox)
        let page = WorkPage(try XCTUnwrap(tickets.first), for: row, now: now)
        XCTAssertEqual(page.new, "c1")
        // Read as it came; n2's comment isn't in it, nor will be until later.
        let rows = try control().sections(of: "inbox").flatMap(\.rows)
        let whole = try XCTUnwrap(tickets.first)
        XCTAssertFalse(whole.isBehind(rows[0].inbox))
        XCTAssertFalse(whole.isBehind(rows[1].inbox), "a read as new as it won't bring it")
        XCTAssertTrue(whole.lacks("c2"))
        XCTAssertTrue(whole.isBehind(rows[3].inbox), "read before it")
        XCTAssertTrue(page.cards.contains { $0.id == page.new })
        XCTAssertEqual(page.facts[1].title, "Tab")
        XCTAssertEqual(page.facts[1].count, "M-2")
        XCTAssertEqual(page.facts[1].groups[0].rows.map(\.words), ["Retry hooks", "Working"])
        let work = try XCTUnwrap(page.facts.last)
        XCTAssertEqual(work.title, "From your work")
        XCTAssertEqual(
            work.groups[0].rows.map(\.words), ["Landed 1 hour ago", "3f2a91c Retry once", "Touches hooks.rs +1"])
    }

    func testTheLinksOfWhatIsReadFollowTheMenusOptionsOnce() {
        var menu = OptionsMenu("")
        let link = OptionsMenu.Option("Open it", .link(URL(string: "https://example.com")!))
        menu.link([link])
        XCTAssertNil(menu.options, "none before the options are had")
        _ = menu.hold([OptionsMenu.Option("Settings", .settings)])
        menu.link([link])
        menu.link([link])
        XCTAssertEqual(menu.options?.map(\.words), ["Settings", "Open it"])
    }
}
