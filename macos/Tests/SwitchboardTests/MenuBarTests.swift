import AppKit
import SwitchboardKit
import XCTest

@testable import Switchboard

final class MenuBarTests: XCTestCase {
    private func commands(_ tag: String, _ count: Int, hidden: Bool = false) throws -> [Command] {
        let one = { (n: Int) in
            """
            {"name":"\(tag)-\(n)","words":"\(tag) \(n)","menu":"\(tag)","written":"⌘D",
             "key":{"code":{"Char":"d"},"mods":{"shift":false,"alt":true,"ctrl":false}},
             "hidden":\(hidden)}
            """
        }
        let json = "[\((0..<count).map(one).joined(separator: ","))]"
        return try JSONDecoder().decode([Command].self, from: Data(json.utf8))
    }

    private func titles(_ bar: MenuBar) -> [String] { bar.menu.items.map(\.title) }

    func testTheFrontAppsMenuComesAndGoesAndTheRestStays() throws {
        let bar = MenuBar()
        let own = titles(bar)
        XCTAssertEqual(own, ["Switchboard", "Edit", "View", "Window", "Help"])
        let always =
            try commands("tabs", 5) + commands("theme", 1) + commands("help", 2)
            + commands("switchboard", 2)
        bar.show(always, meta: .cmd)
        let usual = ["Switchboard", "Edit", "View", "Tabs", "More", "Window", "Help"]
        XCTAssertEqual(titles(bar), usual)
        let tabs = bar.menu.items[3]
        bar.show(try commands("diff", 4) + always, meta: .cmd)
        XCTAssertEqual(
            titles(bar), ["Switchboard", "Edit", "View", "Diff", "Tabs", "More", "Window", "Help"])
        XCTAssertTrue(bar.menu.items[4] === tabs, "an open menu isn't replaced")
        bar.show(always, meta: .cmd)
        XCTAssertEqual(titles(bar), usual)
        XCTAssertEqual(bar.helpMenu?.items.map(\.title), ["help 0", "help 1"])
        XCTAssertEqual(
            bar.menu.items[0].submenu?.items.map(\.title),
            [
                "About Switchboard", "", "switchboard 0", "switchboard 1", "", "Hide Switchboard",
                "Hide Others", "", "Quit Switchboard",
            ])
        bar.show([], meta: .cmd)
        XCTAssertEqual(titles(bar), own)
    }

    func testAnItemRunsItsCommandAndAHiddenOneIsDisabled() throws {
        let bar = MenuBar()
        var ran: [String] = []
        bar.run = { ran.append($0) }
        let list = try commands("tabs", 4) + commands("github", 4, hidden: true)
        bar.show(list, meta: .cmd)
        let tabs = try XCTUnwrap(bar.menu.item(withTitle: "Tabs")?.submenu)
        XCTAssertEqual(tabs.items[1].keyEquivalent, "d")
        XCTAssertEqual(tabs.items[1].keyEquivalentModifierMask, .command)
        bar.show(list, meta: .option)
        XCTAssertEqual(tabs.items[1].keyEquivalentModifierMask, .option)
        _ = NSApplication.shared.sendAction(
            try XCTUnwrap(tabs.items[1].action), to: tabs.items[1].target, from: tabs.items[1])
        XCTAssertEqual(ran, ["tabs-1"])
        let github = try XCTUnwrap(bar.menu.item(withTitle: "GitHub")?.submenu)
        XCTAssertFalse(github.items[0].isEnabled)
    }
}
