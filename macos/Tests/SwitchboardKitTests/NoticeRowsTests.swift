import XCTest

@testable import SwitchboardKit

/// The Notifications view as board 262 draws it, from the `notifications` view
/// as the server sends it.
final class NoticeRowsTests: XCTestCase {
    private func item(
        _ id: String, _ title: String, at time: Int, sidebar: String = "shown", more: String = ""
    ) -> String {
        """
        {"id":"\(id)","title":"\(title)","detail":"about it","time":\(time),"state":"needs_you",
         "search_text":"","notice":{"sidebar":"\(sidebar)"},"offers":[]\(more)}
        """
    }

    private func control(folded: Set<String> = []) throws -> MissionControl {
        var control = MissionControl()
        control.hold(try parts(folded: folded))
        control.show("notifications")
        return control
    }

    private func parts(folded: Set<String> = [], isPrListed: Bool = true) throws -> Core.Parts {
        let groups = [
            (
                "Slack",
                [
                    item(#"slack\tC1"#, "Ada in #web", at: 50_000, more: ##","part":"#web""##),
                    item(#"slack\tC2"#, "Bo in #ops", at: 20_000, sidebar: "dismissed", more: ##","part":"#ops""##),
                ]
            ),
            (
                "PRs",
                [
                    item(#"prs\tapproved:acme/web#41"#, "Approved", at: 40_000, more: ##","pr":"acme/web#41""##),
                    item(#"prs\tfailing:acme/web"#, "main is failing", at: 30_000),
                ]
            ),
            ("Inbox", [item(#"inbox\ti1"#, "Cy mentioned you", at: 10_000, more: #","ticket":"ABC-121""#)]),
        ]
        let listed = groups.map { name, items in
            """
            {"title":"\(name)","heading":null,"item":"group:\(name)","is_folded":\(folded.contains(name)),
             "items":[\(items.joined(separator: ","))]}
            """
        }
        let views = """
            {"type":"views","views":[{"id":"notifications","heading":"Day","title":"Notifications",
             "line":"4 new · 5 this week","needs_you":4,"state":"needs_you","groups":[\(listed.joined(separator: ","))],
             "offers":[],"standing":{"type":"loaded"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["notifications"]
        let prs = """
            {"type":"prs","prs":[{"id":"acme/web#41","title":"Retry","url":"","line":"","state":"open",
             "in_merge_queue":false,"review":"changes_asked","checks":{"passed":3,"failed":0,"running":0},
             "read":{"reading":false}}]}
            """
        for part in isPrListed ? [prs, views] : [views] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        return parts
    }

    @discardableResult
    private func press(_ keys: String..., in control: inout MissionControl) -> MissionControl.Effect? {
        var effect: MissionControl.Effect?
        for key in keys {
            let code: Key.Code = key.count == 1 ? .char(key.unicodeScalars.first!) : .named(key)
            effect = control.press(Key(code))
        }
        return effect
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: "notifications")?.title }

    func testEachSourceIsAHeadingOverItsNotifications() throws {
        let control = try control()
        let sections = control.sections(of: "notifications")
        XCTAssertEqual(sections.map(\.title), ["Slack", "PRs", "Inbox"])
        XCTAssertEqual(sections.map(\.count), [2, 2, 1])
        XCTAssertEqual(sections[0].rows.map(\.title), ["Slack", "Ada in #web", "Bo in #ops"])
        XCTAssertEqual(sections[0].parts.map(\.title), [nil, "#web", "#ops"])
        XCTAssertEqual(sections[0].rows[2].right, "Dismissed")
        XCTAssertTrue(sections[0].rows[2].isDimmed)
        XCTAssertEqual(sections[1].rows.map { $0.notice?.kind }, [.usual, .usual, .failing])
        XCTAssertEqual(
            sections[0].rows[0].target, .item(view: "notifications", item: "group:Slack"))
        XCTAssertEqual(control.line(of: "notifications"), "4 new · 5 this week")
    }

    func testWhatIsChosenIsReadBesideAPrAsThePrsViewReadsIt() throws {
        var control = try control()
        XCTAssertEqual(chosen(control), "Ada in #web")
        XCTAssertEqual(control.reading, .notice(item: "slack\tC1"))
        control.choose("prs\tapproved:acme/web#41", in: "notifications")
        XCTAssertEqual(control.reading, .pr("acme/web#41"))
        control.choose("prs\tfailing:acme/web", in: "notifications")
        XCTAssertEqual(control.reading, .notice(item: "prs\tfailing:acme/web"))
        control.choose("inbox\ti1", in: "notifications")
        XCTAssertEqual(control.reading, .notice(item: "inbox\ti1"))
        // A PR no longer listed can't be read.
        var gone = control
        gone.choose("prs\tapproved:acme/web#41", in: "notifications")
        gone.hold(try parts(isPrListed: false))
        XCTAssertEqual(gone.reading, .notice(item: "prs\tapproved:acme/web#41"))
        XCTAssertNil(gone.prsNews, "read whole itself")
        // A heading has the newest under it.
        control.choose("group:Slack", in: "notifications")
        XCTAssertEqual(control.reading, .notice(item: "slack\tC1"))
    }

    func testAPrsNewsHasThePrsPageOnTheBoardOrNot() throws {
        var control = try control()
        control.choose("prs\tapproved:acme/web#41", in: "notifications")
        let json = #"""
            {"pr":{"id":"acme/web#41","title":"Retry","url":"","line":"","state":"open","in_merge_queue":false,
             "review":"approved","checks":{"passed":1,"failed":0,"running":0},"read":{"reading":false}},
             "checks":[{"name":"fmt","state":"passed"}],"text":"Keep it.","about":null}
            """#
        let whole = try Core.decoder.decode(Core.WholePr.self, from: Data(json.utf8))
        let page = { (control: MissionControl) in control.prPage(whole, chosenIn: control.listing(of: "notifications")) }
        XCTAssertNotNil(page(control), "of one the board doesn't have")
        XCTAssertEqual(control.prsNews, "prs\tapproved:acme/web#41", "asked for apart, for its buttons")
        let board = """
            {"type":"views","views":[{"id":"prs","heading":"Code","title":"PRs","line":"","needs_you":0,"state":"idle",
             "groups":[{"title":"Approved","is_folded":false,"items":[{"id":"p","title":"Retry","detail":"","state":"idle",
              "pr":"acme/web#41","search_text":"","offers":[],"board":{"column":"approved","asked":[],"approved_by":["ana"]}}]}],
             "offers":[],"standing":{"type":"loaded"}}]}
            """
        var parts = try parts()
        guard case .views(let views) = try Core.decoder.decode(Core.Holds.self, from: Data(board.utf8)) else { return XCTFail() }
        parts.views["prs"] = views[0]
        control.hold(parts)
        XCTAssertEqual(page(control)?.chips.map(\.words), ["Approved"], "where it stands there")
        XCTAssertEqual(page(control)?.text, "Keep it.")
    }

    func testTheKeysRestOnHeadingsGoRoundAndTabGoesASourceAtATime() throws {
        var control = try control()
        press("k", in: &control)
        XCTAssertEqual(chosen(control), "Slack")
        XCTAssertEqual(press("Enter", in: &control), .itemMenu)
        press("k", in: &control)
        XCTAssertEqual(chosen(control), "Cy mentioned you", "round to the last")
        press("j", in: &control)
        XCTAssertEqual(chosen(control), "Slack")
        press("Tab", in: &control)
        XCTAssertEqual(chosen(control), "PRs")
        press("Tab", in: &control)
        XCTAssertEqual(chosen(control), "Inbox")
        press("BackTab", in: &control)
        XCTAssertEqual(chosen(control), "PRs")
        XCTAssertEqual(press("m", in: &control), .viewMenu)
    }

    func testAFoldedSourceIsAStackOfItsNewest() throws {
        var control = try control(folded: ["Slack"])
        let slack = control.sections(of: "notifications")[0]
        XCTAssertEqual(slack.rows.map(\.title), ["Slack"])
        XCTAssertEqual(slack.rows[0].under, ["And 1 more from Slack"])
        let heading = try XCTUnwrap(slack.rows[0].notice?.heading)
        XCTAssertEqual(heading.newest.title, "Ada in #web")
        XCTAssertEqual(heading.newest.target, .item(view: "notifications", item: "slack\tC1"))
        XCTAssertFalse(heading.newest.isDimmed)
        XCTAssertEqual(heading.count, 2)
        XCTAssertTrue(heading.isFolded)
        XCTAssertEqual(chosen(control), "Approved", "the newest that is listed")
        control = try self.control(folded: ["Slack", "PRs", "Inbox"])
        XCTAssertEqual(chosen(control), "Slack", "the first heading with every source folded")
    }

    func testAFilterLooksThroughAFoldedSourceAndPassesOverItsHeading() throws {
        var control = try control(folded: ["Slack"])
        press("/", "o", "p", "s", "Enter", in: &control)
        let sections = control.sections(of: "notifications")
        XCTAssertEqual(sections.map(\.title), ["Slack"])
        XCTAssertEqual(sections[0].rows.map(\.title), ["Slack", "Bo in #ops"])
        XCTAssertEqual(chosen(control), "Bo in #ops")
        XCTAssertEqual(press("Enter", in: &control), .itemMenu)
        for key in ["k", "g", "Tab", "j"] {
            press(key, in: &control)
            XCTAssertEqual(chosen(control), "Bo in #ops", key)
        }
        XCTAssertEqual(control.reading, .notice(item: "slack\tC2"), "what the filter found, not the newest")
        XCTAssertEqual(sections[0].rows[0].notice?.heading?.count, 1)
        press("Esc", in: &control)
        XCTAssertEqual(chosen(control), "Approved", "back to the newest listed")
    }

    func testAHeadingStandsForANotificationAFoldHides() throws {
        var control = try control(folded: ["PRs"])
        control.open(Viewing(view: "notifications", item: "prs\tapproved:acme/web#41"))
        XCTAssertEqual(chosen(control), "PRs")
        control = try self.control()
        control.choose("inbox\ti1", in: "notifications")
        control.hold(try parts(folded: ["Inbox"]))
        XCTAssertEqual(chosen(control), "Inbox")
    }

    func testFoldingWhatIsChosenLeavesTheHeadingChosen() throws {
        var control = try control()
        control.choose("group:PRs", in: "notifications")
        control.hold(try parts(folded: ["PRs"]))
        XCTAssertEqual(chosen(control), "PRs")
        XCTAssertEqual(control.sections(of: "notifications")[1].rows.count, 1)
    }

    func testANotificationWholeSaysItsThreadItsButtonsAndWhatItNames() throws {
        let offer = { (action: String, words: String) in
            #"{"action":"\#(action)","words":"\#(words)","allowed":true,"asks":false,"choices":{}}"#
        }
        let json = """
            {"item":"slack\\tC1","place":"#web","view":"Slack","text":"",
             "why":"a reply in your thread","reading":true,"tickets":[],
             "thread":{"item":"slack-thread:C1","place":"#web","replies":3,"messages":[
              {"by":{"name":"Ada","photo":null},"at":0,"text":"Ship it?","new":true,"files":[],"reactions":[]}],
              "reading":true,"kept":false,"failed":null,"tickets":[],"events":[]},
             "offers":[\(offer("dismiss", "Dismiss it")),\(offer("show-in-view", "Show it in the Slack view"))]}
            """
        let whole = try Core.decoder.decode(Core.WholeNotice.self, from: Data(json.utf8))
        XCTAssertEqual(whole.facts, "Thread · 3 replies, 1 new · as the Slack view shows it")
        XCTAssertEqual(whole.buttons.map(\.words), ["Show in Slack View", "Dismiss"])
        // Its pictures open from the Slack view, while that has it.
        let thread = try XCTUnwrap(whole.thread)
        var control = try control()
        XCTAssertFalse(control.isListed(thread))
        var parts = try parts()
        let slack = """
            {"type":"views","views":[{"id":"slack","heading":"Day","title":"Slack","line":"","needs_you":0,"state":"idle",
             "groups":[{"title":"","is_folded":false,"items":[{"id":"slack-thread:C1","title":"","detail":"","state":"idle",
              "search_text":"","offers":[]}]}],"offers":[],"standing":{"type":"loaded"}}]}
            """
        guard case .views(let views) = try Core.decoder.decode(Core.Holds.self, from: Data(slack.utf8)) else { return XCTFail() }
        parts.views["slack"] = views[0]
        control.hold(parts)
        XCTAssertTrue(control.isListed(thread))
    }

    func testASuggestionsButtonsAreItsFirstAnswers() throws {
        let offers = ["Turn it off", "Not now", "Don't suggest it again"].map {
            #"{"action":"answer-suggestion","words":"\#($0)","allowed":true,"asks":false,"choices":{}}"#
        }
        let json = """
            {"item":"habits\\tx","place":"Turn off the view?","view":null,"text":"","why":"","reading":false,"thread":null,"tickets":[],
             "offers":[\(offers.joined(separator: ","))]}
            """
        let whole = try Core.decoder.decode(Core.WholeNotice.self, from: Data(json.utf8))
        XCTAssertEqual(whole.buttons.map(\.words), ["Turn it off", "Not now"])
    }

    func testAMeetingsCallIsOpenedByItsOffer() throws {
        let json = """
            {"item":"meeting\\tx","place":"Sync","view":"Calendar","text":"https://example.com/call","thread":null,
             "why":"","reading":false,"tickets":[],"offers":[{"action":"open-link","words":"Join its call","allowed":true,"asks":false,
              "choices":{"link":[{"value":"https://example.com/call","words":"Join its call","detail":""}]}}]}
            """
        let whole = try Core.decoder.decode(Core.WholeNotice.self, from: Data(json.utf8))
        XCTAssertEqual(whole.offer(opening: URL(string: "https://example.com/call")!)?.words, "Join its call")
        XCTAssertNil(whole.offer(opening: URL(string: "https://example.com/else")!))
    }

    func testAMeetingIsTheCalendarsEvent() throws {
        var parts = Core.Parts()
        parts.listed = ["notifications", "calendar"]
        let event = """
            {"item":"cal:e1","title":"Sync","detail":"","all_day":false,"starts":60000,"ends":120000,"moved_from":null,
             "you":"going","can_answer":true,"call":null,"link":null,"organizer":null,"attendees":[],"agenda":"","work":[]}
            """
        let meeting = item(#"meeting\tmeeting:cal:e1\u001f1790000000000"#, "Sync", at: 50)
        let views = """
            {"type":"views","views":[{"id":"notifications","heading":"Day","title":"Notifications","line":"","needs_you":1,
             "state":"idle","groups":[{"title":"Calendar","item":"group:Calendar","is_folded":false,"items":[\(meeting)]}],
             "offers":[],"standing":{"type":"loaded"}},
             {"id":"calendar","heading":"Day","title":"Calendar","line":"","needs_you":0,"state":"idle","groups":[],
             "offers":[],"standing":{"type":"loaded"},"holds":{"type":"calendar","today":"2026-01-05","beyond":"",
              "days":[{"date":"2026-01-05","events":[\(event)],"next":null,"wrong":null}]}}]}
            """
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.show("notifications")
        let shown = { (control: MissionControl) in control.meeting(chosenIn: control.listing(of: "notifications")) }
        XCTAssertEqual(shown(control)?.event.title, "Sync")
        XCTAssertEqual(shown(control)?.day.date, "2026-01-05")
        control.choose("group:Calendar", in: "notifications")
        XCTAssertEqual(shown(control)?.event.title, "Sync", "its source's newest")
        XCTAssertEqual(
            control.chosen(in: "notifications")?.shown,
            .item(view: "notifications", item: "meeting\tmeeting:cal:e1\u{1f}1790000000000"), "which its answer is given on")
        parts.views["calendar"] = nil
        control.hold(parts)
        XCTAssertNil(shown(control))
    }

    func testAnAgeIsAFewLetters() {
        let now = Date(timeIntervalSince1970: 200_000)
        let ages = [200_000, 199_900, 190_000, 10_000].map { Core.age(Core.Millis($0) * 1000, now: now) }
        XCTAssertEqual(ages, ["now", "1m", "2h", "2d"])
        let coming = Core.Millis(200_240) * 1000
        XCTAssertEqual(Core.age(coming, now: now), Core.when(coming, now: now), "a meeting's start")
    }
}
