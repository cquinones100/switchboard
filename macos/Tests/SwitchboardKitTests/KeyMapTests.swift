import AppKit
import XCTest

@testable import SwitchboardKit

final class KeyMapTests: XCTestCase {
    /// As the server sends the defaults, cut short.
    private func table(_ meta: String) throws -> KeyTable {
        let json = """
            {"meta":"\(meta)","kept":[\(key(#"{"Char":"c"}"#, "alt")),\(key(#"{"Char":" "}"#, "alt"))],
             "bound":[[\(key(#"{"Char":"c"}"#, "alt", "ctrl")),\(key(#"{"Char":"c"}"#, "alt"))],
              [\(key(#"{"Char":" "}"#, "alt", "ctrl", "shift")),\(key(#"{"Char":" "}"#, "alt"))],
              [\(key(#"{"Char":"d"}"#, "alt")),\(key(#"{"Char":"d"}"#, "alt"))],
              [\(key(#"{"Char":"="}"#, "alt")),\(key(#"{"Char":"="}"#, "alt"))],
              [\(key(#""BackTab""#, "alt", "ctrl")),\(key(#"{"F":10}"#, "ctrl"))]],
             "edges":[],"plain":[],"palette":{"key":\(key(#"{"Char":"c"}"#, "alt", "ctrl")),"written":"⌃⌘C"},"starts":[\(key(#"{"Char":"b"}"#, "alt"))],"alone":[],"tabs":[]}
            """
        return try JSONDecoder().decode(KeyTable.self, from: Data(json.utf8))
    }

    func testThePalettesKeyIsKnownAsItIsPressed() throws {
        XCTAssertTrue(try table("cmd").opensPalette(press(8, "c", [.command, .control])))
        XCTAssertFalse(try table("cmd").opensPalette(press(2, "d", .command)))
        XCTAssertFalse(try table("cmd").opensPalette(.text))
    }

    private func key(_ code: String, _ held: String...) -> String {
        let mods = ["shift", "alt", "ctrl"].map { "\"\($0)\":\(held.contains($0))" }
        return "{\"code\":\(code),\"mods\":{\(mods.joined(separator: ","))}}"
    }

    private func press(
        _ code: UInt16, _ typed: String, _ flags: NSEvent.ModifierFlags = [], isEasy: Bool = false,
        meta: String = "cmd"
    ) throws -> KeyMap.Press {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                keyCode: code))
        return KeyMap.press(for: event, keys: try table(meta), isEasy: isEasy)
    }

    private let cmd = Mods(alt: true)

    func testAKeyThatTypesIsTheTextInputsAndTheRestGoByName() throws {
        XCTAssertEqual(try press(0, "a"), .text)
        XCTAssertEqual(try press(36, "\r", .shift), .key(Key(.named("Enter"), Mods(shift: true))))
        XCTAssertEqual(try press(48, "\u{19}", .shift), .key(Key(.named("Tab"), Mods(shift: true))))
        XCTAssertEqual(try press(122, "\u{F704}"), .key(Key(.function(1))))
        XCTAssertEqual(try press(0, "\u{1}", .control), .key(Key(.char("a"), Mods(ctrl: true))))
    }

    func testOptionTypesAndItsOtherKeysAreTheProgramsAlone() throws {
        XCTAssertEqual(try press(14, "´", .option), .text)
        XCTAssertEqual(try press(51, "\u{7F}", .option), .program(Key(.named("Backspace"), cmd)))
        XCTAssertEqual(try press(123, "\u{F702}", .option), .program(Key(.char("b"), cmd)))
        XCTAssertEqual(try press(124, "\u{F703}", .option), .program(Key(.char("f"), cmd)))
        XCTAssertEqual(try press(126, "\u{F700}", .option), .program(Key(.named("Up"), cmd)))
    }

    func testCmdIsTheServersAltButForTheKeysTheMacKeeps() throws {
        XCTAssertEqual(try press(2, "d", .command), .key(Key(.char("d"), cmd)))
        XCTAssertEqual(try press(123, "\u{F702}", .command), .key(Key(.named("Left"), cmd)))
        XCTAssertEqual(try press(8, "c", .command), .mac)
        XCTAssertEqual(try press(8, "c", [.command, .control]), .key(Key(.char("c"), cmd)))
        XCTAssertEqual(
            try press(49, " ", [.command, .control, .shift]), .key(Key(.char(" "), cmd)))
        XCTAssertEqual(
            try press(48, "\t", [.command, .control, .shift]),
            .key(Key(.function(10), Mods(ctrl: true))))
        XCTAssertEqual(try press(2, "d", [.command, .option]), .mac)
        // The text's size, unless a binding has the key.
        XCTAssertEqual(try press(29, "0", .command), .mac)
        XCTAssertEqual(try press(24, "=", .command), .key(Key(.char("="), cmd)))
        // So the Mac's keys for commands, and the window's closing.
        XCTAssertEqual(try press(43, ",", .command), .mac)
        XCTAssertEqual(try press(17, "t", .command), .mac)
        XCTAssertEqual(try press(13, "w", [.command, .shift]), .mac)
        XCTAssertEqual(
            try press(43, ",", [.command, .control]),
            .key(Key(.char(","), Mods(alt: true, ctrl: true))))
    }

    func testOptionIsTheServersAltWhileItIsTheMKey() throws {
        let option = { (code: UInt16, typed: String, flags: NSEvent.ModifierFlags) in
            try self.press(code, typed, flags, meta: "option")
        }
        XCTAssertEqual(try option(38, "j", .option), .key(Key(.char("j"), cmd)))
        XCTAssertEqual(try option(13, "w", .option), .key(Key(.char("w"), cmd)))
        XCTAssertEqual(try option(49, " ", .option), .key(Key(.char(" "), cmd)))
        XCTAssertEqual(try option(123, "\u{F702}", .option), .key(Key(.named("Left"), cmd)))
        XCTAssertEqual(try option(36, "\r", .option), .key(Key(.named("Enter"), cmd)))
        XCTAssertEqual(
            try option(8, "c", [.option, .control]), .key(Key(.char("c"), Mods(alt: true, ctrl: true))))
        XCTAssertEqual(try option(0, "a", []), .text)
        // Every Cmd key is the Mac's, but easy mode's.
        for (code, typed) in [(13, "w"), (2, "d"), (24, "="), (1, "s")] as [(UInt16, String)] {
            XCTAssertEqual(try option(code, typed, .command), .mac)
        }
        XCTAssertEqual(try option(2, "d", [.command, .control]), .mac)
        XCTAssertEqual(
            try press(1, "s", .command, isEasy: true, meta: "option"),
            .key(Key(.char("s"), Mods(shift: true, alt: true, ctrl: true))))
    }

    func testAPageKeepsTheOptionKeysNothingIsBoundTo() throws {
        let (option, command) = (try table("option"), try table("cmd"))
        let backspace = Key(.named("Backspace"), cmd)
        XCTAssertTrue(option.takesFromPage(Key(.char("d"), cmd)))
        XCTAssertFalse(option.takesFromPage(backspace))
        XCTAssertTrue(command.takesFromPage(backspace))
        XCTAssertFalse(command.takesFromPage(Key(.char("d"))))
        XCTAssertFalse(command.isBoundAsPressed(Key(.char(";"), cmd)))
        XCTAssertTrue(command.isBoundAsPressed(Key(.char("d"), cmd)))
    }

    func testEasyModesKeysReachAPaneThatTakesThem() throws {
        let all = Mods(shift: true, alt: true, ctrl: true)
        XCTAssertEqual(try press(1, "s", .command, isEasy: true), .key(Key(.char("s"), all)))
        XCTAssertEqual(try press(7, "x", .command, isEasy: true), .key(Key(.char("x"), all)))
        XCTAssertEqual(
            try press(6, "z", [.command, .shift], isEasy: true), .key(Key(.char("y"), all)))
        XCTAssertEqual(try press(1, "s", .command), .key(Key(.char("s"), cmd)))
    }

    func testALayoutWithNoLatinLettersHasItsShortcutsLetters() {
        XCTAssertEqual(KeyMap.shortcut("ы", withCommand: "s"), "s")
        XCTAssertEqual(KeyMap.shortcut("s", withCommand: "x"), "s")
        XCTAssertEqual(KeyMap.shortcut("é", withCommand: "é"), "é")
    }

    func testNoCmdKeyIsSentToAServerThatHasNotSaidWhichAreIts() throws {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
                windowNumber: 0, context: nil, characters: "d", charactersIgnoringModifiers: "d",
                isARepeat: false, keyCode: 2))
        XCTAssertEqual(KeyMap.press(for: event, keys: nil, isEasy: true), .mac)
    }

    func testTextIsTheKeysThatTypeIt() {
        XCTAssertEqual(KeyMap.keys(typing: "é日P"), ["é", "日", "P"].map { Key(.char($0)) })
        XCTAssertEqual(KeyMap.keys(typing: "\u{F739}"), [])
    }

    func testAKeyIsAMenusEquivalent() throws {
        let equivalent = { (key: Key) in try XCTUnwrap(key.equivalent(.cmd)) }
        var it = try equivalent(Key(.char("H"), cmd))
        XCTAssertEqual(it.key, "h")
        XCTAssertEqual(it.modifiers, [.command, .shift])
        it = try equivalent(Key(.char("c"), Mods(shift: true, alt: true, ctrl: true)))
        XCTAssertEqual(it.modifiers, [.command, .control, .shift])
        it = try equivalent(Key(.function(10), Mods(shift: true)))
        XCTAssertEqual(it.key, "\u{F70D}")
        XCTAssertEqual(it.modifiers, .shift)
    }
}
