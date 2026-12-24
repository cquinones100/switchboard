import AppKit
import XCTest

@testable import Switchboard
@testable import SwitchboardKit

/// A prompt's card in the room its pane has for it.
final class AskCardTests: XCTestCase {
    private var window: NSWindow!

    private func card(lines: Int, in room: CGSize) throws -> KeyView {
        let command = (1...lines).map { "echo line \($0)" }.joined(separator: "\\n")
        let json = """
            {"id":"p1","pane":1,"before_session":false,"question":"Bash command\\n\(command)",
            "options":[{"number":1,"words":"Yes","detail":"","ticked":null},
            {"number":2,"words":"No","detail":"","ticked":null}],"on":null,"several":false,
            "more_in_pane":false,"words":null,"steps":[],"showing":null,"answers":[]}
            """
        let prompt = try Core.decoder.decode(Core.Prompt.self, from: Data(json.utf8))
        let view = KeyView(typing: Typing(), takesKeys: false)
        view.pages = true
        view.show(
            AskCard(
                card: PromptCard(prompt), room: room, hasKeys: true, choose: { _ in }, step: { _ in },
                cancel: {}),
            look: Look(theme: .dark))
        view.frame.size = CGSize(width: room.width, height: min(view.wanted.height, room.height))
        window = NSWindow(
            contentRect: NSRect(origin: .zero, size: room), styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView?.addSubview(view)
        view.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: .now.addingTimeInterval(0.1))
        return view
    }

    private func scroll(in view: NSView) -> NSScrollView? {
        view as? NSScrollView ?? view.subviews.lazy.compactMap(scroll).first
    }

    func testAShortCommandIsShownWhole() throws {
        let view = try card(lines: 12, in: CGSize(width: 500, height: 600))
        XCTAssertNil(scroll(in: view))
        XCTAssertGreaterThan(view.frame.height, 12 * 14)
        XCTAssertFalse(view.takes(Key(.named("PageDown"))), "the key is the pane's")
    }

    func testALongCommandScrollsOverItsOptions() throws {
        _ = NSApplication.shared
        let view = try card(lines: 80, in: CGSize(width: 500, height: 400))
        XCTAssertEqual(view.frame.height, 400)
        let scroll = try XCTUnwrap(scroll(in: view)), text = try XCTUnwrap(scroll.documentView)
        XCTAssertGreaterThan(text.frame.height, 80 * 12, "all of its lines")
        XCTAssertLessThan(scroll.frame.height, 330, "its options under it")
        XCTAssertGreaterThan(scroll.frame.height, 150)
        let top = scroll.contentView.bounds.minY
        XCTAssertTrue(view.takes(Key(.named("PageDown"))))
        XCTAssertNotEqual(scroll.contentView.bounds.minY, top)
    }
}
