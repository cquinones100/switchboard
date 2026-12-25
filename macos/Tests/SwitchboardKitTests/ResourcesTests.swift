import XCTest

@testable import SwitchboardKit

/// The Resources view's table, what is beside it and its keys, from a
/// `resources` view as the server sends it.
final class ResourcesTests: XCTestCase {
    private func process(_ pid: Int, _ command: String, _ cpu: Double, _ megabytes: Int) -> String {
        """
        {"pid":\(pid),"name":"\(command.split(separator: " ")[0])","command":"\(command)","cpu":\(cpu),
         "memory":\(megabytes * 1_048_576),"cpu_heavy":\(cpu >= 95),"memory_heavy":\(megabytes >= 4096)}
        """
    }

    private func tab(_ id: Int, _ cpu: Double, _ megabytes: Int, _ processes: [String], ends: [Int] = []) -> String {
        let offers = ends.map { pid in
            """
            {"action":"end-process","words":"End \(pid)","allowed":true,"asks":true,
             "choices":{"process":[{"value":"\(pid)","words":"End \(pid)","detail":""}]}}
            """
        }
        return """
            {"id":"\(id)","title":"\(id) tab","detail":"node 1.8 GB","state":"idle","search_text":"",
             "resources":{"tab":\(id),"cpu":\(cpu),"memory":\(megabytes * 1_048_576),"cpu_heavy":\(cpu >= 100),
              "memory_heavy":\(megabytes >= 4096),"processes":[\(processes.joined(separator: ","))],
              "history":{"cpu":[50,200],"memory":[1048576]}},
             "offers":[\(offers.joined(separator: ","))]}
            """
    }

    private func parts(cpu: Double = 142, heavy: [String]? = nil) throws -> Core.Parts {
        let busy = heavy ?? [
            process(31, "node --test test/diff", 96, 1800), process(32, "claude", 21, 610),
            process(33, "lua-language-server", 12, 380), process(34, "nvim a.lua", 4, 210),
            process(35, "zsh", 1, 4), process(36, "git status", 2, 6), process(37, "git log", 0, 6),
        ]
        let slot = """
            {"id":"slot:51","title":"1 calm","detail":"cargo bench","state":"idle","search_text":"",
             "slot":{"tab":1,"command":"cargo bench --all","since":1000},
             "offers":[{"action":"stop-command","words":"Stop cargo bench","allowed":true,"asks":true,
              "choices":{"process":[{"value":"51","words":"Stop cargo bench","detail":""}]}}]}
            """
        let tabs = [
            tab(1, 3, 900, [process(11, "claude", 3, 900)]), tab(3, cpu, 3174, busy, ends: [31]),
        ]
        let views = """
            {"type":"views","views":[{"id":"resources","heading":"System","title":"Resources","line":"",
             "needs_you":0,"state":"idle","offers":[],"standing":{"type":"loaded"},
             "groups":[{"title":"Builds","is_folded":false,"items":[\(slot)]},{"title":"","is_folded":false,"items":[\(tabs.joined(separator: ","))]}],
             "holds":{"type":"resources","slots":[{"name":"Builds","cap":2,"held":1},{"name":"Test runs","cap":2,"held":0}],
              "computer":{"cpu":38,"cores":10,"memory_used":22978179072,"memory_total":34359738368,"own_cpu":2,
               "own_memory":88080384,"history":{"cpu":[30,38],"memory":[17179869184]}}}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["resources"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        return parts
    }

    private func control() throws -> MissionControl {
        var control = MissionControl()
        control.hold(try parts())
        control.show("resources")
        return control
    }

    private func table(_ control: MissionControl) -> ResourcesTable {
        ResourcesTable(control.listing(of: "resources"), in: control.parts)
    }

    private func press(_ keys: String, in control: inout MissionControl) {
        for key in keys.unicodeScalars { _ = control.press(Key(.char(key))) }
    }

    func testATabThatNeedsYouIsOpenToItsHeaviestProcesses() throws {
        let table = table(try control())
        XCTAssertEqual(
            table.lines.map(\.name),
            ["3 tab", "node --test test/diff", "claude", "lua-language-server", "nvim a.lua", "3 more: zsh, git", "1 tab"])
        let heavy = table.lines[0]
        XCTAssertEqual([heavy.cpu, heavy.memory, heavy.pid], ["142.0", "3.1 GB", "7 procs"])
        XCTAssertTrue(heavy.isCpuHeavy)
        XCTAssertFalse(heavy.isMemoryHeavy)
        XCTAssertEqual([table.lines[5].cpu, table.lines[5].memory], ["3.0", "16 MB"])
        XCTAssertEqual(table.lines[6].kind, .tab(isOpen: false))
    }

    func testTheComputerAndTheSlotsAreUnderTheTable() throws {
        let table = table(try control())
        XCTAssertEqual(table.totals.map(\.words), ["38% of 10 cores", "21.4 of 32 GB"])
        XCTAssertEqual(table.totals[1].chart.points, [0.5])
        XCTAssertEqual(table.slots.map(\.held), ["1 of 2", "0 of 2"])
        XCTAssertEqual(table.slots[0].uses.map(\.words), ["cargo bench"])
        XCTAssertEqual(table.own, "2% · 84 MB")
    }

    func testAColumnsNameSortsByItAndThenTheOtherWayRound() throws {
        var control = try control()
        control.sort.press(.memory)
        XCTAssertEqual(table(control).lines.map(\.id).filter { !$0.contains("/") }.first, "3")
        control.sort.press(.memory)
        XCTAssertEqual(table(control).lines.first?.id, "1")
        XCTAssertEqual(control.sort.options.first?.words, "Sort by CPU")
        control.sort.press(.name)
        XCTAssertEqual(table(control).lines.map(\.id).prefix(4), ["1", "3", "3/32", "3/33"])
        XCTAssertEqual(ResourceSort().options.first?.words, "Sort by memory")
    }

    func testHAndLCloseAndOpenATabAndAProcessKeepsItsRow() throws {
        var control = try control()
        press("j", in: &control)
        XCTAssertEqual(control.chosen(in: "resources")?.id, "3/31")
        XCTAssertEqual(control.reading, .process(31))
        XCTAssertEqual(control.viewing.item, "3")
        // From a process to its tab, which then closes.
        press("h", in: &control)
        XCTAssertEqual(control.chosen(in: "resources")?.id, "3")
        press("h", in: &control)
        XCTAssertEqual(table(control).lines.map(\.id), ["3", "1"])
        // It stays closed at the next reading.
        control.hold(try parts())
        XCTAssertEqual(table(control).lines.count, 2)
        press("l", in: &control)
        XCTAssertEqual(table(control).lines.count, 7)

        control.choose("3/31", in: "resources")
        let lighter = (41...44).map { process($0, "busy \($0)", 50, 10) } + [process(31, "node", 1, 1)]
        control.hold(try parts(heavy: lighter))
        XCTAssertEqual(control.chosen(in: "resources")?.id, "3/31")
        control.hold(try parts(heavy: Array(lighter.prefix(4))))
        XCTAssertEqual(control.chosen(in: "resources")?.id, "3", "ended, so its tab")
    }

    func testATabClosedWhileCalmStillOpensOnceItNeedsYou() throws {
        var control = MissionControl()
        control.hold(try parts(cpu: 20))
        control.show("resources")
        XCTAssertEqual(table(control).lines.count, 2)
        control.fold("3")
        XCTAssertEqual(table(control).lines.count, 7)
        control.fold("3")
        control.hold(try parts())
        XCTAssertEqual(table(control).lines.count, 7)
    }

    func testTabGoesOnToTheSlotsAndAFilterFindsAProcess() throws {
        var control = try control()
        _ = control.press(Key(.named("Tab")))
        XCTAssertEqual(control.chosen(in: "resources")?.id, "slot:51")
        press("/git", in: &control)
        XCTAssertEqual(table(control).lines.map(\.name), ["3 tab", "git status", "git log"])
        control.fold("3")
        XCTAssertEqual(control.folds["3"], true, "a filter holds every tab open")
        control.show("resources", filteredBy: "37")
        XCTAssertEqual(table(control).lines.map(\.name), ["3 tab", "git log"])
    }

    func testAmongSeveralViewsARowSaysWhatItIsOf() throws {
        let sections = try control().listing(of: "resources").sections
        XCTAssertEqual(sections.map(\.title), ["Tabs", "Slots"])
        XCTAssertEqual(sections.map(\.count), [2, 1], "a tab's processes aren't counted")
        XCTAssertEqual(sections[0].rows[0].under, ["node 1.8 GB"])
        XCTAssertEqual(sections[1].rows[0].under, ["Builds"])
    }

    func testTheChosenProcessIsBesideWithWhatEndsIt() throws {
        var control = try control()
        control.choose("3/31", in: "resources")
        let row = try XCTUnwrap(control.chosen(in: "resources"))
        let told = """
            {"type":"process","process":{"pid":31,"started":1000,"directory":"~/web",
             "parent":{"pid":32,"name":"claude"},"history":{"cpu":[48,96],"memory":[1887436800]}}}
            """
        let reply = try Core.decoder.decode(Core.Reply.self, from: Data(told.utf8))
        let now = Date(timeIntervalSince1970: 109)
        let detail = try XCTUnwrap(ResourceDetail(row, reply, in: control, now: now))
        XCTAssertEqual(detail.title, "node --test test/diff")
        XCTAssertEqual(detail.warnings, ["A core pegged"])
        XCTAssertEqual(detail.facts.map(\.words), ["31", "claude, 32", "1m 48s", "~/web"])
        XCTAssertEqual(detail.graphs.map(\.words), ["96%", "1.8 GB"])
        XCTAssertEqual(detail.graphs[0].chart.points, [0.48, 0.96])
        XCTAssertEqual(detail.ending?.offer.words, "End 31")
        XCTAssertEqual(detail.ending?.target, .item(view: "resources", item: "3"))

        control.choose("3/32", in: "resources")
        let other = try XCTUnwrap(control.chosen(in: "resources"))
        let light = try XCTUnwrap(ResourceDetail(other, reply, in: control, now: now))
        XCTAssertNil(light.ending)
        XCTAssertEqual(light.facts.map(\.name), ["PID"], "the reply is another process's")
        control.choose("slot:51", in: "resources")
        let slot = try XCTUnwrap(control.chosen(in: "resources"))
        XCTAssertEqual(ResourceDetail(slot, nil, in: control, now: now)?.ending?.words, "Stop…")
    }
}
