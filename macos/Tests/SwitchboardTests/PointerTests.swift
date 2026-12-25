import AppKit
import SwiftUI
import XCTest

@testable import Switchboard

/// The cursor over what the app draws with SwiftUI, and its right clicks, asked
/// of a window that is never on the screen.
final class PointerTests: XCTestCase {
    private final class Stage: ClickedWindow {
        override var isKeyWindow: Bool { true }
    }

    private static let (width, row) = (300.0, 40.0)

    /// The rows from the top, each as high as `row`.
    private func window(@ViewBuilder _ rows: () -> some View) -> NSWindow {
        _ = NSApplication.shared
        let hosting = NSHostingView(
            rootView: VStack(spacing: 0) { rows().frame(width: Self.width, height: Self.row) }
                .frame(maxHeight: .infinity, alignment: .top))
        let window = Stage(
            contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 400), styleMask: [.titled],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = hosting
        settle(window)
        return window
    }

    private func settle(_ window: NSWindow) {
        window.contentView?.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: .now.addingTimeInterval(0.1))
    }

    private func under(_ window: NSWindow, row: Int, x: Double = 150) -> Pointer.Under {
        Pointer.under(in: window, at: NSPoint(x: x, y: 400 - (Double(row) + 0.5) * Self.row))
    }

    private func click(
        _ window: NSWindow, row: Int, _ type: NSEvent.EventType = .rightMouseDown, _ held: NSEvent.ModifierFlags = []
    ) throws {
        let event = NSEvent.mouseEvent(
            with: type, location: NSPoint(x: 150, y: 400 - (Double(row) + 0.5) * Self.row), modifierFlags: held,
            timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        window.sendEvent(try XCTUnwrap(event))
    }

    func testTheHandIsOverWhatAClickActsOnAlone() {
        let window = window {
            Button {} label: { Color.red }.buttonStyle(Bare())
            Button {} label: { Color.red }.buttonStyle(Bare()).disabled(true)
            Color.red.onClick {}
            Color.red.onTapGesture {}.pointed(when: false)
            Color.red.onTapGesture {}.pointed(.iBeam)
            Color.red
            // A menu's surroundings, over a button.
            ZStack {
                Button {} label: { Color.red }.buttonStyle(Bare())
                Color.clear.contentShape(Rectangle()).onTapGesture {}
            }
        }
        let hand = Pointer.Under.pointed(.pointingHand), arrow = Pointer.Under.other(.arrow)
        XCTAssertEqual(
            (0..<7).map { under(window, row: $0) }, [hand, arrow, hand, arrow, .pointed(.iBeam), arrow, arrow])
    }

    func testWhatIsScrolledOffHasNoHand() {
        let window = window {
            ScrollView { VStack(spacing: 0) { ForEach(0..<9) { _ in Color.red.frame(height: 30).onClick {} } } }
            Color.blue
        }
        XCTAssertEqual(under(window, row: 0), .pointed(.pointingHand))
        XCTAssertEqual(under(window, row: 1), .other(.arrow))
    }

    func testARightClickOpensTheMenuOfTheRowScrolledUnderIt() throws {
        final class Model: ObservableObject { @Published var top = 0 }
        struct Rows: View {
            @ObservedObject var model: Model
            let menu: (String) -> Void
            var body: some View {
                ScrollViewReader { scroll in
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(0..<100) { at in
                                Color.red.frame(height: 40).onClick {}.onRightClick { menu("row \(at)") }.id(at)
                            }
                        }
                    }
                    .onChange(of: model.top) { _, now in scroll.scrollTo(now, anchor: .top) }
                }
            }
        }
        var opened: [String] = []
        let model = Model()
        let window = window {
            Rows(model: model) { opened.append($0) }
            Color.clear.background(RightClick { opened.append("view") })
            Color.blue
        }
        try click(window, row: 0)
        model.top = 60
        settle(window)
        try click(window, row: 0)
        try click(window, row: 1)
        try click(window, row: 2)
        XCTAssertEqual(opened, ["row 0", "row 60", "view"])
        try click(window, row: 0, .leftMouseDown, .control)
        XCTAssertEqual(opened.last, "row 60")
        XCTAssertEqual(opened.count, 4)
    }

    func testTheHandGoesAsAButtonIsDisabledOrGoes() {
        final class Model: ObservableObject {
            @Published var isOffered = true
            @Published var isThere = true
        }
        struct Changing: View {
            @ObservedObject var model: Model
            var body: some View {
                if model.isThere {
                    Button {} label: { Color.red }.buttonStyle(Bare()).disabled(!model.isOffered)
                } else {
                    Color.blue
                }
            }
        }
        let model = Model(), window = window { Changing(model: model) }
        XCTAssertEqual(under(window, row: 0), .pointed(.pointingHand))
        model.isOffered = false
        settle(window)
        XCTAssertEqual(under(window, row: 0), .other(.arrow))
        model.isOffered = true
        settle(window)
        XCTAssertEqual(under(window, row: 0), .pointed(.pointingHand))
        model.isThere = false
        settle(window)
        XCTAssertEqual(under(window, row: 0), .other(.arrow))
    }

    func testALinkInTextHasTheHandAndTheTextItsOwnCursor() throws {
        let words = try AttributedString(markdown: "[A link here](https://example.com) and words after it")
        let nowhere = try AttributedString(markdown: "[A link here](notes.md) and words after it")
        let mail = try AttributedString(markdown: "[A link here](mailto:a@example.com) and words after it")
        let window = window {
            LinkedText(words).textSelection(.enabled).frame(width: Self.width, alignment: .leading)
            LinkedText(words).frame(width: Self.width, alignment: .leading)
            LinkedText(nowhere).frame(width: Self.width, alignment: .leading)
            LinkedText(mail).frame(width: Self.width, alignment: .leading)
            LinkedText(mail).frame(width: Self.width, alignment: .leading).environment(\.opensMail, false)
        }
        XCTAssertEqual(under(window, row: 0, x: 20), .pointed(.pointingHand))
        XCTAssertEqual(under(window, row: 0, x: 120), .other(.iBeam))
        XCTAssertEqual(under(window, row: 1, x: 20), .pointed(.pointingHand))
        XCTAssertEqual(under(window, row: 1, x: 120), .other(.arrow))
        XCTAssertEqual(under(window, row: 2, x: 20), .other(.arrow), "one that opens nothing")
        XCTAssertEqual(under(window, row: 3, x: 20), .pointed(.pointingHand))
        XCTAssertEqual(under(window, row: 4, x: 20), .other(.arrow), "a mail's, where none opens")
    }

    func testAnAppKitButtonHasTheHandWhileEnabled() {
        let button = PointedButton(title: "Go", target: nil, action: nil)
        XCTAssertEqual(button.cursor(at: .zero, []), .pointingHand)
        button.isEnabled = false
        XCTAssertNil(button.cursor(at: .zero, []))
    }

    func testItPutsBackOnlyTheCursorItSet() {
        _ = NSApplication.shared
        let pointer = Pointer()
        pointer.show(.pointed(.pointingHand))
        XCTAssertEqual(NSCursor.current, .pointingHand)
        pointer.show(.other(.arrow))
        XCTAssertEqual(NSCursor.current, .arrow)
        NSCursor.resizeLeftRight.set()
        pointer.show(.other(.arrow))
        XCTAssertEqual(NSCursor.current, .resizeLeftRight, "a divider's, which sets its own")
        NSCursor.arrow.set()
    }
}
