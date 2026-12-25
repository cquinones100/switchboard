import AppKit
import SwiftUI
import SwitchboardKit

/// A view that says which cursor shows over it, rather than setting one.
protocol Pointed: NSView {
    /// None where a click does nothing; the point is in its window.
    func cursor(at point: NSPoint, _ held: NSEvent.ModifierFlags) -> NSCursor?
}

/// The mouse's cursor over whatever takes a click (`pointed()`, `onClick`,
/// `Bare`, `PointedButton`, `LinkedText`), asked again each time the app has
/// done something, so it changes under a still mouse too: a menu closed, a row
/// scrolled off, a key held. Elsewhere the cursor is macOS's or a page's.
final class Pointer {
    /// The one it set, until it lets go of it.
    private var shown: NSCursor?
    private var observer: CFRunLoopObserver?

    deinit { observer.map { CFRunLoopRemoveObserver(CFRunLoopGetMain(), $0, .commonModes) } }

    func start() {
        // After the views are laid out and drawn, which is done at 2,000,000.
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 3_000_000
        ) { [weak self] _, _ in self?.look() }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    private func look() {
        // A drag keeps the cursor it began with.
        if NSEvent.pressedMouseButtons != 0 { return }
        show(Self.underMouse())
    }

    func show(_ under: Under) {
        switch under {
        case .pointed(let cursor):
            if NSCursor.current != cursor { cursor.set() }
            shown = cursor
        case .other(let usual):
            if let shown, NSCursor.current == shown { usual.set() }
            shown = nil
        }
    }

    enum Under: Equatable {
        case pointed(NSCursor)
        /// What sets a cursor of its own, if any, and the one it has as
        /// `Pointer` lets go of its.
        case other(NSCursor)
    }

    private static func underMouse() -> Under {
        let mouse = NSEvent.mouseLocation
        guard NSApp.isActive, NSApp.windows.contains(where: { $0.isVisible && $0.frame.contains(mouse) }),
            let window = NSApp.window(
                withWindowNumber: NSWindow.windowNumber(at: mouse, belowWindowWithWindowNumber: 0))
        else { return .other(.arrow) }
        return under(in: window, at: window.convertPoint(fromScreen: mouse), NSEvent.modifierFlags)
    }

    /// What a click there would land on.
    static func under(in window: NSWindow, at point: NSPoint, _ held: NSEvent.ModifierFlags = []) -> Under {
        guard window.attachedSheet == nil, let content = window.contentView else { return .other(.arrow) }
        PointerMark.isAsked = true
        defer { PointerMark.isAsked = false }
        let hit = (content.superview ?? content).hitTest(point)
        guard let hit = hit as? any Pointed, hit.isDescendant(of: content) else {
            let isText = hit is NSTextView || (hit as? NSTextField)?.isSelectable == true
            return .other(isText ? .iBeam : .arrow)
        }
        // The first click on a window behind only brings it forward.
        let takesClicks = window.isKeyWindow || window.parent?.isKeyWindow == true || hit.acceptsFirstMouse(for: nil)
        return takesClicks ? hit.cursor(at: point, held).map { .pointed($0) } ?? .other(.arrow) : .other(.arrow)
    }
}

/// Takes the mouse's moves over a view and does nothing with them: they wake
/// the app, and so `Pointer`.
private final class Wakes: NSResponder {
    private static let one = Wakes()

    static func area() -> NSTrackingArea {
        NSTrackingArea(
            rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInActiveApp, .inVisibleRect],
            owner: one)
    }

    override func mouseEntered(with event: NSEvent) {}
    override func mouseExited(with event: NSEvent) {}
    override func mouseMoved(with event: NSEvent) {}
}

/// Lies over a SwiftUI view, found there only by `Pointer`: clicks and the
/// rest of the mouse go to the view.
final class PointerMark: NSView, Pointed {
    fileprivate(set) static var isAsked = false
    fileprivate var cursor: NSCursor?

    override init(frame: NSRect) {
        super.init(frame: frame)
        addTrackingArea(Wakes.area())
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? {
        Self.isAsked && cursor != nil ? super.hitTest(point) : nil
    }

    func cursor(at point: NSPoint, _ held: NSEvent.ModifierFlags) -> NSCursor? { cursor }
}

private struct Mark: NSViewRepresentable {
    let cursor: NSCursor?

    func makeNSView(context: Context) -> PointerMark { PointerMark() }
    func updateNSView(_ view: PointerMark, context: Context) { view.cursor = cursor }
}

private struct PointedLook: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    let cursor: NSCursor
    let takesClicks: Bool

    func body(content: Content) -> some View {
        content.overlay(Mark(cursor: isEnabled && takesClicks ? cursor : nil).accessibilityHidden(true))
    }
}

extension View {
    /// Shows the pointing hand while a click on it does something, or the
    /// I-beam over what is typed into.
    func pointed(_ cursor: NSCursor = .pointingHand, when takesClicks: Bool = true) -> some View {
        modifier(PointedLook(cursor: cursor, takesClicks: takesClicks))
    }

    /// Takes a click anywhere in it, and shows that it does.
    func onClick(_ act: @escaping () -> Void) -> some View {
        contentShape(Rectangle()).onTapGesture(perform: act).pointed()
    }
}

/// AppKit's button, with the pointing hand over it.
final class PointedButton: NSButton, Pointed {
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil, !isWoken { addTrackingArea(Wakes.area()) }
        isWoken = isWoken || window != nil
    }

    private var isWoken = false

    func cursor(at point: NSPoint, _ held: NSEvent.ModifierFlags) -> NSCursor? { isEnabled ? .pointingHand : nil }
}

private struct OpensMailKey: EnvironmentKey { static let defaultValue = true }

extension EnvironmentValues {
    /// Whether a link to a mail address opens, as one to a web page does.
    var opensMail: Bool {
        get { self[OpensMailKey.self] }
        set { self[OpensMailKey.self] = newValue }
    }
}

/// Text with links in it, each with the pointing hand over it.
struct LinkedText: View {
    private struct IsLink: TextAttribute {}

    @Environment(\.opensMail) private var opensMail
    private let words: AttributedString

    init(_ words: AttributedString) { self.words = words }

    private func opens(_ link: URL?) -> Bool {
        guard let url = link.flatMap({ WebLink.url($0.absoluteString) }) else { return false }
        return opensMail || url.scheme?.lowercased() != "mailto"
    }

    var body: some View {
        if words.runs.contains(where: { opens($0.link) }) {
            marked.overlayPreferenceValue(Text.LayoutKey.self) { texts in
                GeometryReader { place in
                    ForEach(Array(links(in: texts, place).enumerated()), id: \.offset) { _, rect in
                        Color.clear.allowsHitTesting(false).pointed()
                            .frame(width: rect.width, height: rect.height)
                            .offset(x: rect.minX, y: rect.minY)
                    }
                }
            }
        } else {
            Text(words)
        }
    }

    private var marked: Text {
        words.runs.reduce(Text(verbatim: "")) { text, run in
            let part = Text(AttributedString(words[run.range]))
            return text + (opens(run.link) ? part.customAttribute(IsLink()) : part)
        }
    }

    private func links(in texts: Text.LayoutKey.Value, _ place: GeometryProxy) -> [CGRect] {
        texts.flatMap { text in
            let origin = place[text.origin]
            return text.layout.flatMap { line in
                line.filter { $0[IsLink.self] != nil }
                    .map { $0.typographicBounds.rect.offsetBy(dx: origin.x, dy: origin.y) }
            }
        }
    }
}
