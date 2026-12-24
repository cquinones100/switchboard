import XCTest

@testable import SwitchboardKit

/// The app's own view of a PR and a ticket: what it says of each, and what
/// its keys do.
final class WorkViewTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_790_000_120)

    /// The crate's own example of a PR and a ticket read whole.
    private func examples() throws -> (pr: Core.WholePr, ticket: Core.WholeTicket) {
        let file = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../crates/protocol/examples/server/reply.json").standardizedFileURL
        let all = try Core.decoder.decode([Core.ServerMessage].self, from: Data(contentsOf: file))
        var (pr, ticket): (Core.WholePr?, Core.WholeTicket?)
        for case .reply(_, let reply) in all {
            switch reply {
            case .pr(let whole): pr = whole
            case .ticket(let whole): ticket = whole
            default: break
            }
        }
        return (try XCTUnwrap(pr), try XCTUnwrap(ticket))
    }

    private func key(_ name: String) -> Key {
        name.count == 1 ? Key(.char(name.unicodeScalars.first!)) : Key(.named(name))
    }

    func testAPRSaysWhereItStandsWhatWasSaidAndItsFacts() throws {
        let page = WorkPage(try examples().pr, now: now)
        XCTAssertEqual(page.name, "PR 41")
        XCTAssertEqual(page.line, "**priya** wants to merge 3 commits into **main** from **retry-webhooks**")
        XCTAssertEqual(page.chips.map(\.words), ["Open", "Blocked"])
        XCTAssertEqual(page.why, "no conflicts, changes requested")
        XCTAssertEqual(page.cards.map(\.name), ["priya", "ci-notes", "sam"])
        XCTAssertEqual(page.cards[0].said, "opened this 2 hours ago")
        XCTAssertTrue(page.cards[0].isAuthor)
        XCTAssertEqual(page.cards[2].said, "on src/webhooks.rs, line 21 · 1 hour ago")
        XCTAssertEqual(page.cards.map(\.isBot), [false, true, false])
        XCTAssertEqual(page.cards[2].earlier, 1)
        XCTAssertEqual(page.cards[2].replies.map(\.text), ["It is what the docs say."])
        XCTAssertEqual(page.facts.map(\.title), ["Checks", "Reviewers", "Files"])
        XCTAssertEqual(page.facts[0].count, "11 of 13")
        XCTAssertEqual(page.facts[0].more, "10 more, 1 failing")
        XCTAssertEqual(page.facts[0].groups.map(\.title), ["Required", "Optional", ""])
        XCTAssertEqual(page.facts[1].groups[0].rows[0].end, .words("changes asked", .bad))
        XCTAssertEqual(page.facts[2].more, "and 1 more")
        XCTAssertEqual(page.readLine(now), "Read 2 minutes ago")
    }

    func testATicketSaysItsFieldsAndWhatItIsTiedTo() throws {
        let page = WorkPage(try examples().ticket, now: now)
        XCTAssertEqual(page.name, "ABC-121")
        XCTAssertEqual(page.cards.map(\.name), ["Priya", "someone"])
        XCTAssertEqual(page.under.map(\.count), ["1 of 1 done"])
        let fields = page.facts[0].groups[0].rows.map(\.words)
        XCTAssertEqual(
            fields,
            ["In Review", "High", "Sam", "Delivery", "Cycle 7", "3", "webhooks · backend", "ABC-100 Deliver every event"])
        XCTAssertEqual(page.facts.dropFirst().map(\.title), ["Pull requests", "Related", "Links"])
        XCTAssertEqual(page.facts[2].groups[0].rows[0].words, "blocks ABC-130 Tell the owner")
    }

    func testWhatIsShownStaysThoughAnotherCopyOfItCannotBeRead() throws {
        let whole = try examples().pr
        var json = try XCTUnwrap(
            JSONSerialization.jsonObject(with: JSONEncoder().encode(whole)) as? [String: Any])
        var pr = try XCTUnwrap(json["pr"] as? [String: Any])
        pr["read"] = ["reading": false, "failed": "Couldn't read it again."]
        (json["pr"], json["about"], json["text"]) = (pr, nil, nil)
        let unread = try Core.decoder.decode(
            Core.WholePr.self, from: JSONSerialization.data(withJSONObject: json))
        var view = WorkView(.pr("acme/web#41", several: false, own: true))
        view.take(.pr(whole))
        view.take(.pr(unread))
        XCTAssertEqual(view.page(at: now)?.cards.count, 3)
        XCTAssertNil(view.page(at: now)?.missing)
        XCTAssertEqual(WorkPage(unread, now: now).missing, "Couldn't read it again.")
        guard case .pr(let shown) = view.whole else { return XCTFail("no PR") }
        XCTAssertEqual(shown.pr.read.failed, "Couldn't read it again.")
    }

    func testTabStepsThroughTheCardsAndEnterOpensTheirMenu() throws {
        var view = WorkView(.pr("acme/web#41", several: false, own: true))
        view.take(.pr(try examples().pr))
        XCTAssertEqual(view.press(key("Tab")), [.show("description")])
        XCTAssertEqual(view.press(key("BackTab")), [.show("https://github.com/acme/web/pull/41#discussion_r1")])
        XCTAssertEqual(view.press(key("Enter")), [])
        XCTAssertEqual(view.menu?.choices.map(\.words), ["Open it on GitHub", "Copy its text"])
        // Its keys are the menu's while it is up.
        XCTAssertEqual(view.press(key("j")), [])
        XCTAssertEqual(
            view.press(key("Enter")), [.copy("Why **five**?\n\npriya: It is what the docs say.")])
        XCTAssertNil(view.menu)
        XCTAssertEqual(view.press(key("m")), [])
        XCTAssertEqual(view.press(key("Esc")), [])
        XCTAssertNil(view.menu)
        XCTAssertEqual(view.press(key("Esc")), [.close])
    }

    func testARowThatLeadsSomewhereIsReachedByTabAndOpensOnEnter() throws {
        var view = WorkView(.ticket("ABC-121"))
        view.take(.ticket(try examples().ticket))
        XCTAssertEqual(view.press(key("BackTab")), [.show("link-0")])
        XCTAssertEqual(view.press(key("Enter")), [.open("https://example.com/report")])
        XCTAssertNil(view.menu)
    }

    func testItsMenuHasWhatCanBeDoneNow() throws {
        let whole = try examples().pr
        var view = WorkView(.pr("acme/web#41", several: true, own: true))
        XCTAssertEqual(view.offers, [])
        view.take(.pr(whole))
        XCTAssertEqual(view.offers, [.open, .failing, .others, .again])
        // Another branch's has nothing to do on the one checked out.
        view.show(.pr("acme/web#41", several: false, own: false))
        XCTAssertEqual(view.offers, [.open, .again])
        XCTAssertNotNil(view.whole)
        XCTAssertEqual(view.press(key("r")), [.offer(.again)])
        XCTAssertEqual(view.press(key("o")), [.offer(.open)])
        // One picked in its place starts again.
        view.show(.pr("acme/web#42", several: true, own: true))
        XCTAssertNil(view.whole)
    }

    func testASearchFindsEachPlaceAndGoesRound() throws {
        var view = WorkView(.pr("acme/web#41", several: false, own: true))
        view.take(.pr(try examples().pr))
        _ = view.press(key("/"))
        for letter in ["f", "I", "v", "e", "x"] { XCTAssertEqual(view.press(key(letter)), []) }
        _ = view.press(key("Backspace"))
        XCTAssertEqual(view.typing, "fIve")
        view.paste(" of\nthem")
        XCTAssertEqual(view.typing, "fIve of them")
        for _ in " of them" { _ = view.press(key("Backspace")) }
        let thread = "https://github.com/acme/web/pull/41#discussion_r1#0"
        XCTAssertEqual(view.press(key("Enter")), [.show("description#0")])
        XCTAssertEqual(view.press(key("n")), [.show(thread)])
        XCTAssertEqual(view.press(key("n")), [.show("description#0")])
        XCTAssertEqual(view.press(key("N")), [.show(thread)])
        // And by the mouse: its menu, and the buttons of what is typed.
        let pick = { (words: String, view: inout WorkView) -> [WorkView.Do] in
            view.openMenu()
            let does = view.choose(view.menu?.choices.firstIndex { $0.words == words } ?? -1)
            guard case .find(let step)? = does.first else { return does }
            return view.find(step)
        }
        XCTAssertEqual(pick("Go to the next match", &view), [.show("description#0")])
        XCTAssertEqual(pick("Go to the match before", &view), [.show(thread)])
        XCTAssertEqual(pick("Find in it", &view), [])
        XCTAssertEqual(view.typing, "")
        XCTAssertEqual(view.find(.leave), [])
        XCTAssertNil(view.typing)
    }

    func testAPictureAloneOnItsLineIsOneToGet() {
        let text = """
            Before ![in](https://x.test/in.png) words

            ![A shot](https://x.test/a.png)
            <img width="800" alt="b" src="https://x.test/b?c=1&amp;d=2" />
            ![Not one](file:///etc/hosts)
            """
        XCTAssertEqual(
            MarkdownBlock.parse(text).compactMap { if case .picture(let link, let words) = $0 { [link, words] } else { nil } },
            [["https://x.test/a.png", "Image: A shot →"], ["https://x.test/b?c=1&d=2", "Image: b →"]])
    }

    func testAPictureAmongWordsIsALinkToIt() {
        let image = #"<img width="8" src="https://x.test/b" alt="new [1]" />"#
        let text = """
            - \(image)
            - See \(image) and `<img src="x">`
            > ![c](https://x.test/c.png)

            <p>\(image) ![](https://x.test/d.png)</p>
            one<br />two<BR>three
            [![build](https://x.test/e.svg)](https://x.test/ci) <a href="https://x.test/f">docs</a>

            | Before | \(image) |
            """
        let link = #"[Image: new \[1\] →](<https://x.test/b>)"#
        XCTAssertEqual(
            MarkdownBlock.parse(text),
            [
                .picture("https://x.test/b", "Image: new [1] →"),
                .item(depth: 0, mark: "•", "See \(link) and `<img src=\"x\">`"),
                .quote("[Image: c →](<https://x.test/c.png>)"),
                .picture("https://x.test/b", "Image: new [1] →"), .picture("https://x.test/d.png", "Image →"),
                .paragraph("one\ntwo\nthree\n[Image: build →](<https://x.test/ci>) [docs](<https://x.test/f>)"),
                .table([["Before", link]]),
            ])
    }

    /// Anyone may write a comment, so none may hold the app up: each is one
    /// GitHub takes, of marks that open and never close.
    func testATextOfMarksLeftOpenIsReadAtOnce() {
        let of = { (mark: String) in String(repeating: mark, count: 65_000 / mark.count) }
        let hard = [
            "<a ", "<a href=\"", "<img ", "<br ", "![", "[![", "![](", "`", "``a ", "<!--", "<p", "> ", "> a\n", "- a\n",
            "|a\n", "* ",
        ].map(of) + [of("<a ") + ">", of("<img ") + ">", of("<br x") + ">", of("![") + "](x)", "--> " + of("<!--")]
        for text in hard {
            let began = Date()
            _ = MarkdownBlock.parse(text)
            // Far more than it takes, and far less than looking again from each would.
            XCTAssertLessThan(Date().timeIntervalSince(began), 5, String(text.prefix(8)))
        }
    }

    func testTheKeysThatMoveScroll() {
        var view = WorkView(.ticket("ABC-121"))
        for (name, by) in [
            ("j", WorkView.Scroll.lines(1)), ("k", .lines(-1)), ("g", .top), ("G", .end), ("d", .pages(0.5)),
            ("u", .pages(-0.5)), (" ", .pages(1)), ("PageUp", .pages(-1)),
        ] {
            XCTAssertEqual(view.press(key(name)), [.scroll(by)], name)
        }
    }

    func testWhatTheServerAndTheAppSayOfAViewIsReadAndWritten() throws {
        let read = { (json: String) in try Frames.decode(tag: 2, payload: Data(json.utf8)) }
        XCTAssertEqual(
            try read(#"{"Native":{"View":{"tab":3,"view":{"shown":{"Pr":{"pr":"a/b#1","several":true,"own":false}},"over":7,"covers":false,"keys":true}}}}"#),
            .view(tab: 3, AppView(.pr("a/b#1", several: true, own: false), over: 7, covers: false, keys: true)))
        XCTAssertEqual(
            try read(#"{"Native":{"View":{"tab":3,"view":{"shown":{"Ticket":"ABC-1"},"over":7,"covers":true,"keys":true}}}}"#),
            .view(tab: 3, AppView(.ticket("ABC-1"), over: 7, covers: true, keys: true)))
        XCTAssertEqual(try read(#"{"Native":{"ViewLeft":{"tab":3}}}"#), .viewLeft(tab: 3))
        XCTAssertEqual(try read(#"{"Native":{"View":{"tab":3,"view":null}}}"#), .view(tab: 3, nil))
        XCTAssertEqual(
            try read(#"{"Native":{"ViewRun":{"tab":3,"offer":"open"}}}"#), .viewRun(tab: 3, offer: "open"))
        XCTAssertEqual(
            try read(#"{"Native":{"ViewPicture":{"tab":3,"of":"pie","key":9}}}"#), .viewPicture(tab: 3, of: "pie", key: 9))
        XCTAssertEqual(
            try read(#"{"Native":{"ViewPicture":{"tab":3,"of":"pie","key":null}}}"#), .viewPicture(tab: 3, of: "pie", key: nil))
        for (said, json) in [
            (ToServer.ViewSaid.closed, #""Closed""#), 
            (.stands(covers: false, keys: true), #"{"Stands":{"covers":false,"keys":true}}"#),
            (.offers(["open"]), #"{"Offers":["open"]}"#),
            (.pictures(diagrams: ["pie"], links: []), #"{"Pictures":{"diagrams":["pie"],"links":[]}}"#),
        ] {
            let frame = try Frames.encode(.view(tab: 3, said)).dropFirst(Frames.header)
            let written = try JSONSerialization.jsonObject(with: frame) as? NSDictionary
            let whole = #"{"Native":{"View":{"tab":3,"said":\#(json)}}}"#
            XCTAssertEqual(written, try JSONSerialization.jsonObject(with: Data(whole.utf8)) as? NSDictionary)
        }
    }
}
