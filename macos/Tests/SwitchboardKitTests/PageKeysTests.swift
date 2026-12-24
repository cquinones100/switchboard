import XCTest

@testable import SwitchboardKit

final class PageKeysTests: XCTestCase {
    private let ctrl = Mods(ctrl: true)

    private func act(_ key: Key, isTyping: Bool, hasChosen: Bool = false, hasFound: Bool = true) -> PageKeys.Act? {
        var keys = PageKeys()
        keys.hasFound = hasFound
        return keys.press(key).act(isTyping: isTyping, hasChosen: hasChosen)
    }

    func testVimiumsKeysAreTheViewsUntilAFieldIsTypedIn() {
        let its: [(Key, PageKeys.Act)] = [
            (Key(.char("j")), .scroll(isDown: true)), (Key(.char("k")), .scroll(isDown: false)),
            (Key(.char("d"), ctrl), .scrollHalf(isDown: true)), (Key(.char("u"), ctrl), .scrollHalf(isDown: false)),
            (Key(.char("G")), .scrollToEnd(isBottom: true)), (Key(.char("H")), .back), (Key(.char("L")), .forward),
            (Key(.char("r")), .reload), (Key(.char("/")), .find), (Key(.char("f")), .hints),
            (Key(.char("n")), .findAgain(isBack: false)), (Key(.char("N")), .findAgain(isBack: true)),
        ]
        for (key, what) in its {
            XCTAssertEqual(act(key, isTyping: false), what, "\(key)")
            XCTAssertNil(act(key, isTyping: true), "\(key)")
        }
        XCTAssertNil(act(Key(.char("n")), isTyping: false, hasFound: false), "nothing was found")
        for key in [Key(.char("x")), Key(.named("Tab")), Key(.named("Esc")), Key(.char("a"), ctrl)] {
            XCTAssertNil(act(key, isTyping: false), "\(key)")
        }
    }

    func testTheViewsOwnKeysAreItsWhateverIsTypedIn() {
        let alt = Mods(alt: true)
        let its: [(Key, PageKeys.Act)] = [
            (Key(.char("="), ctrl), .zoom(.larger)), (Key(.char("+"), ctrl), .zoom(.larger)),
            (Key(.char("-"), ctrl), .zoom(.smaller)), (Key(.char("0"), ctrl), .zoom(.usual)),
            (Key(.char("l"), ctrl), .editAddress), (Key(.function(6)), .buttons), (Key(.char(";"), alt), .hints),
            (Key(.char("["), alt), .back), (Key(.char("]"), alt), .forward), (Key(.named("Esc"), alt), .close),
        ]
        for (key, what) in its {
            var keys = PageKeys()
            XCTAssertEqual(keys.press(key), .act(what), "\(key)")
        }
        for key in [Key(.char("g"), alt), Key(.named("Left"), alt), Key(.char("1"), alt), Key(.char("p"), alt)] {
            XCTAssertNil(act(key, isTyping: false), "\(key)")
        }
    }

    func testTheTopTakesTwo() {
        var keys = PageKeys()
        let g = Key(.char("g"))
        XCTAssertEqual(keys.press(g), .unlessTyping(.wait))
        XCTAssertEqual(keys.press(g), .unlessTyping(.scrollToEnd(isBottom: false)))
        XCTAssertEqual(keys.press(g), .unlessTyping(.wait))
        XCTAssertEqual(keys.press(Key(.char("x"))), .pages)
        XCTAssertEqual(keys.press(g), .unlessTyping(.wait))
    }

    func testWhatIsChosenIsCopied() {
        let (y, c) = (Key(.char("y")), Key(.char("c"), ctrl))
        XCTAssertEqual(act(y, isTyping: false, hasChosen: true), .copy)
        XCTAssertEqual(act(c, isTyping: false, hasChosen: true), .copy)
        XCTAssertNil(act(y, isTyping: true, hasChosen: true))
        XCTAssertEqual(act(c, isTyping: true, hasChosen: true), .copy)
        XCTAssertNil(act(y, isTyping: false))
        XCTAssertNil(act(c, isTyping: false))
    }

    func testLabelsAreOfOneLengthAndTypedToClick() throws {
        XCTAssertEqual(PageHints.labels(3), ["s", "a", "d"])
        XCTAssertTrue(PageHints.labels(14).allSatisfy { $0.count == 1 })
        let many = PageHints.labels(20)
        XCTAssertTrue(many.allSatisfy { $0.count == 2 })
        XCTAssertEqual(Set(many).count, 20)

        let places = (0..<20).map { (click: CGPoint(x: $0, y: 1), corner: CGPoint(x: $0, y: 0)) }
        var hints = try XCTUnwrap(PageHints(places))
        let its = hints.left[15]
        let letters = its.label.unicodeScalars.map { Key(.char($0)) }
        XCTAssertEqual(hints.press(letters[0]), .narrowed)
        XCTAssertTrue(hints.left.count < 20 && hints.left.contains(its))
        XCTAssertEqual(hints.press(Key(.named("Backspace"))), .narrowed)
        XCTAssertEqual(hints.left.count, 20)
        XCTAssertEqual(hints.press(Key(.named("Backspace"))), .nothing)
        XCTAssertEqual(hints.press(letters[0]), .narrowed)
        XCTAssertEqual(hints.press(letters[1]), .click(its.click))
        hints = try XCTUnwrap(PageHints(places))
        XCTAssertEqual(hints.press(Key(.named("Esc"))), .gone)
        XCTAssertEqual(hints.press(Key(.char("z"))), .gone)
        XCTAssertNil(PageHints([]))
    }
}

final class SiteZoomsTests: XCTestCase {
    func testASitesZoomIsKeptByItsHostAsTheTerminalsAre() throws {
        let folder = URL.temporaryDirectory.appending(path: "zooms-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let zooms = SiteZooms(in: folder)
        let url = { (text: String) in URL(string: text) }
        XCTAssertEqual(zooms.zoom(of: url("https://github.com/a")), 100)
        try zooms.keep(125, of: url("https://GitHub.com/a"))
        try zooms.keep(50, of: url("http://localhost:3000/"))
        XCTAssertEqual(zooms.zoom(of: url("https://github.com/b?c#d")), 125)
        XCTAssertEqual(zooms.zoom(of: url("http://localhost:4000/x")), 50)
        XCTAssertEqual(zooms.zoom(of: url("https://example.com/")), 100)
        XCTAssertEqual(zooms.zoom(of: url("about:blank")), 100)
        try zooms.keep(100, of: url("https://github.com/"))
        let kept = try JSONDecoder().decode([String: Int].self, from: Data(contentsOf: zooms.file))
        XCTAssertEqual(kept, ["localhost": 50])

        try Data(#"{"github.com": 9000}"#.utf8).write(to: zooms.file)
        XCTAssertEqual(zooms.zoom(of: url("https://github.com/")), 100)
        // One that can't be read isn't written over.
        try Data(#"{"example.com": 125,, }"#.utf8).write(to: zooms.file)
        XCTAssertThrowsError(try zooms.keep(50, of: url("https://github.com/")))
        XCTAssertTrue(try String(contentsOf: zooms.file, encoding: .utf8).contains("125"))
        XCTAssertEqual(SiteZooms.site(url("http://[::1]:3000/")), "[::1]")
    }

    func testItGoesByChromesSteps() {
        XCTAssertEqual(SiteZooms.zoom(100, .larger), 110)
        XCTAssertEqual(SiteZooms.zoom(95, .smaller), 90)
        XCTAssertEqual(SiteZooms.zoom(500, .larger), 500)
        XCTAssertEqual(SiteZooms.zoom(25, .smaller), 25)
        XCTAssertEqual(SiteZooms.zoom(300, .usual), 100)
    }
}
