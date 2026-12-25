import AppKit
import SwitchboardKit
import WebKit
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

    func testThePointerIsHiddenOnceForEachPlaceTheMouseIsLeftIn() {
        var hides = 0
        let type = { (x: Double) in TypedPointer.hide(at: NSPoint(x: x, y: -9999)) { hides += 1 } }
        type(1)
        type(1)
        XCTAssertEqual(hides, 1)
        type(2)
        XCTAssertEqual(hides, 2)
        NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: nil)
        type(2)
        XCTAssertEqual(hides, 3)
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

    /// WebKit has ⌘V before the menus do, and sends it through the app again
    /// for them once neither the page nor a view over it has a use for it.
    func testAPageInTheWorkspaceGivesCommandKeysBackToTheMenus() throws {
        _ = NSApplication.shared
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let view = WorkspaceView(pictures: Pictures()), page = WKWebView(frame: view.bounds)
        window.contentView = view
        view.addSubview(page)
        page.loadHTMLString("<input autofocus>", baseURL: nil)
        let loaded = XCTNSPredicateExpectation(
            predicate: NSPredicate { _, _ in !page.isLoading }, object: nil)
        wait(for: [loaded], timeout: 30)
        XCTAssertTrue(window.makeFirstResponder(page))

        for (code, typed) in [(9, "v"), (8, "c"), (7, "x")] as [(UInt16, String)] {
            let event = try XCTUnwrap(
                NSEvent.keyEvent(
                    with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
                    windowNumber: window.windowNumber, context: nil, characters: typed,
                    charactersIgnoringModifiers: typed, isARepeat: false, keyCode: code))
            let isBack = expectation(description: "⌘\(typed) for the menus")
            // Kept from them, which would change the clipboard.
            let monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) {
                if $0 === event { isBack.fulfill() }
                return nil
            }
            defer { monitor.map(NSEvent.removeMonitor) }
            XCTAssertTrue(window.performKeyEquivalent(with: event), "the page's first")
            wait(for: [isBack], timeout: 10)
        }
    }
}
