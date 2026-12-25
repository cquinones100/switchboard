import XCTest

@testable import SwitchboardKit

/// The Usage view's charts, tables, details and keys, from a `usage` view as
/// the server sends it.
final class UsageTests: XCTestCase {
    private let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = Locale(identifier: "en_GB")
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    private func at(_ day: Int, _ hour: Int, _ minute: Int = 0) -> Int64 {
        let parts = DateComponents(year: 2026, month: 11, day: day, hour: hour, minute: minute)
        return Int64(calendar.date(from: parts)!.timeIntervalSince1970 * 1000)
    }

    private var now: Date { Date(timeIntervalSince1970: Double(at(6, 9, 35)) / 1000) }

    private func session(
        _ id: String, _ title: String, in tab: String, _ spent: Double, _ models: String, _ steps: [Int: Double]
    ) -> String {
        let steps = steps.sorted { $0.key < $1.key }.map { #"{"step":\#($0.key),"spent":\#($0.value)}"# }
        return """
            {"id":"session:\(id)","title":"\(title)","ran_in":"\(tab)","tab_name":"The tab","spent":\(spent),
             "since":\(at(6, 9, 2)),"rate":2,"turns":10,"context":40,"models":[\(models)],
             "steps":[\(steps.joined(separator: ","))]}
            """
    }

    private func control(tabToday: Bool = true) throws -> MissionControl {
        let planning = #"{"id":"tab:tab:1","tab":1,"number":1,"name":"planning","spent":3,"since":\#(at(6, 9, 2)),"rate":5.5}"#
        let gone = #"{"id":"tab:closed:4","number":4,"name":"gone","spent":1,"since":\#(at(6, 9, 20))}"#
        let sessions = [
            session("a", "Plan it", in: "tab:tab:1", 2, #"{"name":"Opus","spent":2}"#, [0: 0.5, 2: 1.5]),
            session("b", "Watch it", in: "tab:tab:1", 1, #"{"name":"Haiku","spent":1}"#, [0: 1]),
            session("c", "Old one", in: "tab:closed:4", 1, #"{"name":"Opus","spent":1}"#, [2: 1]),
        ]
        let requests = { (steps: [Int64], counts: String) in
            """
            {"steps":\(steps),"services":[{"id":"requests:GitHub","name":"GitHub","count":1200,
             "protocols":[{"name":"GraphQL","count":1100},{"name":"REST","count":100}],
             "sources":[{"name":"PR board","count":1200}],"steps":\(counts)}]}
            """
        }
        let days = (0..<7).map { at(6, 0) - Int64(6 - $0) * 86_400_000 }
        let charts = """
            {"today":{"spent":4,"steps":[\(at(6, 9)),\(at(6, 9, 15)),\(at(6, 9, 30))],"tabs":[\(tabToday ? "\(planning),\(gone)" : "")],
              "sessions":[\(sessions.joined(separator: ","))],"requests":\(requests([at(6, 8), at(6, 9)], "[300,900]"))},
             "week":{"spent":9,"steps":\(days),"tabs":[\(gone)],
              "sessions":[\(session("c", "Old one", in: "tab:closed:4", 9, "", [6: 9]))],
              "requests":\(requests(days, "[0,0,0,0,0,0,1200]"))}}
            """
        let views = """
            {"type":"views","views":[{"id":"usage","heading":"System","title":"Usage","line":"5-hour 42%",
             "needs_you":0,"state":"idle","groups":[],"offers":[],"standing":{"type":"loaded"},
             "holds":{"type":"usage","spent_today":4,"spent_this_week":9,"tabs":[],"charts":\(charts),
              "limits":[{"key":"five_hour","name":"5-hour","used":42,"resets_at":\(at(6, 16, 30)),"pace":58.4,"state":"fine"},
               {"key":"seven_day","name":"Week","used":85,"resets_at":\(at(9, 9)),"state":"near"}]}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["usage"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(Self.tabs.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.show("usage")
        return control
    }

    private static let tabs = """
        {"type":"tabs","groups":[],"tabs":[{"id":1,"number":1,"name":"planning","session":"0","group":"idle","place":0,
         "claude":"idle","badge":"idle","says":"","seen":true,"flagged":false,"panes":[]}]}
        """

    private func board(_ control: MissionControl) throws -> UsageBoard {
        try XCTUnwrap(UsageBoard(control, control.listing(of: "usage"), now: now, in: calendar))
    }

    func testTodayIsChartedByTabInQuarterHours() throws {
        let control = try control()
        XCTAssertEqual(control.line(of: "usage"), "Today · $4.00 · Claude Code's estimate at API prices")
        let board = try self.board(control)
        XCTAssertEqual(board.section, .tabs)
        XCTAssertEqual(board.chart.title, "Spend by Quarter Hour")
        XCTAssertEqual(board.chart.about, "Interactive sessions, 09:00 to 09:35")
        XCTAssertEqual(board.chart.series.map(\.name), ["planning", "gone"])
        XCTAssertEqual(board.chart.bars.map(\.total), [1.5, 0, 2.5])
        XCTAssertEqual(board.chart.bars[2].parts.map(\.from), [0, 1.5])
        XCTAssertEqual(board.chart.bars.map(\.most), ["tab:tab:1", nil, "tab:tab:1"])
        XCTAssertEqual(board.chart.bars[2].words, "09:30 to 09:45")
        XCTAssertEqual(board.chart.ticks.map(\.words), ["09:00"])
        XCTAssertEqual(board.table.rows.map(\.amount), ["$3.00", "$1.00"])
        XCTAssertEqual(board.table.rows.map(\.share), ["75%", "25%"])
        XCTAssertEqual(board.table.rows.map(\.color), [0, 1])
        XCTAssertEqual(board.table.total, "$4.00")
        XCTAssertEqual(board.limits.map(\.line), ["Resets 16:30 · 58% by then at this pace", "Resets Mon 09:00"])
        XCTAssertEqual(board.limits.map(\.name), ["5-Hour Limit", "Weekly Limit"])
        let services = try XCTUnwrap(board.services)
        XCTAssertEqual(services.about, "\(1200.formatted()) today, to 1 service")
        XCTAssertEqual(services.rows[0].how, "GraphQL \(1100.formatted()) · REST 100")
        XCTAssertEqual(services.rows[0].steps, [300.0 / 900, 1])
    }

    func testTheChosenTabHasItsRateItsModelAndItsSessions() throws {
        let detail = try XCTUnwrap(try board(try control()).detail)
        XCTAssertEqual(detail.name, "planning")
        XCTAssertEqual(detail.number, 1)
        XCTAssertEqual(detail.facts.map(\.name), ["Since", "Rate", "Model", "Turns"])
        XCTAssertEqual(detail.facts.map(\.words), ["09:02", "$5.50 an hour", "Opus, 67%", "20"])
        XCTAssertEqual(detail.list.map(\.name), ["Plan it", "Watch it"])
        XCTAssertEqual(detail.list.map(\.words), ["$2.00", "$1.00"])
    }

    func testItsKeysGoThroughTheTabsTheServicesAndTheSessions() throws {
        var control = try control()
        let (j, tab, enter) = (Key(.char("j")), Key(.named("Tab")), Key(.named("Enter")))
        XCTAssertEqual(control.press(enter), .itemMenu)
        XCTAssertNil(control.press(j))
        XCTAssertEqual(control.press(enter), .say("That tab has closed."))
        XCTAssertNil(try self.board(control).detail?.number, "no tab's key any more")
        XCTAssertNil(control.press(j))
        var board = try self.board(control)
        XCTAssertEqual(board.section, .services)
        XCTAssertEqual(board.chart.title, "Requests by Hour")
        XCTAssertEqual(board.chart.bars.map(\.total), [300, 900])
        XCTAssertEqual(board.detail?.list, [UsageBoard.Fact(name: "PR board", words: 1200.formatted())])
        XCTAssertEqual(control.press(enter), .say("There is nothing to do with a service."))
        XCTAssertNil(control.press(tab))
        board = try self.board(control)
        XCTAssertEqual(board.section, .sessions)
        XCTAssertEqual(board.table.rows.map(\.name), ["Plan it", "Watch it", "Old one"])
        XCTAssertEqual(board.detail?.facts.last, UsageBoard.Fact(name: "Context", words: "40% full"))
        XCTAssertEqual(control.press(Key(.char("m"))), .viewMenu)
        let wide = Key(.named("Right"), Mods(alt: true))
        let was = control.widths.beside("usage")
        _ = control.press(wide, edges: [wide: 5])
        XCTAssertEqual(control.widths.beside("usage"), was - 35)
    }

    func testTheWeekIsChartedByDayInTheSameColors() throws {
        var control = try control()
        control.showUsage(ofWeek: true)
        XCTAssertEqual(control.line(of: "usage"), "This week · $9.00 · Claude Code's estimate at API prices")
        let board = try self.board(control)
        XCTAssertEqual(board.chart.title, "Spend by Day")
        XCTAssertEqual(board.chart.about, "Interactive sessions, 31 Oct to 6 Nov")
        XCTAssertEqual(board.chart.ticks.map(\.words), ["Sat", "Sun", "Mon", "Tue", "Wed", "Thu", "Fri"])
        XCTAssertEqual(board.chart.bars.last?.total, 9)
        XCTAssertEqual(board.table.rows.map(\.color), [1], "as today has it")
        XCTAssertEqual(board.services?.columns, ["By Day", "Week"])
        control.open(Viewing(view: "usage"))
        XCTAssertFalse(control.isUsageOfWeek, "as each opening of a terminal's")
    }

    func testTheSectionStaysWhenItsRowHasNothingInTheOtherSpan() throws {
        var control = try control()
        control.showUsage(ofWeek: true)
        control.showUsage(ofWeek: false)
        XCTAssertEqual(control.chosen(in: "usage")?.id, "tab:closed:4")
        control.choose("session:a", in: "usage")
        control.showUsage(ofWeek: true)
        XCTAssertEqual(control.chosen(in: "usage")?.id, "session:c", "the week's only one")
        XCTAssertEqual(try board(control).section, .sessions)
    }

    func testTheRowChosenByNoOneStaysTooWhenTheSpanChanges() throws {
        var control = try control(tabToday: false)
        XCTAssertEqual(try board(control).section, .services)
        control.showUsage(ofWeek: true)
        XCTAssertEqual(control.chosen(in: "usage")?.id, "requests:GitHub")
    }

    func testTheKeysScrollTheDetailsBesideTheList() throws {
        var control = try control()
        control.besideFits(last: 9, rows: 4)
        _ = control.press(Key(.char("J")))
        XCTAssertEqual(control.beside.top, 1)
        _ = control.press(Key(.char("w"), Mods(ctrl: true)))
        _ = control.press(Key(.char("l")))
        XCTAssertEqual(control.focus, .beside)
        _ = control.press(Key(.char("j")))
        XCTAssertEqual(control.beside.top, 2)
        control.choose("session:a", in: "usage")
        XCTAssertEqual(control.beside.top, 0, "another's, from its top")
    }

    func testAFilterLeavesTheRowsItFinds() throws {
        var control = try control()
        control.startFilter()
        for key in KeyMap.keys(typing: "pr board") { _ = control.press(key) }
        let board = try self.board(control)
        XCTAssertEqual(board.section, .services)
        XCTAssertEqual(board.table.rows.map(\.name), ["GitHub"])
        XCTAssertEqual(board.table.total, 1200.formatted(), "of all it charts")
    }

    func testWhatAFilterHidesTakesNoClick() throws {
        var control = try control()
        control.startFilter()
        for key in KeyMap.keys(typing: "gone") { _ = control.press(key) }
        let board = try board(control)
        XCTAssertNil(board.services)
        XCTAssertEqual(board.chart.bars.map(\.most), [nil, nil, "tab:closed:4"])
        XCTAssertEqual(board.chart.bars.map(\.total), [1.5, 0, 2.5], "the chart stays whole")
    }

    func testMoreThanItHasColorsForShareTheLast() {
        let uses = (0..<10).map { at in
            UsageBoard.Use(id: "\(at)", name: "", amount: Double(10 - at), since: Int64(100 - at), steps: [:])
        }
        let colors = UsageBoard.colors(uses, [uses[9], uses[0]])
        XCTAssertEqual(Set(colors.today.keys), Set((0..<7).map(String.init)))
        XCTAssertEqual(colors.today["6"], 0, "the first to begin")
        XCTAssertEqual(colors.week["0"], colors.today["0"])
        XCTAssertEqual(colors.week["9"], 0)
    }
}
