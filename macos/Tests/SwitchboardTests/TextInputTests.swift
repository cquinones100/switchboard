import AppKit
import SwitchboardKit
import XCTest

@testable import Switchboard

/// What the system's text input asks of the view, as an input method or
/// dictation does.
final class TextInputTests: XCTestCase {
    private let nowhere = NSRange(location: NSNotFound, length: 0)

    func testWhatIsComposedIsSentOnlyAsItIsCommitted() {
        let view = WorkspaceView(pictures: Pictures())
        var sent: [ToServer] = []
        view.outside.send = { sent.append($0) }
        view.setMarkedText(
            "にほ", selectedRange: NSRange(location: 2, length: 0), replacementRange: nowhere)
        XCTAssertTrue(view.hasMarkedText())
        XCTAssertEqual(view.markedRange(), NSRange(location: 0, length: 2))
        XCTAssertEqual(sent, [])
        view.insertText(NSAttributedString(string: "日本"), replacementRange: nowhere)
        XCTAssertFalse(view.hasMarkedText())
        XCTAssertEqual(sent, KeyMap.keys(typing: "日本").map { .key($0, on: nil) })
    }

    func testWhatIsComposedIsCommittedOnceBeforeAnythingElse() {
        let view = WorkspaceView(pictures: Pictures())
        var sent: [ToServer] = []
        view.outside.send = { sent.append($0) }
        view.setMarkedText(
            "´", selectedRange: NSRange(location: 1, length: 0), replacementRange: nowhere)
        view.commitComposed()
        view.commitComposed()
        view.unmarkText()
        XCTAssertEqual(sent, KeyMap.keys(typing: "´").map { .key($0, on: nil) })
    }

    func testABoxAndMissionControlComposeToo() {
        var sent: [ToServer] = []
        let view = KeyView(typing: Typing(send: { sent.append($0) }))
        view.setMarkedText(
            "´", selectedRange: NSRange(location: 1, length: 0), replacementRange: nowhere)
        XCTAssertEqual(sent, [])
        view.insertText("é", replacementRange: nowhere)
        XCTAssertFalse(view.hasMarkedText())
        XCTAssertEqual(sent, KeyMap.keys(typing: "é").map { .key($0, on: nil) })
    }
}
