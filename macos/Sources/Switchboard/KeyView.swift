import AppKit
import SwiftUI
import SwitchboardKit

/// Sends what is typed in a window of the app's to the server.
struct Typing {
    var send: (ToServer) -> Void = { _ in }
    /// How the keys are pressed, once the server has said.
    var keys: () -> KeyTable? = { nil }
    /// Whether what has the keys takes easy mode's.
    var isEasy: () -> Bool = { false }

    func press(of event: NSEvent) -> KeyMap.Press {
        KeyMap.press(for: event, keys: keys(), isEasy: isEasy())
    }
}

/// SwiftUI drawn in a window whose keys are the server's: a box, or mission
/// control.
final class KeyView: TypingView {
    private let hosting = NSHostingView(rootView: AnyView(EmptyView()))
    private var shown = (view: AnyView(EmptyView()), look: Look(theme: .dark))
    private let caret = Caret()
    /// Not for a box in the workspace's own window, which keeps the keys.
    private let takesKeys: Bool

    init(typing: Typing, takesKeys: Bool = true) {
        self.takesKeys = takesKeys
        super.init(frame: .zero)
        self.typing = typing
        hosting.sizingOptions = [.intrinsicContentSize]
        hosting.autoresizingMask = [.width, .height]
        addSubview(hosting)
    }

    required init?(coder: NSCoder) { nil }

    func show(_ view: some View, look: Look) {
        shown = (AnyView(view), look)
        draw()
    }

    private func draw() {
        hosting.rootView = AnyView(
            shown.view.environment(\.look, shown.look).environment(\.composed, composed)
                .environment(\.caret, caret))
    }

    /// Drawn by the text typed into (`TypedText`), at its cursor.
    override func redrawComposed() { draw() }
    override var composedRect: NSRect { caret.rect }

    /// Fills its window rather than being as large as what it shows.
    func fills() { hosting.sizingOptions = [] }

    var wanted: NSSize { hosting.fittingSize }

    /// Where what is under it shows through, and takes the mouse.
    var holes: [NSRect] = []

    override func hitTest(_ point: NSPoint) -> NSView? {
        let at = convert(point, from: superview)
        return holes.contains { $0.contains(at) } ? nil : super.hitTest(point)
    }

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { takesKeys }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override var takesEquivalents: Bool { takesKeys }
}
