import XCTest

@testable import SwitchboardKit

final class VimLineTests: XCTestCase {
    /// The line in Normal mode, on its last character.
    private func line(_ text: String) -> VimLine {
        var line = VimLine(text)
        line.leaveInsert(text, cursor: text.utf16.count)
        return line
    }

    @discardableResult
    private func press(_ keys: String, _ line: inout VimLine) -> VimLine.Does {
        var does = VimLine.Does.nothing
        for scalar in keys.unicodeScalars {
            does = line.press(scalar == "\u{1B}" ? Key(.named("Esc")) : Key(.char(scalar)))
        }
        return does
    }

    /// What the text field types where the line says.
    private func type(_ text: String, _ line: inout VimLine) {
        XCTAssertEqual(line.mode, .insert)
        let now = (line.string as NSString).replacingCharacters(in: line.selection, with: text)
        line.leaveInsert(now, cursor: line.selection.location + text.utf16.count)
    }

    private func after(_ keys: String, _ text: String) -> String {
        var line = line(text)
        press(keys, &line)
        return line.string
    }

    func testTheWholeAddressOrAWordIsReplaced() {
        var its = line("https://example.com/a")
        press("cc", &its)
        XCTAssertEqual(its.string, "")
        type("docs.rs", &its)
        XCTAssertEqual(its.string, "docs.rs")
        press("0cw", &its)
        type("crates", &its)
        XCTAssertEqual(its.string, "crates.rs")
        press("u", &its)
        XCTAssertEqual(its.string, "docs.rs")
        press("u", &its)
        XCTAssertEqual(its.string, "https://example.com/a")
        _ = its.press(Key(.char("r"), Mods(ctrl: true)))
        XCTAssertEqual(its.string, "docs.rs")
        press("ciw", &its)
        type("com", &its)
        XCTAssertEqual(its.string, "docs.com")
    }

    func testOperatorsTakeMotionsAndCounts() {
        XCTAssertEqual(after("0dw", "one two three"), "two three")
        XCTAssertEqual(after("02dw", "one two three"), "three")
        XCTAssertEqual(after("0d2w", "one two three"), "three")
        XCTAssertEqual(after("0wD", "one two three"), "one ")
        XCTAssertEqual(after("bdaw", "one two three"), "one two")
        XCTAssertEqual(after("0df:", "http://a"), "//a")
        XCTAssertEqual(after("0dt:", "http://a"), "://a")
        XCTAssertEqual(after("0f/;D", "a/b/c"), "a/b")
        XCTAssertEqual(after("db", "one two"), "one o")
        XCTAssertEqual(after("0de", "one two"), " two")
        XCTAssertEqual(after("d$", "abc"), "ab")
        XCTAssertEqual(after("0x3x", "abcdef"), "ef")
        XCTAssertEqual(after("0rZ~", "abc"), "zbc")
        XCTAssertEqual(after("0xp", "abc"), "bac")
        XCTAssertEqual(after("dfz", "abc"), "abc", "nothing found")
        XCTAssertEqual(after("0999999999999999999999x", "abc"), "")
        for keys in ["x", "dd", "dw", "cw", "ciw", "~", "p", "vd", "u", "e", "b", "$", "rx", ";"] {
            XCTAssertEqual(after(keys, ""), "", keys)
        }
    }

    func testVisualModeChoosesAndWhatIsCutIsTheClipboards() {
        var its = line("https://example.com/a")
        press("0vt:", &its)
        XCTAssertEqual(its.mode, .visual)
        XCTAssertEqual(its.selection, NSRange(location: 0, length: 5))
        press("y", &its)
        XCTAssertEqual(its.register, "https")
        its.register = "http\n"
        press("0viwp", &its)
        XCTAssertEqual(its.string, "http://example.com/a")
        XCTAssertEqual(its.register, "http\n", "to put again")
        press("V", &its)
        XCTAssertEqual(its.selection.length, 20)
        press("d", &its)
        XCTAssertEqual(its.string, "")
    }

    func testEscLeavesOnlyWithNothingAsked() {
        var its = line("abc")
        XCTAssertEqual(press("d\u{1B}", &its), .moved)
        XCTAssertEqual(press("v\u{1B}", &its), .moved)
        XCTAssertEqual(press("\u{1B}", &its), .leave)
        XCTAssertEqual(its.string, "abc")
    }

    func testAKeyThatTypesNothingEndsWhatWaitsForALetter() {
        var its = line("https")
        for (waits, key) in [("0r", "Left"), ("0r", "Delete"), ("0df", "Backspace")] {
            press(waits, &its)
            XCTAssertEqual(its.press(Key(.named(key), Mods())), .moved)
            XCTAssertEqual(its.string, "https")
        }
        press("x", &its)
        XCTAssertEqual(its.string, "ttps")
    }

    func testAPasteOverTheCursorGoesBeforeIt() {
        var its = line("abc")
        its.took("abXYZ")
        XCTAssertEqual(its.string, "abXYZc")
        press("u", &its)
        XCTAssertEqual(its.string, "abc")
    }

    func testPlacesAreAsAppKitCountsThem() {
        var its = line("a😀b")
        press("h", &its)
        XCTAssertEqual(its.selection, NSRange(location: 1, length: 2))
        its.go(to: 3)
        XCTAssertEqual(its.selection, NSRange(location: 3, length: 1))
    }
}
