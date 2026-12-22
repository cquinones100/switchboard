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
final class KeyView: TypingView, ComposingBox {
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
            shown.view.environment(\.look, shown.look).environment(\.composed, isUnderBox ? "" : composed + lent)
                .environment(\.caret, caret))
    }

    /// Drawn by the text typed into (`TypedText`), at its cursor.
    override func redrawComposed() {
        boxes?.compose(composed)
        draw()
    }
    override var composedRect: NSRect { boxes?.composedRect ?? lentRect }

    /// The boxes over it, the one on top of which shows what is composed.
    weak var boxes: BoxPresenter?
    private var isUnderBox: Bool { boxes?.isBlocking == true }

    var lent = "" { didSet { if lent != oldValue { draw() } } }
    /// SwiftUI says where it drew it from its window's top left.
    var lentRect: NSRect {
        guard let window else { return .zero }
        var at = caret.rect
        at.origin.y = window.frame.height - at.maxY
        return convert(at, from: nil)
    }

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

    /// Whether the page keys scroll what it shows, for a box whose server's
    /// side has nothing to scroll.
    var pages = false

    override func takes(_ key: Key) -> Bool {
        guard pages, key.mods == Mods(),
            [.named("PageDown"), .named("PageUp")].contains(key.code)
        else { return false }
        func find(_ view: NSView) -> NSScrollView? {
            view as? NSScrollView ?? view.subviews.lazy.compactMap(find).first
        }
        guard let scroll = find(hosting), let document = scroll.documentView else { return false }
        let clip = scroll.contentView
        let isDown = (key.code == .named("PageDown")) == document.isFlipped
        let by = clip.bounds.height * (isDown ? 0.9 : -0.9)
        let wanted = clip.bounds.offsetBy(dx: 0, dy: by)
        clip.scroll(to: clip.constrainBoundsRect(wanted).origin)
        scroll.reflectScrolledClipView(clip)
        return true
    }
}
