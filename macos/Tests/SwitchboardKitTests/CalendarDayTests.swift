import XCTest

@testable import SwitchboardKit

/// Mission control's Calendar, from a `calendar` view as the server sends it.
final class CalendarDayTests: XCTestCase {
    private let clock: DayClock = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "America/New_York")!
        return DayClock(in: calendar, locale: Locale(identifier: "en_US"))
    }()

    /// A time of Friday, November 6, 2026 in New York.
    private func at(_ hour: Int, _ minute: Int = 0) -> Core.Millis {
        1_793_941_200_000 + Core.Millis(hour * 60 + minute) * 60_000
    }

    private func event(
        _ id: String, _ from: (Int, Int)?, _ to: (Int, Int)? = nil, you: String = "going", more: String = ""
    ) -> String {
        let times = from.map { #","starts":\#(at($0.0, $0.1)),"ends":\#(at(to!.0, to!.1))"# } ?? ""
        return """
            {"item":"\(id)","title":"\(id.capitalized)","detail":"3 – 4 PM","all_day":\(from == nil),"you":"\(you)","can_answer":false,
             "attendees":[],"agenda":"","work":[]\(times)\(more)}
            """
    }

    private var today: [String] {
        [
            event("holiday", nil, you: "yours"), event("standup", (9, 0), (9, 15)),
            event(
                "review", (15, 0), (16, 0), you: "not_answered",
                more: #","moved_from":\#(at(14)),"organizer":"Ana Ruiz","call":{"link":"https://meet.google.com/x","place":"Google Meet"}"#),
            event("pairing", (15, 30), (16, 30)), event("late", (20, 0), (21, 30)),
        ]
    }

    private func control(_ days: [(String, [String])]) throws -> MissionControl {
        let days = days.map { #"{"date":"\#($0.0)","events":[\#($0.1.joined(separator: ","))]}"# }
        let views = """
            {"type":"views","views":[{"id":"calendar","heading":"Day","title":"Calendar","line":"5 events","needs_you":0,
             "state":"idle","groups":[],"offers":[],"standing":{"type":"loaded"},
             "holds":{"type":"calendar","today":"2026-11-06","beyond":"No further","days":[\(days.joined(separator: ","))]}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["calendar"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.open(Viewing(view: "calendar"))
        return control
    }

    private func press(_ keys: String, in control: inout MissionControl) -> MissionControl.Effect? {
        KeyMap.keys(typing: keys).reduce(nil) { control.press($1) }
    }

    func testItsKeysGoThroughTheEventsAndTheDays() throws {
        var control = try control([("2026-11-06", today), ("2026-11-07", [event("run", (10, 0), (11, 0))])])
        XCTAssertEqual(control.chosenEvent?.item, "holiday")
        XCTAssertNil(press("jj", in: &control))
        XCTAssertEqual(control.chosenEvent?.item, "review")
        XCTAssertEqual(control.chosen(in: "calendar")?.target, .item(view: "calendar", item: "review"))
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)

        XCTAssertNil(press("l", in: &control))
        XCTAssertEqual(control.shownDay?.date, "2026-11-07")
        XCTAssertEqual(control.viewing, Viewing(view: "calendar", item: "run", day: "2026-11-07"))
        XCTAssertEqual(control.chosenEvent?.item, "run")
        XCTAssertEqual(press("l", in: &control), .say("No further"))
        XCTAssertEqual(control.shownDay?.date, "2026-11-07")
        XCTAssertNil(press("h", in: &control))
        XCTAssertTrue(control.isOnToday)
        XCTAssertNil(control.viewing.day)
        XCTAssertEqual(press("h", in: &control), .say("No further"))

        _ = press("l", in: &control)
        control.showToday()
        XCTAssertTrue(control.isOnToday)

        // Opened again, it is on today's first.
        _ = press("l", in: &control)
        control.open(Viewing(view: "calendar"))
        XCTAssertEqual(control.chosenEvent?.item, "holiday")
    }

    func testADayNoLongerReadGoesBackToToday() throws {
        var control = try control([("2026-11-06", today), ("2026-11-07", [])])
        _ = press("l", in: &control)
        control.hold(try self.control([("2026-11-06", today)]).parts)
        XCTAssertTrue(control.isOnToday)
        XCTAssertEqual(control.shownDay?.date, "2026-11-06")
    }

    func testAFilterLeavesTheEventsItFindsAndThePaneBesideTakesTheKeys() throws {
        var control = try control([("2026-11-06", today)])
        _ = press("/pair", in: &control)
        XCTAssertEqual(control.sections(of: "calendar").flatMap(\.rows).map(\.id), ["pairing"])
        _ = control.press(Key(.named("Esc")))
        _ = control.press(Key(.char("w"), Mods(ctrl: true)))
        _ = press("l", in: &control)
        XCTAssertEqual(control.focus, .beside)
        control.besideFits(last: 9, rows: 4)
        _ = press("j", in: &control)
        XCTAssertEqual(control.beside.top, 1)
        XCTAssertNil(control.reading, "nothing is asked for whole")
    }

    func testTheEventsStandAtTheirTimesThoseThatOverlapSideBySide() throws {
        let day = try XCTUnwrap(try control([("2026-11-06", today)]).shownDay)
        let timeline = DayTimeline(day.events, on: day.date, isToday: true, now: at(15, 45), clock: clock)
        XCTAssertEqual(timeline.hours, 8...22)
        XCTAssertEqual(timeline.allDay.map(\.item), ["holiday"])
        XCTAssertEqual(timeline.now, 15 * 60 + 45)
        XCTAssertEqual(timeline.blocks.map(\.id), ["standup", "review", "pairing", "late"])
        XCTAssertEqual(timeline.blocks.map(\.top), [540, 900, 930, 1200])
        XCTAssertEqual(timeline.blocks.map(\.lane), [0, 0, 1, 0])
        XCTAssertEqual(timeline.blocks.map(\.lanes), [1, 2, 2, 1])
        XCTAssertEqual(timeline.blocks.map(\.isPast), [true, false, false, false])
        XCTAssertEqual(
            timeline.blocks[1].line, "3:00–4:00 · Meet · 15 minutes left · moved from 2:00 · not answered")

        // Each is drawn tall enough to press, so two short ones in a row don't
        // share a lane.
        let short = try XCTUnwrap(
            try control([("2026-11-06", [event("one", (9, 0), (9, 15)), event("two", (9, 15), (9, 30)), event("three", (9, 30), (10, 0))])])
                .shownDay)
        let row = DayTimeline(short.events, on: short.date, isToday: true, now: at(8), clock: clock)
        XCTAssertEqual(row.blocks.map(\.lane), [0, 1, 0])
        XCTAssertEqual(row.blocks.map(\.bottom), [555, 570, 600])

        // Whatever calendar the Mac is set to.
        var buddhist = Calendar(identifier: .buddhist)
        buddhist.timeZone = TimeZone(identifier: "America/New_York")!
        let there = DayClock(in: buddhist, locale: Locale(identifier: "en_US"))
        XCTAssertEqual(there.named(day.date), "Friday, November 6")
        XCTAssertEqual(there.minute(at(15), of: day.date), 900)

        let empty = DayTimeline([], on: "2026-11-07", isToday: false, now: at(23), clock: clock)
        XCTAssertEqual(empty.hours, 8...19)
        XCTAssertNil(empty.now)
        XCTAssertFalse(empty.isOver)
        let past = DayTimeline([], on: "2026-11-05", isToday: false, now: at(9), clock: clock)
        XCTAssertTrue(past.isOver)
    }

    func testTheChosenEventSaysWhenItIsAndWhereItWasMovedFrom() throws {
        let control = try control([("2026-11-06", today)])
        let day = try XCTUnwrap(control.shownDay)
        let review = day.events[2]
        XCTAssertEqual(
            review.when(on: day.date, now: at(14, 15), clock: clock), "Friday 3:00–4:00 PM · in 45 minutes")
        XCTAssertEqual(review.when(on: day.date, now: at(17), clock: clock), "Friday 3:00–4:00 PM · over")
        XCTAssertEqual(day.events[0].when(on: day.date, now: at(9), clock: clock), "Friday · all day")
        XCTAssertEqual(review.moved(clock: clock), "Moved from 2:00 by Ana")
        let now = Date(timeIntervalSince1970: Double(at(14, 15)) / 1000)
        XCTAssertEqual(
            control.line(of: "calendar", now: now, clock: clock), "Friday, November 6 · next: Review at 3:00")
        XCTAssertEqual(clock.fullRange(at(11), at(13)), "11:00 AM–1:00 PM")
        XCTAssertEqual(clock.hour(12), "12 PM")

        // One saved with no end.
        let open = #"{"item":"call","title":"Call","detail":"","all_day":false,"starts":\#(at(11)),"you":"yours","can_answer":false,"attendees":[],"agenda":"","work":[]}"#
        let call = try XCTUnwrap(try self.control([("2026-11-06", [open])]).shownDay?.events.first)
        XCTAssertEqual(call.when(on: day.date, now: at(10), clock: clock), "Friday 11:00 AM · in 1 hour")
        let block = DayTimeline([call], on: day.date, isToday: true, now: at(10), clock: clock).blocks.first
        XCTAssertEqual(block.map { $0.bottom - $0.top }, 30)
        XCTAssertEqual(block?.line, "11:00")
        XCTAssertEqual(clock.spans(at(20), at(32)), "Friday 8:00 PM–Saturday 8:00 AM")
    }
}
