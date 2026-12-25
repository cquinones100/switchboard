import AppKit
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

final class MenuBarTests: XCTestCase {
    private func commands(_ tag: String, _ count: Int, hidden: Bool = false) throws -> [Command] {
        let one = { (n: Int) in
            """
            {"name":"\(tag)-\(n)","words":"\(tag) \(n)","menu":"\(tag)","written":"⌘D",
             "key":{"code":{"Char":"d"},"mods":{"shift":false,"alt":true,"ctrl":false}},
             "hidden":\(hidden),"detail":"","tags":[],"actions":[],"own":false,"in_app":null}
            """
        }
        let json = "[\((0..<count).map(one).joined(separator: ","))]"
        return try JSONDecoder().decode([Command].self, from: Data(json.utf8))
    }

    /// The server's table, with Cmd a binding on each of `bound`.
    private func keys(_ meta: String, bound: String = "") throws -> KeyTable {
        let key = { (c: Character) in
            #"{"code":{"Char":"\#(c)"},"mods":{"shift":false,"alt":true,"ctrl":false}}"#
        }
        let pairs = bound.map { "[\(key($0)),\(key($0))]" }.joined(separator: ",")
        let json = #"{"meta":"\#(meta)","kept":[\#(key("w"))],"bound":[\#(pairs)],"edges":[],"plain":[],"palette":{"key":\#(key("p")),"written":"⌥P"},"starts":[\#(key("b"))],"alone":[],"tabs":[]}"#
        return try JSONDecoder().decode(KeyTable.self, from: Data(json.utf8))
    }

    /// As the server lists them with Option.
    private func everyMacs() throws -> [Command] {
        let one = { (name: String, key: String, written: String) in
            #"{"name":"\#(name)","words":"\#(name)","menu":"tabs","key":\#(key),"written":"\#(written)","hidden":false,"detail":"","tags":[],"actions":[],"own":false,"in_app":null}"#
        }
        let n = #"{"code":{"Char":"n"},"mods":{"shift":false,"alt":true,"ctrl":false}}"#
        let f = #"{"code":{"Char":"F"},"mods":{"shift":false,"alt":true,"ctrl":false}}"#
        let all = [
            one("close-tab", "null", "⌥B &"), one("new-claude-tab", n, "⌥N"),
            one("search-everything", f, "⌥⇧F"), one("settings", "null", ""),
        ]
        return try JSONDecoder().decode(
            [Command].self, from: Data("[\(all.joined(separator: ","))]".utf8))
    }

    /// The items of a menu that show, each with its key.
    private func shown(_ bar: MenuBar, _ menu: String) throws -> [String] {
        let items = try XCTUnwrap(bar.menu.item(withTitle: menu)?.submenu).items
        return items.filter { !$0.isHidden }.map { item in
            let held = item.keyEquivalentModifierMask
            let marks = [(NSEvent.ModifierFlags.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
                .filter { held.contains($0.0) }.map(\.1).joined()
            return item.keyEquivalent.isEmpty
                ? item.title : "\(item.title) | \(marks)\(item.keyEquivalent)"
        }
    }

    func testTheKeysViewListsEveryKeyOfTheAppsMenus() throws {
        let bar = MenuBar()
        bar.isWorkspaceInFront = true
        bar.show(try everyMacs(), keys: try keys("option"))
        let its = [(NSEvent.ModifierFlags.option, "⌥"), (.shift, "⇧"), (.command, "⌘")]
        let items = bar.menu.items.flatMap { $0.submenu?.items ?? [] }
        let written = items.filter { !$0.keyEquivalent.isEmpty && $0.keyEquivalentModifierMask.contains(.command) }
            .map { item in
                its.filter { item.keyEquivalentModifierMask.contains($0.0) }.map(\.1).joined()
                    + item.keyEquivalent.uppercased()
            }
        XCTAssertEqual(Set(written), Set(KeyRow.ofTheApp(nil).map(\.row.written)))
    }

    func testTheMacsKeysAreTheCommandsWithTheirOwnWrittenBeside() throws {
        let bar = MenuBar()
        bar.isWorkspaceInFront = true
        XCTAssertEqual(
            try shown(bar, "Window"), ["Minimize | ⌘m", "Close | ⌘w", "Close Window | ⇧⌘w"],
            "no server runs")
        bar.show(try everyMacs(), keys: try keys("option"))
        let tabs = [
            "close-tab  ⌥B & | ⌘w", "new-claude-tab  ⌥N | ⌘t", "search-everything  ⌥⇧F | ⌘f",
            "settings | ⌘,",
        ]
        XCTAssertEqual(try shown(bar, "Tabs"), tabs)
        XCTAssertEqual(try shown(bar, "Window"), ["Minimize | ⌘m", "Close Window | ⇧⌘w"])
        // Another window has the keys, then the workspace's again.
        bar.isWorkspaceInFront = false
        XCTAssertEqual(try shown(bar, "Tabs").first, "close-tab  ⌥B &")
        XCTAssertEqual(try shown(bar, "Window")[1], "Close | ⌘w")
        bar.isWorkspaceInFront = true
        XCTAssertEqual(try shown(bar, "Tabs"), tabs)
        bar.show([], keys: nil)
        XCTAssertEqual(try shown(bar, "Window")[1], "Close | ⌘w")
        var closed = 0
        bar.closeView = {
            closed += 1
            return true
        }
        let window = try XCTUnwrap(bar.menu.item(withTitle: "Window")?.submenu)
        window.update()
        let close = window.indexOfItem(withTitle: "Close")
        XCTAssertEqual(window.item(at: close)?.isEnabled, true)
        window.performActionForItem(at: close)
        XCTAssertEqual(closed, 1, "mission control goes before the window")
    }

    func testWithCmdABindingKeepsItsKey() throws {
        let bar = MenuBar()
        bar.isWorkspaceInFront = true
        bar.show(try everyMacs(), keys: try keys("cmd", bound: "tfW"))
        XCTAssertEqual(
            try shown(bar, "Tabs"),
            [
                "close-tab  ⌥B & | ⌘w", "new-claude-tab | ⌘n", "search-everything | ⇧⌘f",
                "settings | ⌘,",
            ])
        XCTAssertEqual(try shown(bar, "Window"), ["Minimize | ⌘m", "Close Window"])
        // Unbound, with the server listing the same commands.
        bar.show(keys: try keys("cmd", bound: "f"))
        XCTAssertEqual(try shown(bar, "Tabs")[1], "new-claude-tab  ⌥N | ⌘t")
        XCTAssertEqual(try shown(bar, "Window"), ["Minimize | ⌘m", "Close Window | ⇧⌘w"])
    }

    private func titles(_ bar: MenuBar) -> [String] { bar.menu.items.map(\.title) }

    func testTheFrontAppsMenuComesAndGoesAndTheRestStays() throws {
        let bar = MenuBar()
        let own = titles(bar)
        XCTAssertEqual(own, ["Switchboard", "Edit", "View", "Window", "Help"])
        let always =
            try commands("tabs", 5) + commands("theme", 1) + commands("help", 2)
            + commands("switchboard", 2)
        bar.show(always, keys: try keys("cmd"))
        let usual = ["Switchboard", "Edit", "View", "Tabs", "More", "Window", "Help"]
        XCTAssertEqual(titles(bar), usual)
        let tabs = bar.menu.items[3]
        bar.show(try commands("diff", 4) + always, keys: try keys("cmd"))
        XCTAssertEqual(
            titles(bar), ["Switchboard", "Edit", "View", "Diff", "Tabs", "More", "Window", "Help"])
        XCTAssertTrue(bar.menu.items[4] === tabs, "an open menu isn't replaced")
        bar.show(always, keys: try keys("cmd"))
        XCTAssertEqual(titles(bar), usual)
        XCTAssertEqual(bar.helpMenu?.items.map(\.title), ["help 0", "help 1"])
        XCTAssertEqual(
            bar.menu.items[0].submenu?.items.map(\.title),
            [
                "About Switchboard", "", "switchboard 0", "switchboard 1", "", "Hide Switchboard",
                "Hide Others", "", "Quit Switchboard",
            ])
        bar.show([], keys: try keys("cmd"))
        XCTAssertEqual(titles(bar), own)
    }

    func testAnItemRunsItsCommandAndAHiddenOneIsDisabled() throws {
        let bar = MenuBar()
        var ran: [String] = []
        bar.run = { ran.append($0) }
        let list = try commands("tabs", 4) + commands("github", 4, hidden: true)
        bar.show(list, keys: try keys("cmd"))
        let tabs = try XCTUnwrap(bar.menu.item(withTitle: "Tabs")?.submenu)
        XCTAssertEqual(tabs.items[1].keyEquivalent, "d")
        XCTAssertEqual(tabs.items[1].keyEquivalentModifierMask, .command)
        bar.show(list, keys: try keys("option"))
        XCTAssertEqual(tabs.items[1].keyEquivalentModifierMask, .option)
        _ = NSApplication.shared.sendAction(
            try XCTUnwrap(tabs.items[1].action), to: tabs.items[1].target, from: tabs.items[1])
        XCTAssertEqual(ran, ["tabs-1"])
        let github = try XCTUnwrap(bar.menu.item(withTitle: "GitHub")?.submenu)
        XCTAssertFalse(github.items[0].isEnabled)
    }
}
