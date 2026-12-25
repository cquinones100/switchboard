import XCTest

@testable import SwitchboardKit

/// Mission control's Reminders, from a `reminders` view and its tabs as the
/// server sends them, on a Friday afternoon: November 6, 2026, 2:15 PM.
final class RemindersTests: XCTestCase {
    private static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = Locale(identifier: "en_US")
        calendar.timeZone = TimeZone(identifier: "America/New_York")!
        return calendar
    }()

    private struct Set {
        let tab: Int
        let name: String
        let note: String
        let at: [Int]
    }

    private static let usual = [
        Set(tab: 4, name: "full titles", note: "Read what the two failing tests say", at: [2026, 11, 6, 13, 30]),
        Set(tab: 3, name: "M-d uncommitted", note: "Ask Ben about the empty diff", at: [2026, 11, 6, 16, 30]),
        Set(tab: 7, name: "Port notes", note: "Check the notes against main", at: [2026, 11, 10, 9, 0]),
        Set(tab: 6, name: "review PR 41", note: "", at: [2026, 11, 16, 14, 0]),
        Set(tab: 5, name: "benchmark harness", note: "Run the benchmark again", at: [2026, 12, 1, 9, 0]),
        Set(tab: 1, name: "planning", note: "Plan the new year's work", at: [2027, 1, 4, 9, 0]),
    ]

    private static func date(_ parts: [Int]) -> Date {
        calendar.date(
            from: DateComponents(
                year: parts[0], month: parts[1], day: parts[2], hour: parts.count > 3 ? parts[3] : 0,
                minute: parts.count > 4 ? parts[4] : 0))!
    }

    private func parts(_ sets: [Set]) throws -> Core.Parts {
        func millis(_ at: [Int]) -> Int64 { Int64(Self.date(at).timeIntervalSince1970) * 1000 }
        let since = millis([2026, 11, 6, 14, 12])
        let tabs = sets.map { set in
            """
            {"id":\(set.tab),"number":\(set.tab),"name":"\(set.name)","session":"main","repository":"web","group":"working",
             "place":0,"claude":"working","since":\(since),"badge":"working","says":"","seen":true,"flagged":false,
             "branch":"b\(set.tab)","reminder":{"at":\(millis(set.at)),"note":"\(set.note)","due":false},
             "last_turn":{"prompt":"Go","reply":"Listed what is kept.","at":0},"panes":[]}
            """
        }
        let items = sets.map { set in
            """
            {"id":"remind:\(set.tab)","title":"\(set.tab) \(set.name)","detail":"","time":\(millis(set.at)),"state":"idle",
             "tab":\(set.tab),"search_text":"","offers":[]}
            """
        }
        let standing = sets.isEmpty ? #"{"type":"empty","words":"No reminders."}"# : #"{"type":"loaded"}"#
        let view = """
            {"id":"reminders","heading":"Day","title":"Reminders","line":"","needs_you":0,"state":"idle",
             "groups":[{"title":"","heading":null,"is_folded":false,"items":[\(items.joined(separator: ","))]}],"offers":[],"standing":\(standing)}
            """
        var parts = Core.Parts()
        parts.listed = ["reminders"]
        for part in [
            #"{"type":"tabs","groups":[{"key":"working","name":"Working"}],"tabs":[\#(tabs.joined(separator: ","))]}"#,
            #"{"type":"views","views":[\#(view)]}"#,
        ] { parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8))) }
        return parts
    }

    private func control(_ sets: [Set] = usual) throws -> MissionControl {
        var control = MissionControl()
        (control.calendar, control.clock) = (Self.calendar, Self.date([2026, 11, 6, 14, 15]))
        control.hold(try parts(sets))
        control.open(Viewing(view: "reminders"))
        return control
    }

    /// A time as the Mac writes it, without the narrow space before PM.
    private func plain(_ words: String) -> String { words.replacingOccurrences(of: "\u{202F}", with: " ") }

    @discardableResult
    private func press(_ keys: String, in control: inout MissionControl) -> MissionControl.Effect? {
        KeyMap.keys(typing: keys).reduce(nil) { control.press($1) }
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: "reminders")?.id }

    func testTheyAreListedByWhenTheyAreDueWithTheirWordsAndTab() throws {
        let control = try control()
        let sections = control.sections(of: "reminders")
        XCTAssertEqual(sections.map(\.title), ["Overdue", "Today", "This Month", "Later"])
        XCTAssertEqual(sections.map(\.rows.count), [1, 1, 2, 2])
        XCTAssertEqual(sections.map(\.state), [.failed, .idle, .idle, .idle])
        let rows = sections.flatMap(\.rows)
        XCTAssertEqual(
            rows.map(\.title),
            ["Read what the two failing tests say", "Ask Ben about the empty diff", "Check the notes against main",
             "review PR 41", "Run the benchmark again", "Plan the new year's work"])
        XCTAssertEqual(
            rows.map { $0.under.map(plain) },
            [["Today, 1:30 PM · 45 minutes late", "full titles"], ["Today, 4:30 PM", "M-d uncommitted"],
             ["Tuesday, 9:00 AM", "Port notes"], ["Monday, November 16, 2:00 PM"],
             ["December 1, 9:00 AM", "benchmark harness"], ["January 4, 2027, 9:00 AM", "planning"]])
        XCTAssertEqual(rows.map(\.number), [4, 3, 7, 6, 5, 1])
        XCTAssertEqual(control.line(of: "reminders"), "6 reminders · 1 overdue")
    }

    func testTheMonthMarksTodayTheChosenDayAndTheRemindersDays() throws {
        var control = try control()
        control.choose("remind:7", in: "reminders")
        let month = control.month
        XCTAssertEqual(month.title, "November 2026")
        XCTAssertEqual(month.weekdays, ["M", "T", "W", "T", "F", "S", "S"])
        XCTAssertEqual(month.weeks.count, 6)
        XCTAssertEqual(month.weeks[0].map(\.number), [26, 27, 28, 29, 30, 31, 1])
        XCTAssertEqual(month.weeks[0].map(\.isInMonth), [false, false, false, false, false, false, true])
        let days = month.weeks.flatMap { $0 }
        XCTAssertEqual(days.filter(\.isToday).map(\.number), [6])
        XCTAssertEqual(days.filter(\.isChosen).map(\.number), [10])
        XCTAssertEqual(days.filter(\.hasReminder).map(\.number), [6, 10, 16, 1])
    }

    func testTheChosenOnesTabIsBesideIt() throws {
        var control = try control()
        XCTAssertEqual(control.remindedTab?.due, "45 minutes late", "today's first, to begin with")
        XCTAssertEqual(control.remindedTab?.isOverdue, true)
        control.choose("remind:7", in: "reminders")
        let tab = try XCTUnwrap(control.remindedTab)
        XCTAssertEqual([tab.name, tab.place, tab.does], ["Port notes", "Tab 7 · web · b7", "Working, 3 minutes"])
        XCTAssertEqual([tab.note, tab.lastTurn], ["Check the notes against main", "Listed what is kept."])
        XCTAssertEqual(tab.due.prefix(3), "Tue")
        XCTAssertFalse(tab.isOverdue)
    }

    func testItsKeysGoByDaysWeeksAndMonths() throws {
        var control = try control()
        XCTAssertNil(control.viewing.day)
        press("jhh", in: &control)
        XCTAssertEqual(control.viewing.day, "2026-11-11")
        XCTAssertNil(chosen(control))
        XCTAssertNil(control.remindedTab)
        XCTAssertEqual(
            control.press(Key(.named("Enter"))), .say("No reminder on Wednesday, November 11. m sets one."))
        press("h", in: &control)
        XCTAssertEqual(chosen(control), "remind:7")
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)
        press("k", in: &control)
        XCTAssertEqual(control.viewing.day, "2026-11-03")
        control.choose(day: Self.date([2026, 12, 31]))
        press("LL", in: &control)
        XCTAssertEqual(control.viewing.day, "2027-02-28", "within the month")
        press("HHH", in: &control)
        XCTAssertEqual(control.month.title, "November 2026")
        control.chooseToday()
        XCTAssertNil(control.viewing.day)
        XCTAssertEqual(chosen(control), "remind:4")
        press("G", in: &control)
        XCTAssertEqual(chosen(control), "remind:1")
        XCTAssertEqual(control.month.title, "January 2027")
        XCTAssertEqual(control.press(Key(.char("d"), Mods(ctrl: true))), nil)
        XCTAssertEqual(control.viewing.day, "2027-01-25", "half of the six weeks")
    }

    func testHAndLMoveTheDayFromThePaneBesideToo() throws {
        var control = try control()
        for focus in [MissionControl.Focus.beside, .menu, .filter] {
            control.chooseToday()
            control.give(keysTo: focus)
            press("l", in: &control)
            XCTAssertEqual(control.viewing.day, "2026-11-07")
            XCTAssertEqual(control.focus, .list)
        }
    }

    func testControlNAndPGoThroughTheReminders() throws {
        var control = try control()
        let (next, last) = (Key(.char("n"), Mods(ctrl: true)), Key(.char("p"), Mods(ctrl: true)))
        _ = control.press(next)
        XCTAssertEqual(chosen(control), "remind:3")
        _ = control.press(next)
        XCTAssertEqual(chosen(control), "remind:7")
        XCTAssertEqual(control.viewing.day, "2026-11-10")
        press("l", in: &control)
        XCTAssertNil(chosen(control))
        _ = control.press(next)
        XCTAssertEqual(chosen(control), "remind:6")
        press("h", in: &control)
        _ = control.press(last)
        XCTAssertEqual(chosen(control), "remind:7")
    }

    func testTheChosenDayStaysThatDayInAnotherTimeZone() throws {
        var control = try control()
        control.choose(day: Self.date([2026, 11, 20]))
        for zone in ["America/Los_Angeles", "Pacific/Auckland", "Asia/Tokyo"] {
            control.calendar.timeZone = TimeZone(identifier: zone)!
            XCTAssertEqual(control.viewing.day, "2026-11-20")
            XCTAssertEqual(control.month.weeks.flatMap { $0 }.filter(\.isChosen).map(\.number), [20])
        }
    }

    func testAFilterChoosesWhatItFindsAndTheDayGoesWithIt() throws {
        var control = try control()
        press("/bench", in: &control)
        XCTAssertEqual(chosen(control), "remind:5")
        XCTAssertEqual(control.viewing.day, "2026-12-01")
    }

    func testAReminderSetAgainTakesTheChosenDayWithIt() throws {
        var control = try control()
        control.choose("remind:7", in: "reminders")
        var later = Self.usual
        later[2] = Set(tab: 7, name: "Port notes", note: "Check the notes", at: [2026, 11, 20, 9, 0])
        control.hold(try parts(later))
        XCTAssertEqual(chosen(control), "remind:7")
        XCTAssertEqual(control.viewing.day, "2026-11-20")
        // Cleared, its day stays, with nothing on it.
        control.hold(try parts(Self.usual.filter { $0.tab != 7 }))
        XCTAssertNil(chosen(control))
        XCTAssertEqual(control.viewing.day, "2026-11-20")
    }

    func testItOpensOnTodayWhateverCameWhileAnotherViewWasInFront() throws {
        var control = MissionControl()
        (control.calendar, control.clock) = (Self.calendar, Self.date([2026, 11, 6, 14, 15]))
        let later = Array(Self.usual.dropFirst(2))
        control.hold(try parts(later))
        control.hold(try parts(later))
        control.open(Viewing(view: "reminders"))
        XCTAssertNil(control.viewing.day)
        XCTAssertNil(chosen(control))
    }

    func testADayChosenIsKeptAmongTheViewsAndGoneOnceItOpensAgain() throws {
        var control = try control()
        control.choose("remind:7", in: "reminders")
        control.show("tabs")
        control.show("reminders")
        XCTAssertEqual(chosen(control), "remind:7")
        control.open(Viewing(view: "tabs"))
        control.show("reminders")
        XCTAssertNil(control.viewing.day)
        XCTAssertEqual(chosen(control), "remind:4")
        control.open(Viewing(view: "reminders", item: "remind:7"))
        XCTAssertEqual(control.viewing.day, "2026-11-10")
    }

    func testTheServerIsToldTheDayInItsOwnCalendar() throws {
        var control = try control()
        control.calendar = Calendar(identifier: .buddhist)
        control.calendar.timeZone = Self.calendar.timeZone
        control.choose("remind:7", in: "reminders")
        XCTAssertEqual(control.viewing.day, "2026-11-10")
    }

    func testAmongSeveralViewsItsKeysGoThroughItsRows() throws {
        var control = try control()
        control.showSeveral(MissionControl.Several(views: ["reminders", "tabs"], layout: .side))
        XCTAssertFalse(control.showsMonth)
        XCTAssertEqual(chosen(control), "remind:4")
        press("jj", in: &control)
        XCTAssertEqual(chosen(control), "remind:7")
        XCTAssertNil(control.viewing.day)
    }

    func testADayChosenOutlastsUpdatesAmongSeveralViews() throws {
        var control = try control()
        control.hold(try parts(Self.usual))
        control.choose(day: Self.date([2026, 11, 20]))
        control.showSeveral(MissionControl.Several(views: ["tabs", "reminders"], layout: .side))
        control.hold(try parts(Self.usual))
        control.show("tabs")
        _ = control.press(Key(.named("Esc")))
        control.show("settings", filteredBy: "Reminders")
        control.show("reminders")
        XCTAssertEqual(control.viewing.day, "2026-11-20")
        XCTAssertNil(chosen(control))
    }

    func testAnUpdateAmongSeveralViewsChoosesNoDay() throws {
        let later = Array(Self.usual.dropFirst(2))
        var control = try control(later)
        control.showSeveral(MissionControl.Several(views: ["tabs", "reminders"], layout: .side))
        control.hold(try parts(later))
        control.show("tabs")
        _ = control.press(Key(.named("Esc")))
        control.show("reminders")
        XCTAssertNil(control.viewing.day)
        XCTAssertNil(chosen(control))
    }

    func testWithNoneSetTheMonthStillStands() throws {
        var control = try control([])
        XCTAssertEqual(control.says("reminders"), "No reminders.")
        XCTAssertTrue(control.showsMonth)
        press("l", in: &control)
        XCTAssertEqual(control.chosenDayWords, "Saturday, November 7")
    }
}
