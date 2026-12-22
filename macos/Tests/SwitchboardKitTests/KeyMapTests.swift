import AppKit
import XCTest

@testable import SwitchboardKit

final class KeyMapTests: XCTestCase {
    private func keys(_ code: UInt16, _ typed: String, _ flags: NSEvent.ModifierFlags = []) throws -> [Key] {
        let event = try XCTUnwrap(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                context: nil, characters: typed, charactersIgnoringModifiers: typed, isARepeat: false,
                keyCode: code))
        return KeyMap.keys(for: event)
    }

    func testAKeyIsItsCharacterOrItsName() throws {
        XCTAssertEqual(try keys(0, "a"), [Key(.char("a"))])
        XCTAssertEqual(try keys(36, "\r", .shift), [Key(.named("Enter"), Mods(shift: true))])
        XCTAssertEqual(try keys(48, "\u{19}", .shift), [Key(.named("Tab"), Mods(shift: true))])
        XCTAssertEqual(try keys(122, "\u{F704}"), [Key(.function(1))])
        XCTAssertEqual(try keys(126, "\u{F700}", .option), [Key(.named("Up"), Mods(alt: true))])
    }

    func testShiftStaysOnlyWithALetter() {
        XCTAssertEqual(
            KeyMap.key("P", Mods(shift: true, ctrl: true)),
            Key(.char("P"), Mods(shift: true, ctrl: true)))
        XCTAssertEqual(KeyMap.key("{", Mods(shift: true, alt: true)), Key(.char("{"), Mods(alt: true)))
        XCTAssertNil(KeyMap.key("\u{F739}", Mods()))
    }

    func testCmdIsTheMacsButForEasyModesKeys() throws {
        XCTAssertEqual(try keys(12, "q", .command), [])
    }
}
