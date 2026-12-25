import XCTest

@testable import SwitchboardKit

/// Slack's three columns as board 264 draws them, from the `slack` view as
/// the server sends it.
final class SlackTests: XCTestCase {
    private func offer(_ action: String, _ words: String) -> String {
        #"{"action":"\#(action)","words":"\#(words)","allowed":true,"asks":false,"choices":{}}"#
    }

    private func item(
        _ id: String, in section: String, _ kind: String = "channel", by: String = "Ana", replies: Int = 0,
        new: Int = 0
    ) -> String {
        """
        {"id":"\(id)","title":"\(by)","detail":"","state":"idle","search_text":"","time":1000,
         "slack":{"section":{"id":"\(section)","kind":"\(kind)","title":"\(section)"},"place":"#web","by":{"name":"\(by)"},
          "text":"About \(id)","people":[],"replies":\(replies),"new":\(new),"mine":false,"answered":false},
         "offers":[\(offer("reply", "Reply in \(by)'s thread")),\(offer("reply", "Reply in \(section)"))]}
        """
    }

    private func parts(_ items: [String]) throws -> Core.Parts {
        let views = """
            {"type":"views","views":[{"id":"slack","heading":"Day","title":"Slack","line":"5 messages","note":"No sign-in","needs_you":2,
             "state":"idle","read_at":1000,"groups":[{"title":"","is_folded":false,"items":[\(items.joined(separator: ","))]}],
             "offers":[],"standing":{"type":"loaded"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["slack"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        return parts
    }

    private var items: [String] {
        [
            item("m1", in: "Mentions", "mentions"), item("d1", in: "Dee", "direct"), item("w1", in: "web", replies: 4, new: 2),
            item("w2", in: "web", by: "Ben", new: 1), item("w3", in: "web", by: "Cy"),
        ]
    }

    private func control(_ items: [String]? = nil) throws -> MissionControl {
        var control = MissionControl()
        control.hold(try parts(items ?? self.items))
        control.show("slack")
        return control
    }

    private func press(_ keys: String, in control: inout MissionControl) {
        for key in KeyMap.keys(typing: keys) { _ = control.press(key) }
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: "slack")?.id }

    func testTheThreadsStandUnderTheirSections() throws {
        let control = try control()
        let sections = control.sections(of: "slack")
        XCTAssertEqual(sections.map(\.title), ["Mentions", "# web", "Dee"])
        XCTAssertEqual(sections.map { $0.rows.map(\.id) }, [["m1"], ["w1", "w2", "w3"], ["d1"]])
        XCTAssertEqual(sections[1].rows[0].slack?.repliesLine, "4 replies")
        XCTAssertEqual(sections[1].rows[0].slack?.facts(), [], "its section says where")
        XCTAssertEqual(sections[0].rows[0].slack?.facts(), ["#web"])
        let view = try XCTUnwrap(control.parts.views["slack"])
        XCTAssertEqual(
            control.slackLine(view, now: Date(timeIntervalSince1970: 121)),
            "1 thread with new replies · looked 2 minutes ago")
        XCTAssertEqual(control.note(of: "slack"), "No sign-in")
        XCTAssertTrue(control.showsSlack)
    }

    func testTheKeysGoAcrossTheColumnsAndStayInASection() throws {
        var control = try control()
        XCTAssertEqual(chosen(control), "m1")
        XCTAssertEqual(control.reading, .slackThread(item: "m1"))
        press("hj", in: &control)
        XCTAssertEqual(control.focus, .sections)
        XCTAssertEqual(chosen(control), "w3", "a section opens at its newest")
        XCTAssertNil(control.press(Key(.named("Enter"))))
        XCTAssertEqual(control.focus, .list, "Return goes into the section")
        press("kkk", in: &control)
        XCTAssertEqual(chosen(control), "w1", "the first of its section")
        XCTAssertEqual(control.viewing.item, "w1")
        press("G", in: &control)
        XCTAssertEqual(chosen(control), "w3")
        press("l", in: &control)
        XCTAssertEqual(control.focus, .beside)
        press("hhG", in: &control)
        XCTAssertEqual(chosen(control), "d1", "the last section")
        control.press(slackSection: "web")
        XCTAssertEqual(chosen(control), "w3")
        XCTAssertEqual(control.focus, .sections)
    }

    func testTheReplyBoxIsReachedByTabAndOpensTheServers() throws {
        var control = try control()
        for _ in 0..<8 where control.focus != .reply { _ = control.press(Key(.named("Tab"))) }
        XCTAssertEqual(control.focus, .reply)
        var left = control
        _ = left.press(Key(.char("w"), Mods(ctrl: true)))
        _ = left.press(Key(.char("h")))
        XCTAssertEqual(left.focus, .list)
        guard case .take(let offer, let on)? = control.press(Key(.named("Enter"))) else { return XCTFail("no reply") }
        XCTAssertEqual(offer.words, "Reply in Ana's thread")
        XCTAssertEqual(on, .item(view: "slack", item: "m1"))
        guard case .take(let play, _)? = control.play(file: "F1") else { return XCTFail("nothing to play") }
        XCTAssertEqual(play.choices["file"]?.map(\.value), ["F1"])
        press("m", in: &control)
        control.give(keysTo: .list)
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)
        XCTAssertEqual(control.press(Key(.char("m"))), .viewMenu)
    }

    func testWhatComesKeepsYourPlaceInTheSection() throws {
        var control = try control()
        control.press(slackSection: "web")
        control.hold(try parts(items + [item("w4", in: "web")]))
        XCTAssertEqual(chosen(control), "w4", "the newest is followed")
        control.choose("w2", in: "slack")
        control.hold(try parts(items.filter { !$0.contains("\"w2\"") }))
        XCTAssertEqual(chosen(control), "w3", "what came in its place")
        control.hold(try parts([items[0], items[1]]))
        XCTAssertEqual(chosen(control), "d1", "the section after, its own gone")
    }

    func testOpenedAgainItIsAtTheNewestUnlessAMessageIsNamed() throws {
        var control = try control()
        control.choose("w1", in: "slack")
        control.open(Viewing(view: "slack", item: nil))
        XCTAssertEqual(chosen(control), "w3")
        control.open(Viewing(view: "slack", item: "w1"))
        XCTAssertEqual(chosen(control), "w1")
        control.open(Viewing(view: "slack", item: "gone"))
        XCTAssertEqual(chosen(control), "w3")
    }

    func testWithThreadsOffTheMessagesStandAlone() throws {
        var control = try control()
        var parts = control.parts
        parts.settings["slack_threads"] = .on(false)
        control.hold(parts)
        XCTAssertNil(control.reading)
        XCTAssertNil(control.slackReply)
        press("ll", in: &control)
        XCTAssertEqual(control.focus, .list)
    }

    func testAmongSeveralViewsARowSaysWhatTheServersDoes() throws {
        var control = try control([item("w1", in: "web").replacingOccurrences(of: #""title":"Ana","detail""#, with: #""title":"@ Ana · #web","detail""#)])
        XCTAssertEqual(control.sections(of: "slack").flatMap(\.rows).map(\.title), ["Ana"])
        control.showSeveral(MissionControl.Several(views: ["slack", "tabs"], layout: .grid))
        XCTAssertFalse(control.showsSlack)
        XCTAssertEqual(control.sections(of: "slack").flatMap(\.rows).map(\.title), ["@ Ana · #web"])
    }
}
