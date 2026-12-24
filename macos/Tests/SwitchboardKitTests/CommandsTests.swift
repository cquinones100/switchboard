import XCTest

@testable import SwitchboardKit

final class CommandsTests: XCTestCase {
    private func command(_ name: String, _ menu: String) -> Command {
        Command(
            name: name, words: name, menu: menu, key: nil, written: "", hidden: false, detail: "",
            tags: [menu], actions: [], own: false, inApp: nil)
    }

    func testACommandIsReadAndItsKeyWrittenWhereAMenuCantShowIt() throws {
        let json = #"""
            {"Native":{"Commands":[
              {"name":"diff","words":"Open the diff","menu":"git","key":{"code":{"Char":"d"},
               "mods":{"shift":false,"alt":true,"ctrl":false}},"written":"⌘D","hidden":false,
               "detail":"","tags":["git"],"actions":[],"own":false,"in_app":null},
              {"name":"detach","words":"Detach","menu":"session","key":null,"written":"⌘B D",
               "hidden":true,"detail":"","tags":["session"],"actions":[],"own":true,
               "in_app":null}]}}
            """#
        guard case .commands(let list) = try Frames.decode(tag: 2, payload: Data(json.utf8)) else {
            return XCTFail("not the commands")
        }
        XCTAssertEqual(list.map(\.title), ["Open the diff", "Detach  ⌘B D"])
        XCTAssertEqual(list[0].key, Key(.char("d"), Mods(alt: true)))
        XCTAssertEqual(list.map(\.hidden), [false, true])
    }

    func testATagWithFewCommandsIsInMore() {
        let tabs = (0..<4).map { command("tab-\($0)", "tabs") }
        let git = (0..<5).map { command("git-\($0)", "github") }
        let menus = CommandMenus(
            tabs + git + [
                command("a", "theme"), command("b", "aws"), command("c", "help"),
                command("d", "switchboard"),
            ])
        XCTAssertEqual(menus.bar.map(\.title), ["GitHub", "Tabs"])
        XCTAssertEqual(menus.bar[1].commands, tabs)
        XCTAssertEqual(menus.more.map(\.title), ["AWS", "Theme"])
        XCTAssertEqual(menus.help.map(\.name), ["c"])
        XCTAssertEqual(menus.app.map(\.name), ["d"])
    }

    func testKeysNamedInWordsAreInTheMacsMarksAsTheyArePressed() throws {
        let table = try JSONDecoder().decode(
            KeyTable.self,
            from: JSONEncoder().encode(
                Sample(bound: [[Key(.char("c"), Mods(alt: true, ctrl: true)), Key(.char("c"), Mods(alt: true))]])))
        let marked = { KeyTable.marking(table, in: $0) }
        let asInATerminal = try JSONDecoder().decode(
            KeyTable.self, from: JSONEncoder().encode(Sample(meta: "option", bound: [])))
        XCTAssertEqual(
            KeyTable.marking(asInATerminal, in: "M-c, C-M-u or M-N"), "⌥C, ⌃⌥U or ⌥⇧N")
        XCTAssertEqual(marked("M-c or M-d, then M-N"), "⌃⌘C or ⌘D, then ⇧⌘N")
        XCTAssertEqual(marked("C-M-u, M-Space and M-["), "⌃⌘U, ⌘Space and ⌘[")
        XCTAssertEqual(marked("XM-b and C-l"), "XM-b and C-l")
        XCTAssertEqual(marked("M-F4, M-PPage or M-1-9"), "⌘F4, ⌘⇞ or ⌘1-9")
        XCTAssertEqual(marked("An M-series Mac, an M-dash"), "An M-series Mac, an M-dash")
    }

    private struct Sample: Encodable {
        var meta = "cmd"
        var kept: [Key] = []
        let bound: [[Key]]
        let edges: [String] = []
        let palette = ["written": ""]
        let plain: [Key] = []
        let starts = [Key(.char("b"), Mods(alt: true))]
        let alone: [Key] = []
        let tabs: [[String: String]] = []
    }
}
