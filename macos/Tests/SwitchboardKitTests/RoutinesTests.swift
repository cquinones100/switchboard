import XCTest

@testable import SwitchboardKit

/// The Routines view's table, its chosen routine and its keys, from a
/// `routines` view as the server sends it.
final class RoutinesTests: XCTestCase {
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

    /// Friday.
    private var now: Date { Date(timeIntervalSince1970: Double(at(6, 14, 5)) / 1000) }

    private func offer(_ act: String, _ action: String = "act-on-item") -> String {
        """
        {"action":"\(action)","words":"Do \(act)","allowed":true,"asks":false,
         "choices":{"act":[{"value":"\(act)","words":"Do \(act)","detail":""}]}}
        """
    }

    private func routine(
        _ id: String, next: Int64?, repeats: Bool = true, paused: Bool = false, going: String? = nil,
        runs: [String] = [], week: String = "[[],[],[],[],[],[],[]]", output: String? = nil, acts: [String]
    ) -> String {
        """
        {"id":"\(id)","title":"The \(id)","detail":"","state":"idle","search_text":"",
         \(next.map { #""time":\#($0),"# } ?? "")
         "routine":{"schedule":"Mondays at 10:00","repeats":\(repeats),"paused":\(paused),
          \(going.map { #""going":"\#($0)","# } ?? "")\(output.map { #""output":"\#($0)","# } ?? "")
          "directory":"~/code/web","prompt":"Run the audit.","tools":["Read","Grep"],
          "runs":[\(runs.joined(separator: ","))],"week":\(week)},
         "offers":[\(acts.map { offer($0) }.joined(separator: ","))]}
        """
    }

    private func run(_ at: Int64, _ outcome: String, _ words: String, _ seconds: Int = 22, _ spent: Double = 0.02) -> String {
        #"{"at":\#(at),"outcome":"\#(outcome)","words":"\#(words)","seconds":\#(seconds),"spent":\#(spent)}"#
    }

    private func control() throws -> MissionControl {
        let watch = routine(
            "watch", next: at(6, 14, 30), runs: [run(at(6, 14), "ran", "Quiet")],
            week: #"[[{"outcome":"ran","count":18}],[{"outcome":"late","count":1},{"outcome":"ran","count":2}],[],[],[],[],[]]"#,
            acts: ["run-now", "edit", "pause", "delete"])
        let check = routine(
            "check", next: at(9, 10),
            runs: [
                run(at(2, 10), "failed", "needs Bash"), run(at(1, 10), "skipped", "asleep", 0, 0),
                run(Int64(at(1, 10)) - 14 * 86_400_000, "ran", "2 audits failing", 100, 0.09),
            ],
            week: #"[[{"outcome":"failed","count":1}],[],[],[],[],[],[]]"#, output: "I need Bash.",
            acts: ["allow-needed", "open-session", "run-now", "edit", "pause", "delete"])
        let retro = routine("retro", next: nil, paused: true, acts: ["run-now", "edit", "resume", "delete"])
        let deploy = routine("deploy", next: at(20, 9), repeats: false, going: "running", acts: ["run-now"])
        let done = routine("done", next: nil, repeats: false, acts: ["run-now"])
        let group = { (title: String, items: [String]) in #"{"title":"\#(title)","items":[\#(items.joined(separator: ","))]}"# }
        let groups = [group("Recurring", [watch, check, retro]), group("Once", [deploy]), group("Ran once", [done])]
        let views = """
            {"type":"views","views":[{"id":"routines","heading":"Work","title":"Routines","line":"5 routines",
             "needs_you":0,"state":"idle","groups":[\(groups.joined(separator: ","))],
             "offers":[],"standing":{"type":"loaded"}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["routines"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.show("routines")
        return control
    }

    private func table(_ control: MissionControl) -> RoutinesTable {
        RoutinesTable(control.listing(of: "routines"), now: now, in: calendar)
    }

    private func press(_ key: Character, in control: inout MissionControl) -> MissionControl.Effect? {
        control.press(Key(.char(key.unicodeScalars.first!)))
    }

    private func act(_ effect: MissionControl.Effect?) -> String? {
        guard case .take(let offer, _) = effect else { return nil }
        return offer.choices["act"]?.first?.value
    }

    func testEachRoutineIsARowUnderItsSection() throws {
        let table = table(try control())
        XCTAssertEqual(table.sections.map(\.title), ["Recurring", "Once", "Ran once"])
        let rows = table.sections.flatMap(\.rows)
        XCTAssertEqual(rows.map(\.name), ["The watch", "The check", "The retro", "The deploy", "The done"])
        XCTAssertEqual(rows.map(\.mark), [.repeats, .failed, .paused, .running, .ranOnce])
        XCTAssertEqual(rows.map(\.last), [.ran, .failed, nil, nil, nil])
        XCTAssertEqual(rows.map(\.lastWords), ["14:00", "Mon, needs Bash", "None yet", "Running…", "None yet"])
        XCTAssertEqual(rows.map(\.next), ["14:30", "Mon 10:00", "Paused", "20 Nov", "None"])
        XCTAssertEqual(rows.map(\.isOn), [true, true, false, true, true])
    }

    func testTheWeekHasEachDaysRuns() throws {
        let week = table(try control()).week
        XCTAssertEqual(week.range, "2 Nov – 8 Nov")
        XCTAssertEqual(week.days.map(\.title), ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
        XCTAssertEqual(week.days.firstIndex(where: \.isToday), 4)
        XCTAssertEqual(week.rows[0].days[1].map(\.outcome), [.late, .ran])
        XCTAssertEqual(week.rows[0].days[1].map(\.count), [1, 2])
        XCTAssertTrue(week.has(.late))
        XCTAssertFalse(week.has(.skipped))
    }

    func testTheChosenOneIsReadBesideTheList() throws {
        var control = try control()
        control.choose("check", in: "routines")
        XCTAssertEqual(control.reading, .offers(on: .item(view: "routines", item: "check")))
        XCTAssertTrue(control.canFilter("routines"))
        let row = try XCTUnwrap(control.chosen(in: "routines"))
        let detail = try XCTUnwrap(RoutineDetail(row, now: now, in: calendar))
        XCTAssertEqual(detail.about, "Mondays at 10:00 · ~/code/web")
        XCTAssertEqual(
            detail.output, RoutineDetail.Output(line: "Mon 10:00 · 22s · $0.02", text: "I need Bash.", failed: "needs Bash"))
        XCTAssertEqual(
            detail.runs.map(\.words), ["Mon 10:00, needs Bash", "Sun 10:00, asleep", "18 Oct, 2 audits failing"])
        XCTAssertEqual(detail.runs.map(\.took), ["22s · $0.02", "", "1m 40s · $0.09"])
        XCTAssertEqual(detail.runsThisWeek, 1)
        XCTAssertEqual(act(control.take(["allow-needed", "run-now"], of: "check")), "allow-needed")
        XCTAssertEqual(act(control.take(["allow-needed", "run-now"], of: "watch")), "run-now")
    }

    func testItsKeysDoWhatTheTerminalsDo() throws {
        var control = try control()
        for (key, does) in [("r", "run-now"), ("e", "edit"), ("p", "pause"), ("x", "delete")] {
            XCTAssertEqual(act(press(Character(key), in: &control)), does)
        }
        XCTAssertEqual(press("n", in: &control), .takeFromMenu("new", of: "routines"))
        XCTAssertEqual(
            press("o", in: &control), .say("The watch has no session yet: its first run makes one."))
        _ = press("j", in: &control)
        XCTAssertEqual(act(press("o", in: &control)), "open-session")
        _ = press("j", in: &control)
        XCTAssertEqual(act(press("p", in: &control)), "resume")
        XCTAssertEqual(control.press(Key(.named("Enter"))), .itemMenu)
        XCTAssertEqual(press("m", in: &control), .viewMenu)
        // The list of views has no routine to act on.
        control.give(keysTo: .views)
        XCTAssertNil(press("r", in: &control))
    }

    func testAResizeKeyMovesThePanesEdge() throws {
        var control = try control()
        let wide = Key(.named("Right"), Mods(alt: true))
        let was = control.widths.beside("routines")
        _ = control.press(wide, edges: [wide: 5])
        XCTAssertEqual(control.widths.beside("routines"), was - 35)
    }
}
