import XCTest

@testable import SwitchboardKit

private func rows(_ texts: [String], from first: Int = 0, wraps: Set<Int> = []) throws -> [Core.Row] {
    try texts.enumerated().map { at, text in
        let cells = String(decoding: try JSONEncoder().encode(text.map(String.init)), as: UTF8.self)
        return try Core.decoder.decode(
            Core.Row.self,
            from: Data(
                """
                {"row":\(first + at),"wraps":\(wraps.contains(at)),"runs":[{"col":0,"cells":\(cells),
                "foreground":null,"background":null,"styles":[],"link":null}]}
                """.utf8))
    }
}

private func json(_ lines: [Core.Row], history: Int, _ rest: String) throws -> Data {
    let lines = String(decoding: try Core.encoder.encode(lines), as: UTF8.self)
    return Data(
        """
        {"pane":1,"history":\(history),"lines":\(lines),"cursor":null,"pictures":[],
        "takes_mouse":false,"wheel_as_arrows":false\(rest)}
        """.utf8)
}

/// A pane 10 columns wide showing these rows, under `history` more.
func paneText(_ texts: [String], history: Int = 0, wraps: Set<Int> = []) throws -> PaneText {
    PaneText(PaneGrid(try grid(texts, history: history, wraps: wraps)))
}

func grid(_ texts: [String], history: Int, wraps: Set<Int> = []) throws -> Core.Grid {
    try Core.decoder.decode(
        Core.Grid.self,
        from: try json(
            try rows(texts, wraps: wraps), history: history, ",\"cols\":10,\"rows\":\(texts.count)"))
}

final class PaneTextTests: XCTestCase {
    func testAChangeKeepsTheRestOfTheScreen() throws {
        var pane = PaneGrid(try grid(["one", "two"], history: 0))
        let change = try Core.decoder.decode(
            Core.GridChange.self, from: try json(try rows(["new"], from: 1, wraps: [0]), history: 4, ""))
        XCTAssertEqual(pane.take(change), IndexSet(integer: 1))
        XCTAssertEqual(pane.cells.rows.map { $0.map(\.text).joined() }, ["one       ", "new       "])
        XCTAssertEqual(pane.wraps, [false, true])
        XCTAssertEqual(pane.history, 4)
    }

    func testASelectionStaysOnItsTextAsItScrollsIntoTheHistory() throws {
        let before = try paneText(["one", "two"], history: 5)
        var selection = Selection(at: .init(row: 5, col: 0), by: .line, in: before)
        selection.extend(to: .init(row: 6, col: 0), in: before)
        var text = before
        text.take(PaneGrid(try grid(["two", "new"], history: 6)))
        XCTAssertFalse(text.differs(from: before, in: selection))
        XCTAssertEqual(text.missing(for: selection), [5..<6])
        // More came as it was asked for.
        text.take(5..<6, try rows(["one"], from: 5), total: 8)
        XCTAssertEqual(text.text(of: selection), "one\ntwo")
        text.take(PaneGrid(try grid(["other", "new"], history: 6)))
        XCTAssertTrue(text.differs(from: before, in: selection))
    }

    func testItScrollsByPartsOfARowAndStaysOnItsRowsAsMoreCome() throws {
        var text = try paneText(["a", "b"], history: 100)
        XCTAssertTrue(text.isLive)
        XCTAssertNil(text.wanted)
        text.move(back: 2.5)
        XCTAssertEqual(text.position, 97.5)
        XCTAssertEqual(text.wanted, 93..<100)
        text.take(PaneGrid(try grid(["b", "c"], history: 101)))
        XCTAssertEqual(text.position, 97.5)
        text.move(back: 1000)
        XCTAssertEqual(text.position, 0)
        text.move(back: -1000)
        XCTAssertTrue(text.isLive)
        text.move(to: 0.5)
        XCTAssertEqual(text.position, 50.5)
        text.reveal(60)
        XCTAssertEqual(text.position, 59)
        text.goLive()
        XCTAssertEqual(text.position, 101)
    }

    func testRowsReadAreKeptUntilTheirNumbersMayHaveChanged() throws {
        var text = try paneText(["a", "b"], history: 10)
        text.move(back: 1)
        let wanted = try XCTUnwrap(text.wanted)
        text.take(wanted, try rows(["old"], from: 9), total: 10)
        XCTAssertNil(text.wanted)
        XCTAssertEqual(text.line(9)?.cells.map(\.text).joined(), "old       ")
        XCTAssertEqual(text.line(10)?.cells.first?.text, "a")
        XCTAssertNil(text.line(12))
        // A full history loses a row for each it gains.
        text.take(PaneGrid(try grid(["b", "c"], history: 10)))
        XCTAssertNotNil(text.wanted)
        XCTAssertEqual(text.renumberings, 1)
        let selection = Selection(at: .init(row: 9, col: 0), by: .line, in: text)
        XCTAssertEqual(text.missing(for: selection), [9..<10], "read again though it is there")
        // Drawn again in place, it has lost none.
        var again = text
        again.take(PaneGrid(try grid(["b", "d"], history: 10)))
        XCTAssertFalse(again.differs(from: text, in: selection))
        again.take(PaneGrid(try grid(["d", "e"], history: 10)))
        XCTAssertTrue(again.differs(from: text, in: selection))
        // One cleared starts again.
        text.take(PaneGrid(try grid(["b", "c"], history: 3)))
        XCTAssertNil(text.line(2))
    }

    func testASelectionCopiesALineTheWidthCutAsOne() throws {
        let text = try paneText(["say a long", "er line   ", "and next"], history: 0, wraps: [0])
        var selection = Selection(at: .init(row: 0, col: 4), by: .character, in: text)
        selection.extend(to: .init(row: 2, col: 2), in: text)
        XCTAssertEqual(text.text(of: selection), "a longer line\nand")
        // Backward, it holds the cell it began on.
        var back = Selection(at: .init(row: 1, col: 1), by: .character, in: text)
        back.extend(to: .init(row: 0, col: 8), in: text)
        XCTAssertEqual(text.text(of: back), "nger")
        XCTAssertEqual(back.cols(in: 0, of: 10), 8..<10)
        XCTAssertNil(back.cols(in: 2, of: 10))
    }

    func testADoubleClickTakesAWordAndATripleOneTheRow() throws {
        let text = try paneText(["cd ~/a (b)", "x"])
        let taken = { (col: Int, unit: Selection.Unit) in
            text.text(of: Selection(at: .init(row: 0, col: col), by: unit, in: text))
        }
        XCTAssertEqual(taken(4, .word), "~/a")
        XCTAssertEqual(taken(8, .word), "b")
        XCTAssertEqual(taken(4, .line), "cd ~/a (b)")
    }

    func testTheRowsOfASelectionNotReadAreAskedFor() throws {
        var text = try paneText(["a", "b"], history: 2500)
        var selection = Selection(at: .init(row: 2501, col: 0), by: .character, in: text)
        XCTAssertEqual(text.missing(for: selection), [])
        selection.extend(to: .init(row: 400, col: 0), in: text)
        XCTAssertEqual(text.missing(for: selection), [400..<1400, 1400..<2400, 2400..<2500])
        for rows in text.missing(for: selection) { text.take(rows, [], total: 2500) }
        XCTAssertEqual(text.missing(for: selection), [])
    }

    func testAWrittenAddressIsALinkOverTheRowsItWraps() throws {
        let text = try paneText(["https://ex", "ample.com ", "main.rs"])
        XCTAssertEqual(text.link(at: .init(row: 0, col: 3)), "https://example.com")
        XCTAssertEqual(text.link(at: .init(row: 1, col: 3)), "https://example.com")
        XCTAssertNil(text.link(at: .init(row: 1, col: 9)))
        XCTAssertNil(text.link(at: .init(row: 2, col: 2)))
    }

    func testCopyModeSelectsByTheKeyboard() throws {
        let text = try paneText(["one two", "three"], history: 0)
        var mode = CopyMode(in: text)
        let press = { (keys: String) in
            keys.unicodeScalars.map { mode.press(Key(.char($0)), in: text) }.last
        }
        XCTAssertEqual(press("gvj$"), .moved)
        XCTAssertEqual(text.text(of: try XCTUnwrap(mode.selection(in: text))), "one two\nthree")
        XCTAssertEqual(press("vk0V"), .moved)
        XCTAssertEqual(text.text(of: try XCTUnwrap(mode.selection(in: text))), "one two")
        XCTAssertEqual(press("y"), .copy)
        XCTAssertEqual(press("z"), .nothing)
        XCTAssertEqual(mode.press(Key(.named("Esc")), in: text), .moved, "what is selected first")
        XCTAssertEqual(mode.press(Key(.named("Esc")), in: text), .leave)
        XCTAssertEqual(press("y"), .nothing, "nothing to copy")
    }

    func testCopyModeMovesByWordsAndSelectsARectangle() throws {
        let text = try paneText(["ab cd.ef", "  gh", "ij kl"], history: 0)
        var mode = CopyMode(in: text)
        let at = { (keys: String) in
            keys.unicodeScalars.forEach { _ = mode.press(Key(.char($0)), in: text) }
            return mode.cursor
        }
        XCTAssertEqual(at("g0w"), .init(row: 0, col: 3))
        XCTAssertEqual(at("w"), .init(row: 0, col: 5))
        XCTAssertEqual(at("ww"), .init(row: 1, col: 2))
        XCTAssertEqual(at("b"), .init(row: 0, col: 6))
        XCTAssertEqual(at("B"), .init(row: 0, col: 3))
        XCTAssertEqual(at("E"), .init(row: 0, col: 7))
        XCTAssertEqual(at("0e"), .init(row: 0, col: 1))
        XCTAssertEqual(at("j^"), .init(row: 1, col: 2))
        XCTAssertEqual(at("L"), .init(row: 2, col: 2))
        XCTAssertEqual(at("H0"), .init(row: 0, col: 0))
        _ = mode.press(Key(.char("v"), Mods(ctrl: true)), in: text)
        XCTAssertEqual(at("Gl"), .init(row: 2, col: 1))
        XCTAssertEqual(text.text(of: try XCTUnwrap(mode.selection(in: text))), "ab\n\nij")
    }

    func testCopyModeSearchesEitherWayRoundTheEnds() throws {
        let text = try paneText(["Error one", "fine", "an error", "of a wrap", "ped word"], history: 0, wraps: [3])
        var mode = CopyMode(in: text)
        let look = { (keys: String) in
            var last = CopyMode.Does.nothing
            for scalar in keys.unicodeScalars { last = mode.press(Key(.char(scalar)), in: text) }
            if keys.count > 1 { last = mode.press(Key(.named("Enter")), in: text) }
            guard case .search(let pattern, let isDown) = last else { return XCTFail("\(last)") }
            mode.search(pattern, isDown: isDown, in: text)
        }
        _ = mode.press(Key(.char("g")), in: text)
        look("/err")
        XCTAssertEqual(mode.cursor, .init(row: 2, col: 3))
        look("n")
        XCTAssertEqual(mode.cursor, .init(row: 0, col: 0), "round the end")
        look("N")
        XCTAssertEqual(mode.cursor, .init(row: 2, col: 3))
        look("?Err")
        XCTAssertEqual(mode.cursor, .init(row: 0, col: 0), "a capital makes case count")
        look("/wrap *ped")
        XCTAssertEqual(mode.cursor, .init(row: 3, col: 5), "over rows the width cut")
        _ = mode.press(Key(.char("/")), in: text)
        XCTAssertTrue(mode.paste("fine"))
        XCTAssertEqual(mode.press(Key(.named("Enter")), in: text), .search("fine", isDown: true))
        XCTAssertFalse(mode.paste("fine"), "with nothing asked")
        look("/absent")
        XCTAssertEqual(mode.line, "Pattern not found: absent")
        XCTAssertEqual(mode.cursor, .init(row: 3, col: 5))

        let found = try XCTUnwrap(CopyMode(on: "error", in: text)?.selection(in: text))
        XCTAssertEqual(text.text(of: found), "error")
        XCTAssertNil(CopyMode(on: "absent", in: text))
    }
}
