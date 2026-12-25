import XCTest

@testable import SwitchboardKit

/// The Keys view as board 268 draws it, from a `keys` view as the server
/// sends it.
final class KeyRowsTests: XCTestCase {
    private func item(
        _ id: String, _ does: String, _ keys: String, part: String = "tabs", section: String = "workspace",
        letters: String = "", tags: String = #""tabs","find""#, yours: Bool = false, pressed: Int? = nil,
        only: String? = nil, under: String? = nil
    ) -> String {
        let quoted = letters.map { #""\#($0)""# }.joined(separator: ",")
        return """
            {"id":"\(id)","title":"\(does)","detail":"","state":"idle","search_text":"\(keys)","offers":[],
             \(under.map { #""part":"\#($0)","# } ?? "")
             "key":{"keys":"\(keys)","about":"More on it.","tags":[\(tags)],"part":"\(part)","section":"\(section)",
              \(pressed.map { #""pressed":\#($0),"# } ?? "")\(only.map { #""only":"\#($0)","# } ?? "")
              "letters":[\(quoted)],"yours":\(yours)}}
            """
    }

    private func control(week: String = #","week":{"J":212,"T":53}"#) throws -> MissionControl {
        KeyTable.current = nil
        let group = { (title: String, items: [String]) in
            #"{"title":"\#(title)","is_folded":false,"items":[\#(items.joined(separator: ","))]}"#
        }
        let groups = [
            group("tabs", [
                item("j", "Search and jump to a tab", "M-j", letters: "J", pressed: 212),
                item("n", "Go to a tab by number", "M-1 to M-9", letters: "123456789", pressed: 0),
            ]),
            group("panes", [
                item("p1", "Split", "M-S-l, M-b %", part: "panes", letters: "L", tags: #""panes""#, yours: true, pressed: 9),
                item("p2", "Zoom", "M-=", part: "panes", tags: #""panes""#, pressed: 212),
            ]),
            group("Mission control", [
                item("m1", "down", "C-w j", part: "Mission control", section: "apps", tags: "", only: "mission control")
            ]),
            group("Diff", [
                item("d1", "quit", "q", part: "Diff", section: "apps", tags: "", only: "the diff"),
                item("d2", "open", "Enter", part: "Diff", section: "apps", tags: "", only: "the diff", under: "The file list"),
            ]),
            group("Through M-p", [
                item("t1", "Toggle the theme", "M-p", part: "looks", section: "palette", letters: "P", tags: #""looks""#)
            ]),
        ]
        let views = """
            {"type":"views","views":[{"id":"keys","heading":"System","title":"Keys",
             "line":"Every key and what it does · 1 of yours in keys.json","needs_you":0,"state":"idle",
             "groups":[\(groups.joined(separator: ","))],"offers":[],"standing":{"type":"loaded"},
             "holds":{"type":"keys"\(week)}}]}
            """
        var parts = Core.Parts()
        parts.listed = ["keys"]
        parts.hold(try Core.decoder.decode(Core.Holds.self, from: Data(views.utf8)))
        var control = MissionControl()
        control.hold(parts)
        control.show("keys")
        return control
    }

    private func board(_ control: MissionControl) -> KeysBoard { KeysBoard(control, control.listing(of: "keys")) }

    private func press(_ name: String, _ control: inout MissionControl) -> MissionControl.Effect? {
        control.press(name.count == 1 ? Key(.char(name.unicodeScalars.first!)) : Key(.named(name)))
    }

    func testTheGroupsStandUnderTheirHeadingsWithTheAppsOwnKeysAmongThem() throws {
        let control = try control()
        let headings = board(control).headings
        XCTAssertEqual(headings.map(\.title), ["Workspace", "Each App's Own", "No Key"])
        XCTAssertEqual(headings[0].groups.map(\.title), ["Tabs", "Panes"])
        XCTAssertEqual(headings[0].groups.map(\.count), [5, 2], "⌘T, ⌘W and ⇧⌘W with the tabs'")
        XCTAssertEqual(headings[0].groups.map(\.isFront), [true, false])
        XCTAssertEqual(headings[1].groups.map(\.title), ["Mac App", "Mission Control", "Diff"])
        XCTAssertEqual(headings[1].groups[0].count, 12)
        XCTAssertEqual(headings[2].groups.map(\.title), ["Palette Only"])
        let diff = control.sections(of: "keys").first { $0.title == "Diff" }
        XCTAssertEqual(diff?.parts.map(\.title), [nil, "The file list"])
        let tabs = try XCTUnwrap(control.sections(of: "keys").first).rows.compactMap(\.key)
        XCTAssertEqual(tabs.map(\.from), ["Default", "Default", "macOS", "macOS", "macOS"])
        XCTAssertEqual(tabs.map(\.part), ["Tabs", "Tabs", "Mac App", "Mac App", "Mac App"])
        XCTAssertEqual(tabs[0].tags, "tabs, find")
    }

    func testKeysAreWrittenInTheMacsSymbols() {
        func written(_ keys: String) -> [String] { KeyRow.caps(of: keys, nil).map { $0.isKey ? "[\($0.words)]" : $0.words } }
        XCTAssertEqual(written("M-j"), ["[⌥J]"])
        XCTAssertEqual(written("M-S-a"), ["[⌥⇧A]"])
        XCTAssertEqual(written("M-1 to M-9"), ["[⌥1]", "–", "[⌥9]"])
        XCTAssertEqual(written("M-b ,"), ["[⌥B]", "[,]"])
        XCTAssertEqual(written("M-h, M-Left"), ["[⌥H]", "[⌥←]"])
        XCTAssertEqual(written("J K"), ["[⇧J]", "[⇧K]"])
        XCTAssertEqual(written("C-w h"), ["[⌃W]", "[H]"])
        XCTAssertEqual(written("Ctrl-Shift-P"), ["[⌃⇧P]"])
        XCTAssertEqual(written("^d ^u"), ["[⌃D]", "[⌃U]"])
        XCTAssertEqual(written("tab ⇧tab"), ["[⇥]", "[⇧⇥]"])
        XCTAssertEqual(written("M-← M-→ (M-b M-f)"), ["[⌥←]", "[⌥→]", "[⌥B]", "[⌥F]"])
        XCTAssertEqual(written("Enter or click"), ["[↩]", "or", "click"])
        XCTAssertEqual(written("↵ on a fold line"), ["[↩]", "on", "a", "fold", "line"])
        XCTAssertEqual(written("C-w hjkl"), ["[⌃W]", "[H]", "[J]", "[K]", "[L]"])
        XCTAssertEqual(written("M-)"), ["[⌥)]"])
        XCTAssertEqual(written("↑↓ j k"), ["[↑]", "[↓]", "[J]", "[K]"])
        XCTAssertEqual(written("gw"), ["[gw]"])
        XCTAssertEqual(written("⌘S"), ["[⌘S]"])
        XCTAssertEqual(written("- ("), ["[-]", "[(]"])
    }

    func testTheChosenKeyIsDrawnWithEachKeyHeldApart() throws {
        let rows = try control().sections(of: "keys").flatMap(\.rows).compactMap(\.key)
        XCTAssertEqual(rows[0].large.map(\.words), ["⌥", "J"])
        XCTAssertEqual(rows[1].large.map(\.words), ["⌥1", "–", "⌥9"])
        XCTAssertEqual(rows[4].large.map(\.words), ["⇧", "⌘", "W"])
    }

    func testTheKeyboardIsAsDeepAsTheWeeksPressesAndOutlinesTheGroupInFront() throws {
        var control = try control()
        let letters = { (board: KeysBoard) in
            Dictionary(uniqueKeysWithValues: (board.keyboard ?? []).joined().map { ($0.letter, $0) })
        }
        var its = letters(board(control))
        XCTAssertEqual(its.count, 36)
        XCTAssertEqual(its["J"], KeysBoard.Letter(letter: "J", share: 1, isOutlined: true, row: "j"))
        XCTAssertEqual(its["T"], KeysBoard.Letter(letter: "T", share: 0.25, isOutlined: false, row: nil))
        XCTAssertEqual(its["L"]?.row, "p1", "one of another group's is chosen by a click too")
        XCTAssertEqual(board(control).rank, "Your most used")
        _ = press("l", &control)
        its = letters(board(control))
        XCTAssertEqual([its["J"]?.isOutlined, its["L"]?.isOutlined], [false, true])
        XCTAssertEqual(board(control).rank, "Your 3rd most used")
        control.show("keys", filteredBy: "split")
        XCTAssertEqual(board(control).rank, "Your 3rd most used", "among them all, not those found")
        XCTAssertNil(board(try self.control(week: "")).keyboard, "nothing is counted")
    }

    func testHAndLGoBetweenGroupsAndJAndKStayInOne() throws {
        var control = try control()
        let chosen = { (control: MissionControl) in control.chosen(in: "keys")?.id }
        XCTAssertEqual(chosen(control), "j")
        _ = press("j", &control)
        XCTAssertEqual(chosen(control), "n")
        for _ in 0..<9 { _ = press("j", &control) }
        XCTAssertEqual(chosen(control), "mac:⇧⌘W")
        _ = press("l", &control)
        XCTAssertEqual(chosen(control), "p1", "a group's first")
        _ = press("j", &control)
        _ = press("l", &control)
        XCTAssertEqual(chosen(control), "mac:⌘F")
        _ = press("h", &control)
        XCTAssertEqual(chosen(control), "p1")
        _ = control.press(Key(.char("p"), Mods(ctrl: true)))
        XCTAssertEqual(chosen(control), "mac:⇧⌘W", "⌃P goes on into the group before")
        _ = control.press(Key(.char("n"), Mods(ctrl: true)))
        XCTAssertEqual(chosen(control), "p1")
    }

    func testReturnOpensAKeysActionsAndSaysWhereAnAppsOwnIsPressed() throws {
        var control = try control()
        XCTAssertEqual(press("Enter", &control), .itemMenu)
        XCTAssertNil(control.chosen(in: "keys")?.notHere)
        XCTAssertEqual(press("m", &control), .viewMenu)
        let rows = control.sections(of: "keys").flatMap(\.rows)
        XCTAssertEqual(rows.first { $0.id == "m1" }?.notHere, "⌃W J is mission control's: press it there.")
        XCTAssertEqual(rows.first { $0.id == "mac:⌘Q" }?.notHere, "⌘Q is the Mac app's: press it there.")
    }

    func testTheFilterFindsAKeyByItsSymbolsItsWordsAndItsTags() throws {
        func found(_ typed: String) throws -> [String] {
            var control = try control()
            control.show("keys", filteredBy: typed)
            return control.sections(of: "keys").flatMap(\.rows).map(\.id)
        }
        XCTAssertEqual(try found("⌥j"), ["j"])
        XCTAssertEqual(try found("M-j"), ["j"])
        XCTAssertEqual(try found("#panes"), ["p1", "p2"])
        XCTAssertEqual(try found("jump"), ["j"])
        XCTAssertEqual(try found("⌘q"), ["mac:⌘Q"])
        XCTAssertEqual(try found("nothing at all"), [])
        var tabs = try control()
        tabs.show("keys", filteredBy: "⌘t")
        XCTAssertEqual(board(tabs).headings.map(\.title), ["Workspace"], "the tabs' still, the app's alone left")
    }
}
