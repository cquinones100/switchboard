import XCTest

@testable import SwitchboardKit

final class PaletteTests: XCTestCase {
    private func command(
        _ name: String, _ words: String, key: String = "", hidden: Bool = false, tags: [String],
        actions: [String] = [], inApp: String? = nil
    ) -> Command {
        Command(
            name: name, words: words, menu: tags[0], key: nil, written: key, hidden: hidden,
            detail: "about \(name)", tags: tags, actions: actions, own: false, inApp: inApp)
    }

    private func action(
        _ name: String, _ words: String, on: Core.Kind, needs: [Core.Need] = []
    ) -> Core.Action {
        Core.Action(name: name, words: words, detail: "", tags: ["tabs"], on: on, needs: needs)
    }

    private func offer(
        _ action: String, _ words: String, whyNot: String? = nil, choices: [String: [Core.Choice]] = [:]
    ) -> Core.Offer {
        Core.Offer(
            action: action, words: words, allowed: whyNot == nil, whyNot: whyNot, asks: false,
            choices: choices)
    }

    private func need(_ name: String, _ takes: Core.Takes, optional: Bool = false) -> Core.Need {
        Core.Need(name: name, words: name, takes: takes, optional: optional)
    }

    private func choice(_ value: String, _ words: String? = nil) -> Core.Choice {
        Core.Choice(value: value, words: words ?? value, detail: "", group: nil)
    }

    private func palette(_ allowed: [String]? = nil, inFront: [Command] = []) throws -> Palette {
        let tab = try Core.decoder.decode(Core.Tab.self, from: Data(#"""
            {"id":3,"number":1,"name":"a","session":"main","group":"","place":0,"claude":"idle",
             "badge":"idle","says":"","seen":true,"flagged":false,"pr":"o/r#12345","panes":[7]}
            """#.utf8))
        var palette = Palette(at: Palette.Place(tab: 3, pane: 7, holding: tab))
        XCTAssertEqual(palette.place.targets, [.nothing, .tab(3), .pane(7), .pr("o/r#12345")])
        let actions = [
            action("new-claude", "Open Claude", on: .nothing, needs: [need("place", .choiceOrWords)]),
            action("close-tab", "Close the tab", on: .tab), action("flag", "Flag", on: .tab),
            action("unflag", "Unflag", on: .tab), action("run-in-app", "Run", on: .pane),
            action("read-again", "Read the PR", on: .pr),
            action("read-again", "Read the ticket", on: .ticket),
            action("set", "Set", on: .setting), action("dismiss", "Dismiss", on: .notification),
        ]
        palette.update(
            commands: inFront + [
                command("new-note", "New note", key: "n", tags: ["notes"], inApp: "New note"),
                command("work-note", "Work through the note", tags: ["notes"]),
                command("close-tab", "Close it", key: "⌥B &", tags: ["tabs", "claude"], actions: ["close-tab"]),
                command("toggle-pin", "Flag or not", key: "⌥=", tags: ["tabs"], actions: ["flag", "unflag"]),
                command("diff", "Open the diff", key: "⌥D", tags: ["git"]),
                command("pr-view", "Open the PR", hidden: true, tags: ["pr"]),
            ], keys: nil, actions: actions, allowed: allowed ?? actions.map(\.name),
            offers: [
                .nothing: [offer("new-claude", "Open Claude", choices: ["place": [choice("~/a"), choice("~/b")]])],
                .tab(3): [
                    offer("close-tab", "Close the tab"), offer("flag", "Flag"),
                    offer("unflag", "Unflag", whyNot: "It isn't flagged."),
                ],
                .pane(7): [offer("run-in-app", "Run")], .pr("o/r#12345"): [offer("read-again", "Read the PR")],
            ])
        return palette
    }

    func testEachActionIsListedOnceWithItsKeyOnWhatItActsOn() throws {
        let palette = try palette()
        XCTAssertEqual(
            palette.rows.map(\.title),
            [
                "New note", "Work through the note", "Close the tab", "Flag", "Open the diff",
                "Open Claude…", "Read the PR", "Unflag",
            ])
        XCTAssertEqual(palette.rows.map(\.key), ["n", "", "⌥B &", "⌥=", "⌥D", "", "", ""])
        XCTAssertEqual(palette.rows[0].does, .inApp("New note", pane: 7, command: "new-note"))
        XCTAssertEqual(palette.rows[1].does, .command("work-note"))
        XCTAssertEqual(palette.rows[2].does, .action("close-tab", on: .tab(3)))
        XCTAssertEqual(palette.rows[2].about, "about close-tab")
        XCTAssertEqual(palette.rows.last?.about, "It isn't flagged.")
        XCTAssertTrue(palette.runsInApp(7))
    }

    func testWhatTheViewInFrontDoesItselfIsListedOnce() throws {
        let view = [command("pr-view-read-again", "PR: Read it again", tags: ["pr"], inApp: "read-again")]
        let words = try palette(inFront: view).rows.map(\.words)
        XCTAssertTrue(words.contains("PR: Read it again"))
        XCTAssertFalse(words.contains("Read the PR"))
    }

    func testWhatTheConnectionMayNotRunIsTheCommandItIs() throws {
        let palette = try palette(["flag"])
        XCTAssertTrue(palette.rows.contains { $0.does == .command("close-tab") })
        XCTAssertFalse(palette.rows.contains { $0.does == .command("toggle-pin") })
    }

    func testEveryWordTypedIsInItsWordsOrTagsTheBestFirst() throws {
        let palette = try palette()
        XCTAssertEqual(palette.matching("tab").map(\.words),
            ["Close the tab", "Flag", "Open Claude", "Read the PR", "Unflag"])
        XCTAssertEqual(palette.matching("  OPEN d").map(\.words), ["Open the diff", "Open Claude"])
        XCTAssertEqual(palette.matching("#claude").map(\.words), ["Close the tab"])
        XCTAssertEqual(palette.matching("nothing such"), [])
    }

    func testAFormAsksForWhatAnActionNeeds() throws {
        let palette = try palette()
        XCTAssertNil(palette.form(for: palette.rows[2]))
        var form = try XCTUnwrap(palette.form(for: palette.rows[5]))
        // The choice lit is what it runs with.
        XCTAssertEqual(form.given, ["place": ["~/a"]])
        form.move(by: 1)
        XCTAssertEqual(form.given, ["place": ["~/b"]])
        form.pick(1, in: 0)
        XCTAssertEqual(form.focus, .run)
        XCTAssertEqual(form.fields[0].typed, "~/b")
        form.fields[0].typed = "~/new"
        XCTAssertEqual(form.given, ["place": ["~/new"]], "words do as well")
        // Taken, it stays the one lit.
        form.pick(form.fields[0].chosen, in: 0)
        form.pick(form.fields[0].chosen, in: 0)
        XCTAssertEqual(form.given, ["place": ["~/new"]])
        form.focus = .run
        form.tab()
        XCTAssertEqual(form.focus, .field(0))
        form.tab(back: true)
        form.tab(back: true)
        XCTAssertEqual(form.focus, .cancel)
    }

    func testAFormRunsOnlyWithWhatItNeedsAndTakesSeveralWhereItMay() {
        let several = action(
            "x", "X", on: .nothing,
            needs: [
                need("which", .choices), need("one", .choice), need("why", .words, optional: true),
                need("when", .choice, optional: true),
            ])
        var form = ActionForm(
            several, on: .nothing,
            choices: [
                "which": [choice("1"), choice("2")], "one": [choice("a", "Apple")],
                "when": [choice("now")],
            ])
        XCTAssertEqual(form.missing?.id, "which")
        form.pick(1, in: 0)
        form.pick(0, in: 0)
        form.pick(1, in: 0)
        XCTAssertEqual(form.focus, .field(0))
        XCTAssertEqual(form.given, ["which": ["1"], "one": ["a"]])
        XCTAssertNil(form.missing)
        form.fields[1].typed = "pear"
        XCTAssertEqual(form.missing?.id, "one")
        form.fields[1].typed = "app"
        form.fields[2].typed = " because "
        XCTAssertEqual(form.given, ["which": ["1"], "one": ["a"], "why": ["because"]])
    }
}
