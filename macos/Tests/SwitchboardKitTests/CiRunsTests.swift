import XCTest

@testable import SwitchboardKit

/// The CI view as board 258 draws it, from the `ci` view as the server sends
/// it.
final class CiRunsTests: XCTestCase {
    private func offer(_ action: String, _ words: String, _ need: String, _ value: String) -> String {
        """
        {"action":"\(action)","words":"\(words)","allowed":true,"asks":false,
         "choices":{"\(need)":[{"value":"\(value)","words":"\(words)","detail":""}]}}
        """
    }

    private func item(
        _ id: String, _ title: String, state: String, run: String, detail: String = "", offers: [String] = []
    ) -> String {
        """
        {"id":"\(id)","title":"\(title)","detail":"\(detail)","state":"\(state)","search_text":"",
         "run":\(run),"offers":[\(offers.joined(separator: ","))]}
        """
    }

    private func check(_ name: String, job: String, took: Int) -> String {
        #"{"id":"\#(name)-id","name":"\#(name)","url":"https://x/\#(job)","job":"\#(job)","took":\#(took),"why":"left: 41"}"#
    }

    private func run(
        _ repository: String, _ branch: String, prs: [Int], checks: String, time: String, failed: [String] = [],
        landing: String = "null"
    ) -> String {
        """
        {"repository":"\(repository)","branch":"\(branch)","prs":\(prs),"checks":\(checks),\(time),
         "landing":\(landing),"failed":[\(failed.joined(separator: ","))]}
        """
    }

    private func control(failed: [String]? = nil) throws -> MissionControl {
        let failed = failed ?? [check("test", job: "7", took: 238), check("clippy", job: "8", took: 63)]
        let retry = item(
            "u/41", "#41 Retry a webhook", state: "failed",
            run: run(
                "acme/web", "retry", prs: [41], checks: #"{"passed":7,"failed":2,"running":0}"#, time: #""took":252"#,
                failed: failed),
            offers: [
                offer("go-to-tab", "Go to tab 2", "tab", "2"), offer("read-log", "Read test", "job", "7"),
                offer("open-link", "Open test", "link", "https://x/7"), offer("read-log", "Read clippy", "job", "8"),
                offer("open-link", "Open clippy", "link", "https://x/8"), offer("open-link", "Open the PR", "link", "u/41"),
            ])
        let train = item(
            "train", "train 3 #40 + #19", state: "working",
            run: run("acme/web", "ci/train-3", prs: [40, 19], checks: "null", time: #""since":1000"#, landing: #""Merge queue""#),
            detail: "testing")
        let docs = item(
            "u/12", "#12 Docs", state: "passed",
            run: run("acme/docs", "guide", prs: [12], checks: #"{"passed":9,"failed":0,"running":0}"#, time: #""took":45"#))
        let groups = zip(["Failing", "Passing", "Running"], [retry, docs, train])
            .map { #"{"title":"\#($0)","is_folded":false,"items":[\#($1)]}"# }
        let tab = """
            {"id":2,"number":6,"name":"retry","session":"main","group":"working","place":0,"claude":"idle","badge":"idle",
             "says":"","seen":true,"flagged":false,"panes":[]}
            """
        var parts = Core.Parts()
        parts.listed = ["ci"]
        for part in [
            #"{"type":"tabs","groups":[],"tabs":[\#(tab)]}"#,
            """
            {"type":"views","views":[{"id":"ci","heading":"Code","title":"CI","line":"1 failing","needs_you":1,
             "state":"failed","groups":[\(groups.joined(separator: ","))],"offers":[],"standing":{"type":"loaded"}}]}
            """,
        ] {
            parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(part.utf8)))
        }
        var control = MissionControl()
        control.hold(parts)
        control.show("ci")
        return control
    }

    private func press(_ keys: String, in control: inout MissionControl) {
        for key in KeyMap.keys(typing: keys) { _ = control.press(key) }
    }

    private func chosen(_ control: MissionControl) -> String? { control.chosen(in: "ci")?.title }

    func testTheRunsStandByRepositoryWithTheirFailedChecksUnderThem() throws {
        let sections = try control().sections(of: "ci")
        XCTAssertEqual(sections.map(\.title), ["web", "docs"])
        XCTAssertEqual(sections.map(\.count), [2, 1], "runs, not their checks")
        XCTAssertEqual(sections[0].rows.map(\.title), ["retry", "test", "clippy", "ci/train-3"])
        XCTAssertEqual(sections[0].rows.map(\.state), [.failed, .failed, .failed, .working])
        XCTAssertEqual(
            sections.flatMap(\.rows).map(\.under),
            [
                ["PR 41 · 2 of 9 checks failed"], [], [], ["PRs 40 and 19 · testing"],
                ["PR 12 · 9 of 9 checks"],
            ])
        let now = Date(timeIntervalSince1970: 1 + 6 * 60)
        XCTAssertEqual(
            sections.flatMap(\.rows).map { $0.ci?.ran(now: now) },
            ["4m 12s", "3m 58s", "1m 03s", "6m so far", "45s"])
        XCTAssertEqual(sections[0].rows.map { $0.ci?.place }, ["M-6", "M-6", "M-6", "Merge queue"])
    }

    func testTheKeysGoThroughRunsAndChecksAndTheLogBesideFollows() throws {
        var control = try control()
        XCTAssertEqual(chosen(control), "retry")
        XCTAssertEqual(control.reading, .checkLog(item: "u/41", check: "test-id"), "a run's first failed check")
        press("jj", in: &control)
        XCTAssertEqual(chosen(control), "clippy")
        XCTAssertEqual(control.reading, .checkLog(item: "u/41", check: "clippy-id"))
        XCTAssertEqual(control.viewing.item, "u/41", "the server is told the run")
        control.open(control.viewing)
        XCTAssertEqual(chosen(control), "clippy", "still chosen as it opens again")
        press("j", in: &control)
        XCTAssertEqual(chosen(control), "ci/train-3")
        XCTAssertNil(control.reading)
        press("/clip", in: &control)
        XCTAssertEqual(control.sections(of: "ci").flatMap(\.rows).map(\.title), ["retry", "test", "clippy"])
    }

    func testACheckThatFailsNoLongerLeavesItsRunChosen() throws {
        var control = try control()
        press("jj", in: &control)
        control.hold(try self.control(failed: [check("test", job: "7", took: 238)]).parts)
        XCTAssertEqual(chosen(control), "retry")
    }

    func testAChecksMenuLeavesOutTheOtherChecksLogsAndPages() throws {
        let rows = try control().sections(of: "ci")[0].rows
        let offers = try XCTUnwrap(control().parts.views["ci"]?.groups[0].items[0].offers)
        let menu = { (at: Int) in offers.filter { rows[at].ci?.has($0) == true }.map(\.words) }
        XCTAssertEqual(menu(0).count, offers.count)
        XCTAssertEqual(menu(1), ["Go to tab 2", "Read test", "Open test", "Open the PR"])
        XCTAssertEqual(menu(2), ["Go to tab 2", "Read clippy", "Open clippy", "Open the PR"])
    }

    func testTheLogStartsAtTheLineThatSaysWhyUntilItIsScrolled() throws {
        var control = try control()
        control.startBeside(at: 40)
        control.besideFits(last: 100, rows: 20)
        XCTAssertEqual(control.beside.top, 34, "a few lines over it")
        control.besideFits(last: 20, rows: 20)
        control.besideFits(last: 100, rows: 20)
        XCTAssertEqual(control.beside.top, 34, "still, laid out again")
        press("J", in: &control)
        control.startBeside(at: 40)
        XCTAssertEqual(control.beside.top, 35)
        press("j", in: &control)
        press("j", in: &control)
        XCTAssertEqual(control.beside.top, 0, "another check's log")
    }

    func testTheLinesUnderTheOneThatSaysWhySetFurtherInSayWhyToo() {
        let lines = ["thread panicked", "assertion failed: rows", "  left: 41", " right: 40", "", "  failures:"]
        let log = { (at: Int?) in
            Core.CheckLog(item: "", check: "", step: "", first: 1, lines: lines, whyAt: at)
        }
        XCTAssertEqual(log(1).why, 1..<4)
        XCTAssertEqual(log(5).why, 5..<6)
        XCTAssertTrue(log(nil).why.isEmpty)
    }
}
