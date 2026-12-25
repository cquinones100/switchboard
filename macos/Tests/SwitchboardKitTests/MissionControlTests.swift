import XCTest

@testable import SwitchboardKit

/// What mission control lists and what its keys do, from parts as the server
/// sends them.
final class MissionControlTests: XCTestCase {
    private func tab(_ id: Int, _ name: String, in group: String, at place: Int, more: String = "") -> String {
        """
        {"id":\(id),"number":\(id),"name":"\(name)","session":"main","repository":"web","group":"\(group)",
         "place":\(place),"claude":"idle","badge":"idle","says":"Reads \(name)","seen":true,"flagged":false,
         "directory":"/home/sam/web","panes":[\(id * 10)]\(more)}
        """
    }

    private func item(_ id: String, _ title: String, more: String = "") -> String {
        """
        {"id":"\(id)","title":"\(title)","detail":"about \(id)","state":"idle","search_text":"word-\(id)","offers":[]\(more)}
        """
    }

    private func view(
        _ id: String, under heading: String, needs: Int = 0, groups: [(String, [String])] = [],
        standing: String = #"{"type":"loaded"}"#, more: String = ""
    ) -> String {
        let groups = groups.map { #"{"title":"\#($0.0)","is_folded":false,"items":[\#($0.1.joined(separator: ","))]}"# }
        return """
            {"id":"\(id)","heading":"\(heading)","title":"\(id.uppercased())","line":"a line","needs_you":\(needs),
             "state":"idle","groups":[\(groups.joined(separator: ","))],"offers":[],"standing":\(standing)\(more)}
            """
    }

    private func parts(_ views: [String], listed: [String]) throws -> Core.Parts {
        let tabs = [
            tab(1, "planning", in: "working", at: 0), tab(2, "note ids", in: "needs", at: 0, more: #","pr":"acme/web#41""#),
            tab(3, "review", in: "needs", at: 1), tab(4, "handoff", in: "working", at: 1),
        ]
        let groups = #"[{"key":"needs","name":"Needs you"},{"key":"working","name":"Working"}]"#
        let pr = """
            {"id":"acme/web#41","title":"Keep IDs","url":"","line":"","state":"open","in_merge_queue":false,
             "review":"changes_asked","checks":{"passed":3,"failed":0,"running":0},"read":{"reading":false}}
            """
        let prompt = """
            {"id":"p","pane":30,"before_session":false,"question":"Which fixture?","options":[],"several":false,"more_in_pane":false,
             "steps":[],"answers":[]}
            """
        var parts = Core.Parts()
        parts.listed = listed
        for part in [
            #"{"type":"tabs","groups":\#(groups),"tabs":[\#(tabs.joined(separator: ","))]}"#,
            #"{"type":"prs","prs":[\#(pr)]}"#, #"{"type":"prompts","prompts":[\#(prompt)]}"#,
            #"{"type":"settings","settings":[{"name":"slack","category":"Views","words":"Slack","detail":"","kind":"on_off","choices":[],"value":false,"scope":"everywhere"}]}"#,
            #"{"type":"views","views":[\#(views.joined(separator: ","))]}"#,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        return parts
    }

    private func control() throws -> MissionControl {
        let prs = view(
            "prs", under: "Code", needs: 1,
            groups: [
                ("Needs you", [item("a", "PR a", more: #","pr":"acme/web#41""#)]),
                ("Landing", [item("b", "PR b", more: #","pr":"acme/web#42""#)]),
            ])
        let inbox = view(
            "inbox", under: "Day", groups: [("Today", [item("x", "Hello"), item("y", "Bye")]), ("Before", [item("z", "Old")])])
        let failed = view("ci", under: "Code", standing: #"{"type":"needs_setup","words":"Sign in to GitHub"}"#)
        let autopilot = view("autopilot", under: "Work")
        let settings = view(
            "settings", under: "System", groups: [("Views", [item("setting:slack", "Slack"), item("file", "A file")])])
        var control = MissionControl()
        control.hold(
            try parts(
                [settings, prs, inbox, failed, autopilot],
                listed: ["autopilot", "prs", "ci", "landing", "inbox", "settings"]))
        return control
    }

    @discardableResult
    private func press(_ keys: String..., in control: inout MissionControl) -> MissionControl.Effect? {
        var effect: MissionControl.Effect?
        let named: [String: Key] = [
            "enter": Key(.named("Enter")), "esc": Key(.named("Esc")), "tab": Key(.named("Tab")),
            "C-w": Key(.char("w"), Mods(ctrl: true)), "C-d": Key(.char("d"), Mods(ctrl: true)),
            "M-]": Key(.char("]"), Mods(alt: true)), "M-1": Key(.char("1"), Mods(alt: true)),
            "M-w": Key(.char("w"), Mods(alt: true)), "S-F10": Key(.function(10), Mods(shift: true)),
        ]
        for key in keys {
            effect = named[key].map { control.press($0) } ?? KeyMap.keys(typing: key).reduce(nil) { control.press($1) }
        }
        return effect
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: control.front)?.title }

    func testTheViewsAreListedUnderTheirHeadingsWithTabsFirst() throws {
        let control = try control()
        XCTAssertEqual(control.headings.map(\.title), ["Work", "Code", "Day", "System"])
        XCTAssertEqual(
            control.headings.map { $0.views.map(\.id) },
            [["tabs", "autopilot"], ["prs", "ci"], ["inbox"], ["settings"]])
        XCTAssertEqual(control.headings.flatMap(\.views).map(\.needsYou), [2, 0, 1, 0, 0, 0])
        XCTAssertEqual(control.line(of: "tabs"), "4 open · 2 need you")
        XCTAssertEqual(control.says("ci"), "Sign in to GitHub")
        XCTAssertEqual(control.says("landing"), "Nothing to show now.")
        XCTAssertEqual(MissionControl().says("prs"), "Loading…")
    }

    func testAViewThatCameSinceTheConnectionIsListedToo() throws {
        var control = MissionControl()
        let views = [view("deploys", under: "System"), view("prs", under: "Code")]
        control.hold(try parts(views, listed: ["prs"]))
        XCTAssertEqual(control.headings.flatMap(\.views).map(\.id), ["tabs", "prs", "deploys"])
        control.open(Viewing(view: "deploys"))
        XCTAssertEqual(control.front, "deploys")
    }

    func testTheTabsStandInTheirGroupsWithWhatEachAsks() throws {
        var control = try control()
        let sections = control.sections(of: "tabs")
        XCTAssertEqual(sections.map(\.title), ["Needs you", "Working"])
        XCTAssertEqual(sections[0].rows.map(\.under), [["Reads note ids", "web · PR 41 · Changes asked"], ["Asks: Which fixture?", "web"]])
        XCTAssertEqual(chosen(control), "note ids")
        press("j", in: &control)
        XCTAssertEqual(chosen(control), "review")
        press("j", in: &control)
        XCTAssertEqual(chosen(control), "review", "a column ends")
        press("l", in: &control)
        XCTAssertEqual(chosen(control), "handoff")
        press("1", in: &control)
        XCTAssertEqual(chosen(control), "planning")
        press("g", in: &control)
        XCTAssertEqual(chosen(control), "note ids", "the first of every column")
        press("G", in: &control)
        XCTAssertEqual(chosen(control), "handoff")
        XCTAssertEqual(press("enter", in: &control), .itemMenu)
        XCTAssertEqual(press("m", in: &control), .viewMenu)
    }

    func testAFilterFindsByTitleDetailAndSearchWordsButNotOnTheBoards() throws {
        var control = try control()
        control.show("inbox")
        press("/", "word-y qabout", in: &control)
        XCTAssertEqual(control.filter?.text, "word-y qabout")
        XCTAssertTrue(control.sections(of: "inbox").isEmpty)
        press("esc", "/", "about word-y", "enter", in: &control)
        XCTAssertFalse(control.isFiltering)
        XCTAssertEqual(chosen(control), "Bye")
        XCTAssertEqual(control.viewing, Viewing(view: "inbox", item: "y", filter: "about word-y"))
        press("esc", in: &control)
        XCTAssertNil(control.filter)
        XCTAssertEqual(press("esc", in: &control), .close)
        control.show("tabs")
        press("/", "PR 41", in: &control)
        XCTAssertEqual(control.sections(of: "tabs").flatMap(\.rows).map(\.title), ["note ids"])
    }

    /// The Tickets view's, of tickets in every column but In review.
    private func tickets() throws -> MissionControl {
        let card = { (id: String, column: String, more: String) in
            self.item(
                id, "\(id) About \(id)",
                more: #","ticket":"\#(id)","time":1790000000000,"stands":{"column":"\#(column)","status":"Duplicate"\#(more)}"#)
        }
        let board = view(
            "tickets", under: "Code",
            groups: [
                ("Todo", [
                    card("ABC-1", "todo", #","priority":"urgent","assignee":"Alex""#),
                    card("ABC-2", "todo", #","pr":"acme/web#41""#),
                ]),
                ("In progress", [card("ABC-3", "in_progress", #","tab":1"#)]),
                ("Done", [card("ABC-4", "done", #","tab":2"#)]),
                ("Closed", [card("ABC-5", "closed", ""), card("ABC-6", "closed", "")]),
            ], more: #","read_at":1790000000000"#)
        var control = MissionControl()
        control.hold(try parts([board], listed: ["tickets"]))
        control.show("tickets")
        return control
    }

    private func board(_ control: MissionControl) -> TicketsBoard? {
        control.ticketsBoard(of: "tickets", control.listing(of: "tickets"))
    }

    func testTheTicketsAreABoardOfCardsByWhereEachStands() throws {
        var control = try tickets()
        let later = Date(timeIntervalSince1970: 1_790_000_000 + 3 * 60)
        let board = try XCTUnwrap(control.ticketsBoard(of: "tickets", control.listing(of: "tickets"), now: later))
        XCTAssertEqual(board.columns.map(\.place.title), ["Todo", "In Progress", "In Review", "Done"])
        XCTAssertEqual(board.columns.map { $0.cards.map(\.ticket) }, [["ABC-1", "ABC-2"], ["ABC-3"], [], ["ABC-4"]])
        let cards = board.columns.flatMap(\.cards)
        XCTAssertEqual(cards[0].title, "About ABC-1")
        XCTAssertEqual(cards[0].priority, .urgent)
        XCTAssertEqual(cards[0].assignee, "Alex")
        XCTAssertEqual(
            cards.map(\.foot),
            [
                .none, .pr("PR 41", .passed), .tab(number: 1, words: "Working", state: .working),
                .done("3 minutes"),
            ])
        XCTAssertEqual(board.closed.map(\.ticket), ["ABC-5", "ABC-6"])
        XCTAssertEqual(board.closed[0].foot, .closed("Duplicate", "3 minutes"))
        XCTAssertEqual(control.line(of: "tickets", now: later), "a line · read 3 minutes ago")
        control.showSeveral(.init(views: ["tickets", "tabs"], layout: .side))
        XCTAssertNil(self.board(control), "one of several is a list")
    }

    func testTheTicketsKeysGoBetweenTheColumnsAndAlongTheOnesClosed() throws {
        var control = try tickets()
        let ticket = { (control: MissionControl) in control.chosen(in: "tickets")?.id }
        XCTAssertEqual(control.reading, .ticket("ABC-1"))
        press("j", "j", in: &control)
        XCTAssertEqual(ticket(control), "ABC-3", "past a column's end is the next one's first")
        XCTAssertFalse(control.canSkipSections, "columns stand side by side")
        press("k", "l", in: &control)
        XCTAssertEqual(ticket(control), "ABC-3")
        press("l", "l", in: &control)
        XCTAssertEqual(ticket(control), "ABC-5", "past the last column are the ones closed")
        press("l", in: &control)
        XCTAssertEqual(ticket(control), "ABC-6")
        press("h", "h", in: &control)
        XCTAssertEqual(ticket(control), "ABC-4")
        let width = control.widths.beside("tickets")
        XCTAssertNil(control.press(Key(.function(5)), edges: [Key(.function(5)): 5]))
        XCTAssertEqual(control.widths.beside("tickets"), width - 35, "its edge moves right, off the ticket's room")
        control.mostBeside = 300
        XCTAssertNil(control.press(Key(.function(5)), edges: [Key(.function(5)): 1]))
        XCTAssertEqual(control.widths.beside("tickets"), 293, "from the width it is drawn at")
        press("/", "abc-2", in: &control)
        XCTAssertEqual(board(control)?.columns.map(\.cards.count), [1, 0, 0, 0])
        control = try tickets()
        press("/", "pr 41", in: &control)
        XCTAssertEqual(board(control)?.columns.map(\.cards.count), [1, 0, 0, 0], "by the PR its card shows")
    }

    func testATicketIsItselfWhateverIsOpenOnIt() throws {
        let itself = { (detail: String, on: String, updated: Int) in
            let stands = #"{"column":"todo","status":"Todo","updated_at":\#(updated)\#(on)}"#
            let json =
                #"{"id":"ABC-1","title":"ABC-1 A","detail":"\#(detail)","state":"idle","search_text":"","ticket":"ABC-1","stands":\#(stands),"offers":[]}"#
            return TicketItself(try Core.decoder.decode(Core.Item.self, from: Data(json.utf8)))
        }
        let bare = try itself("Todo", "", 1)
        XCTAssertEqual(bare, try itself("Todo · tab 4", #","tab":4"#, 1))
        XCTAssertNotEqual(bare, try itself("Todo", "", 2))
    }

    func testAPrIsReadBesideItsListAndItsPaneTakesTheKeys() throws {
        var control = try control()
        control.show("prs")
        XCTAssertEqual(control.reading, .pr("acme/web#41"))
        let row = try XCTUnwrap(control.chosen(in: "prs"))
        XCTAssertEqual([row.title, row.under[0], row.right], ["Keep IDs", "PR 41 · web", "Changes asked"])
        control.besideFits(last: 10, rows: 6)
        press("J", "J", "K", in: &control)
        XCTAssertEqual(control.beside.top, 1)
        press("C-d", in: &control)
        XCTAssertEqual(control.beside.top, 4, "the list's half page is the longer pane's")
        press("C-w", "l", in: &control)
        XCTAssertEqual(control.focus, .beside)
        press("j", "G", in: &control)
        XCTAssertEqual(control.beside.top, 10)
        XCTAssertEqual(chosen(control), "Keep IDs")
        press("C-w", "h", "j", in: &control)
        XCTAssertEqual(control.reading, .pr("acme/web#42"))
        XCTAssertEqual(control.beside.top, 0, "another starts from its top")
        press("C-w", "k", in: &control)
        XCTAssertEqual(chosen(control), "Keep IDs")
        press("C-w", "h", in: &control)
        XCTAssertEqual(control.focus, .views)
        press("j", in: &control)
        XCTAssertEqual(control.front, "ci")
    }

    func testTheResizeKeysMoveTheEdgeOfWhatHasTheKeys() throws {
        var control = try control()
        let (left, right) = (Key(.function(6)), Key(.char("e"), Mods(alt: true)))
        let edges = [left: -5, right: 5]
        XCTAssertEqual(control.press(right, edges: edges), .send(right), "nothing beside the tabs")
        control.show("prs")
        let beside = control.widths.beside("prs")
        XCTAssertNil(control.press(right, edges: edges))
        XCTAssertEqual(control.widths.beside("prs"), beside - 35, "the board takes what its PR gives")
        press("C-w", "h", in: &control)
        let views = control.widths.views
        XCTAssertNil(control.press(left, edges: edges))
        XCTAssertLessThan(control.widths.views, views)
    }

    func testViewsAreGoneToByTheirKeysAndTheirNames() throws {
        var control = try control()
        press("]", in: &control)
        XCTAssertEqual(control.front, "autopilot")
        press("]", in: &control)
        XCTAssertEqual(control.front, "tabs", "round its heading")
        press("M-]", in: &control)
        XCTAssertEqual(control.front, "prs")
        press("v", "nbo", in: &control)
        XCTAssertEqual(control.named, "inbox")
        press("enter", in: &control)
        XCTAssertEqual(control.front, "inbox")
        control.open(Viewing(view: "inbox", item: "z"))
        XCTAssertEqual(chosen(control), "Old")
        // One with nothing in it comes once it is in front.
        control.open(Viewing(view: "landing"))
        XCTAssertEqual(control.front, "landing")
        press("/", "x", in: &control)
        control.open(Viewing(view: "landing"))
        XCTAssertNil(control.filter)
        XCTAssertFalse(control.isFiltering)
        XCTAssertEqual(press("M-1", in: &control), .send(Key(.char("1"), Mods(alt: true))))
        XCTAssertEqual(press("M-w", in: &control), .close)
        XCTAssertEqual(press("S-F10", in: &control), .viewMenu, "nothing is chosen")
        XCTAssertEqual(press("?", in: &control), .keys)
    }

    func testTheSectionsOfATerminalsBoardsAreGoneBetweenSideways() throws {
        var control = MissionControl()
        let two = [("One", [item("a", "First"), item("b", "Second")]), ("Two", [item("c", "Third")])]
        let views = ["prs", "calendar"].map { view($0, under: "Code", groups: two) }
        control.hold(try parts(views, listed: ["prs", "calendar"]))
        control.show("prs")
        press("jl", in: &control)
        XCTAssertEqual(chosen(control), "Third")
        press("h", in: &control)
        XCTAssertEqual(chosen(control), "First")
        control.show("calendar")
        press("l", in: &control)
        XCTAssertEqual(chosen(control), "First")
    }

    func testAListingHasAViewsRowsAndTheChosenOne() throws {
        var control = try control()
        control.open(Viewing(view: "prs", item: "b"))
        let listing = control.listing(of: "prs")
        XCTAssertEqual(listing.sections, control.sections(of: "prs"))
        XCTAssertEqual(listing.chosen?.id, "b")
        XCTAssertEqual(control.isBeside(listing), .whole(.pr("acme/web#42")))
        XCTAssertEqual(control.reading, .pr("acme/web#42"))
    }

    func testWhatIsChosenStaysAsItsViewChanges() throws {
        var control = try control()
        control.show("inbox")
        press("j", in: &control)
        let fewer = view("inbox", under: "Day", groups: [("Today", [item("y", "Bye"), item("w", "New")])])
        control.hold(try parts([fewer], listed: ["inbox"]))
        XCTAssertEqual(chosen(control), "Bye")
        let without = view("inbox", under: "Day", groups: [("Today", [item("w", "New")])])
        control.hold(try parts([without], listed: ["inbox"]))
        XCTAssertEqual(chosen(control), "New")
    }

    func testANotificationTheSidebarNoLongerShowsIsDimmedAndSaysWhy() throws {
        let notice = { (sidebar: String, ledTo: String, part: String) in
            #","part":\#(part),"notice":{"sidebar":"\#(sidebar)","led_to":\#(ledTo)}"#
        }
        let slack = [
            item("a", "Ship it?", more: notice("shown", #""you went to tab 5""#, ##""#general""##)),
            item("b", "Done", more: notice("dismissed", "null", ##""#general""##)),
            item("c", "Hi", more: notice("read", "null", ##""#ops""##)),
        ]
        let calendar = [item("d", "Standup", more: notice("older", "null", "null"))]
        let views = [view("notifications", under: "Day", groups: [("Slack", slack), ("Calendar", calendar)])]
        var control = MissionControl()
        control.hold(try parts(views, listed: ["notifications"]))
        let sections = control.sections(of: "notifications")
        let rows = sections.flatMap(\.rows)
        XCTAssertEqual(rows.map(\.right), ["", "Dismissed", "Read", "Older"])
        XCTAssertEqual(rows.map(\.isDimmed), [false, true, true, true])
        XCTAssertEqual(rows[0].under, ["about a", "you went to tab 5"])
        XCTAssertEqual(rows[1].under, ["about b"])
        XCTAssertEqual(sections[0].parts.map(\.title), ["#general", "#ops"])
        XCTAssertEqual(sections[0].parts.map(\.rows.count), [2, 1])
        XCTAssertEqual(sections[1].parts.map(\.title), [nil])
    }

    func testNotificationsOpensOnTheNewestWhereverItsSourceListsIt() throws {
        let slack = [
            item("a", "Ship it?", more: ##","time":20,"part":"#general""##),
            item("b", "Water the plants", more: #","time":30,"part":"Other""#),
        ]
        let views = [view("notifications", under: "Day", groups: [("Slack", slack)])]
        var control = MissionControl()
        control.hold(try parts(views, listed: ["notifications"]))
        control.show("notifications")
        XCTAssertEqual(chosen(control), "Water the plants")
        press("k", in: &control)
        XCTAssertEqual(chosen(control), "Ship it?")

        // One that comes while it is shown leaves what is chosen, and is
        // chosen once it is opened again.
        let newer = [item("c", "Deployed", more: #","time":40,"part":"Other""#)]
        let later = try parts(
            [view("notifications", under: "Day", groups: [("Slack", slack + newer)])], listed: ["notifications"])
        control.hold(later)
        control.show("notifications")
        XCTAssertEqual(chosen(control), "Ship it?")
        control.open(Viewing(view: "notifications"))
        XCTAssertEqual(chosen(control), "Deployed")
        press("k", in: &control)
        control.show("tabs")
        control.show("notifications")
        XCTAssertEqual(chosen(control), "Deployed")
        control.open(Viewing(view: "notifications", item: "a"))
        XCTAssertEqual(chosen(control), "Ship it?")
        control.showSeveral(.init(views: ["tabs", "notifications"], layout: .side))
        control.open(Viewing(view: "tabs"))
        control.show("notifications")
        XCTAssertEqual(chosen(control), "Deployed", "beside the one it opened on")
    }

    func testAutopilotHoldsItsRun() throws {
        let autopilot = view(
            "autopilot", under: "Work",
            more: #","holds":{"type":"autopilot","run":{"note":"Web","paused":false,"away":false,"said":"Started 2","tabs_at_once":3,"spent":1,"done_by":"","landed_today":4,"tabs":[]}}"#)
        var control = MissionControl()
        control.hold(try parts([autopilot], listed: ["autopilot"]))
        guard case .autopilot(let run?) = control.parts.views["autopilot"]?.holds else { return XCTFail("no run") }
        XCTAssertEqual(run.landedToday, 4)
    }

    private func landing() throws -> MissionControl {
        let queued = { (n: Int) in self.item("q\(n)", "\(n)", more: #","pr":"acme/web#\#(n)""#) }
        let one = { (n: Int, place: Int, tab: String, waits: String) in
            """
            {"item":"q\(n)","title":"work \(n)","number":\(n),"place":\(place)\(tab),"waits_on":"\(waits)",
             "stands":"Testing next","says":"Testing on train 4.","steps":[
              {"name":"Review","state":"done","line":"2 clean rounds"},
              {"name":"Queued","state":"done","line":"next","at":0},{"name":"Train","state":"now","line":"4, CI running"}]}
            """
        }
        let merged = #"{"item":"m","title":"Sync retry","number":18,"author":"sam","waits_on":"Cleaning up","stands":"Merged","says":"","steps":[]}"#
        let holds = """
            ,"holds":{"type":"landing","repositories":[
             {"name":"acme/web","way":"Switchboard's merge queue","note":"full tests passed 2h ago","trains":[
              {"name":"Train 3","state":"landing","checks":{"passed":2,"failed":1,"running":3},"since":60000,
               "items":[\(one(40, 1, #","tab":3"#, "Its train's CI")),\(one(39, 2, "", "PR 40, ahead of it"))]},
              {"name":"Train 4","state":"landing","since":240000,"on":"train 3","items":[\(one(38, 3, "", "Its CI, then train 3"))]}]},
             {"name":"acme/app","way":"GitHub's auto-merge","trains":[
              {"name":"Merged","state":"passed","since":300000,"items":[\(merged)]}]}]}
            """
        let view = view(
            "landing", under: "Code",
            groups: [
                ("acme/web · lands", [queued(40), queued(39), queued(38)]),
                ("acme/app · lands", [item("m", "#18 Sync retry", more: #","pr":"acme/app#18""#)]),
            ], more: holds)
        var control = MissionControl()
        control.hold(try parts([view], listed: ["landing"]))
        control.show("landing")
        return control
    }

    func testLandingListsEachTrainWithItsCiAndWhatEachPrWaitsOn() throws {
        let control = try landing()
        let now = Date(timeIntervalSince1970: 420)
        let all = try XCTUnwrap(control.landing(of: control.listing(of: "landing"), in: "landing", now: now))
        XCTAssertEqual(all.map(\.name), ["web", "app"])
        XCTAssertEqual(all[0].note, "full tests passed 2h ago")
        let trains = all.flatMap(\.trains)
        XCTAssertEqual(trains.map(\.name), ["Train 3", "Train 4", "Merged"])
        XCTAssertEqual(
            trains.map(\.words), ["CI · 3 of 6 checks · 1 failed · 6m", "CI · 3m, on top of train 3", "2 minutes ago"])
        XCTAssertEqual(trains.map(\.progress), [0.5, 0, nil])
        XCTAssertEqual(trains.map(\.hasFailed), [true, false, false])
        let prs = trains.flatMap(\.prs)
        XCTAssertEqual(prs.map(\.about), ["PR 40 · tab 3", "PR 39 · no tab", "PR 38 · no tab", "PR 18 · sam"])
        XCTAssertEqual(prs.map(\.waitsOn), ["Its train's CI", "PR 40, ahead of it", "Its CI, then train 3", "Cleaning up"])
        XCTAssertEqual(prs[2].chips, ["Testing next", "3rd in line"])
        XCTAssertEqual(prs[0].facts, "PR 40 · web · tab 3")
        XCTAssertEqual(prs[0].steps.map(\.line), ["2 clean rounds", "7 minutes ago", "4, CI running"])
        XCTAssertEqual(prs[3].chips, ["Merged"])
    }

    func testLandingsKeysMoveThroughItsPrsAndRepositoriesAndIntoTheChecks() throws {
        var control = try landing()
        let onScreen = { (c: MissionControl) in c.landingPr(chosenIn: c.listing(of: "landing"))?.title }
        XCTAssertEqual(control.reading, .pr("acme/web#40"))
        XCTAssertEqual(control.widths.list("landing"), 570)
        XCTAssertNil(press("j", "j", in: &control))
        XCTAssertEqual(onScreen(control), "work 38")
        XCTAssertNil(press("tab", in: &control))
        XCTAssertEqual(onScreen(control), "Sync retry")
        XCTAssertEqual(press("enter", in: &control), .itemMenu)
        XCTAssertEqual(press("m", in: &control), .viewMenu)
        XCTAssertNil(press("C-w", "l", in: &control))
        XCTAssertEqual(control.focus, .beside)
        XCTAssertNil(press("/", "4", "0", in: &control))
        let found = control.landing(of: control.listing(of: "landing"), in: "landing")
        XCTAssertEqual(found?.flatMap(\.trains).flatMap(\.prs).map(\.title), ["work 40"])
    }

    func testATimeTakenIsSaidToTheSecondAndOneStillGoingToTheMinute() {
        XCTAssertEqual([22_000, 190_000, 3_900_000].map { Core.took($0) }, ["22s", "3m 10s", "1h 5m"])
        XCTAssertEqual([22_000, 190_000].map { Core.took($0, isRough: true) }, ["<1m", "3m"])
        XCTAssertEqual([1, 2, 3, 4, 11, 22].map(Core.ordinal), ["1st", "2nd", "3rd", "4th", "11th", "22nd"])
    }

    func testSeveralViewsShareTheWindow() throws {
        var control = try control()
        var picker = ViewsPicker(control.headings, picked: .usual)
        XCTAssertEqual(picker.picked.views, ["inbox"], "those that are there")
        for key in ["k", "k", " ", "K", "2"] { _ = picker.press(Key(.char(key.unicodeScalars.first!))) }
        XCTAssertEqual(picker.picked.views, ["prs", "inbox"])
        guard case .show(let several) = picker.press(Key(.named("Enter"))) else { return XCTFail("not shown") }
        control.showSeveral(several)
        XCTAssertEqual(control.front, "prs")
        XCTAssertNil(control.reading)
        XCTAssertEqual(control.viewing.others, ["inbox"])
        press("tab", in: &control)
        XCTAssertEqual(control.front, "inbox")
        XCTAssertNil(press("esc", in: &control))
        XCTAssertNil(control.several)
        XCTAssertEqual(control.front, "inbox")
        typealias Several = MissionControl.Several
        let four = ["a", "b", "c", "d"]
        XCTAssertEqual(Several(views: four, layout: .grid).columns, [["a", "c"], ["b", "d"]])
        XCTAssertEqual(Several(views: four, layout: .oneTwo).columns, [["a"], ["b", "c", "d"]])
        XCTAssertEqual(Several(views: four, layout: .side).columns.count, 4)
    }

    func testAMenuTakesItsOptionByReturnNumberOrSearch() {
        let options = [OptionsMenu.Option("Go to the tab", .goTo(3)), OptionsMenu.Option("Several views", .several)]
        var menu = OptionsMenu("a tab")
        XCTAssertNil(menu.press(Key(.named("Enter"))))
        XCTAssertEqual(menu.hold(options), .take(options[0]), "Return twice does it")
        XCTAssertEqual(menu.press(Key(.char("2"))), .take(options[1]))
        for key in KeyMap.keys(typing: "/sev") { XCTAssertNil(menu.press(key)) }
        XCTAssertEqual(menu.shown, [options[1]])
        XCTAssertNil(menu.press(Key(.named("Esc"))))
        XCTAssertEqual(menu.press(Key(.named("Esc"))), .close)
    }
}
