import AppKit
import SwiftUI
import SwitchboardKit

/// A pane on the app's screen (board 242): its caption, its screen or its
/// page under that, and what its Claude asks over it, ringed in the accent
/// while it has the keys.
final class PaneView: NSView {
    static let caption = 30.0
    private static let ring = 2.5
    private static let margin = NSSize(width: 14, height: 12)

    let pane: Core.PaneId
    let grid: PaneGridView
    private let bar = NSHostingView(rootView: AnyView(EmptyView()))
    private(set) var page: PageView?
    private var card: (view: KeyView, held: PromptCard)?
    private let edge = Edge()

    init(pane: Core.PaneId, host: PaneHost) {
        self.pane = pane
        grid = PaneGridView(pane: pane, host: host)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 10
        layer?.masksToBounds = true
        bar.sizingOptions = []
        bar.safeAreaRegions = []
        for view in [bar, grid, edge] { addSubview(view) }
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    func show(_ caption: PaneCaption, look: Look, isFocused: Bool) {
        layer?.backgroundColor = look.theme.background.cgColor
        bar.rootView = AnyView(caption.environment(\.look, look))
        edge.isRing = isFocused
        edge.color = NSColor(isFocused ? look.ring : look.edge)
        grid.isFocused = isFocused
    }

    /// Puts a page over the pane's screen, or takes it off.
    func show(_ now: PageView?) {
        if page === now { return }
        page?.removeFromSuperview()
        page = now
        if let now { addSubview(now, positioned: .below, relativeTo: edge) }
        grid.isHidden = now != nil
        needsLayout = true
    }

    /// Shows what its Claude asks. `make` gives the view a card is drawn in.
    func ask(_ now: PromptCard?, make: () -> KeyView, draw: (KeyView, PromptCard) -> Void) {
        guard let now else {
            card?.view.removeFromSuperview()
            card = nil
            return
        }
        let view = card?.view ?? make()
        if card == nil { addSubview(view, positioned: .below, relativeTo: edge) }
        card = (view, now)
        draw(view, now)
        needsLayout = true
    }

    var cardView: KeyView? { card?.view }

    override func layout() {
        super.layout()
        edge.frame = bounds
        bar.frame = NSRect(x: 0, y: 0, width: bounds.width, height: Self.caption)
        let under = NSRect(
            x: 0, y: Self.caption, width: bounds.width, height: max(0, bounds.height - Self.caption))
        page?.frame = under.insetBy(dx: Self.ring, dy: 0)
        grid.frame = under.insetBy(
            dx: min(Self.margin.width, under.width / 2), dy: min(Self.margin.height, under.height / 2))
        if let card {
            card.view.frame.size.width = bounds.width
            let height = min(card.view.wanted.height, under.height)
            card.view.frame = NSRect(
                x: 0, y: bounds.height - height, width: bounds.width, height: height)
        }
    }

    /// Its ring or its line, over all in it but taking none of its mouse.
    private final class Edge: NSView {
        var isRing = false { didSet { needsDisplay = true } }
        var color = NSColor.clear { didSet { needsDisplay = true } }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func draw(_ dirtyRect: NSRect) {
            let width = isRing ? PaneView.ring : 1
            let line = NSBezierPath(
                roundedRect: bounds.insetBy(dx: width / 2, dy: width / 2),
                xRadius: 10 - width / 2, yRadius: 10 - width / 2)
            line.lineWidth = width
            color.setStroke()
            line.stroke()
        }
    }
}

/// The key of a button, shown while `M-` is held (board 245).
struct KeyChip: View {
    @Environment(\.look) private var look
    let key: String

    var body: some View {
        if !key.isEmpty {
            Text(key).font(.system(size: 11, weight: .semibold))
                .foregroundStyle(look.theme.isLight ? .white : .black)
                .padding(.horizontal, 6).frame(height: 18)
                .background(look.theme.isLight ? Color(white: 0.2) : Color(white: 0.92), in: RoundedRectangle(cornerRadius: 5))
                .fixedSize().allowsHitTesting(false).accessibilityHidden(true)
        }
    }
}

struct PaneCaption: View {
    @Environment(\.look) private var look
    let name: String
    let detail: String
    let isZoomed: Bool
    /// Whether another pane is on the screen with it.
    let isBeside: Bool
    /// What it says of its keys; empty with nothing held.
    let goKey: String
    let zoomKey: String
    let press: () -> Void
    let zoom: () -> Void
    let takeOff: () -> Void
    let menu: (NSView) -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text(name).foregroundStyle(look.text)
            Text(detail).foregroundStyle(look.quiet).truncationMode(.head)
            Spacer(minLength: 0)
            KeyChip(key: goKey)
            if isBeside || isZoomed {
                let says = isZoomed ? "Show the tab's other panes" : "Fill the window with this pane"
                icon(isZoomed ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right", says, zoom)
                    .overlay { KeyChip(key: zoomKey) }
            }
            if isBeside { icon("minus", "Take off the screen, left running", takeOff) }
            MenuButton(says: "What to do with this pane", open: menu).frame(width: 18, height: 18)
        }
        .font(.system(size: 11, weight: .medium)).lineLimit(1)
        .padding(.horizontal, 14).frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle()).onTapGesture(perform: press)
        .overlay(alignment: .bottom) { Rectangle().fill(look.edge).frame(height: 1) }
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: 10)).foregroundStyle(look.quiet)
                .frame(width: 18, height: 18)
        }
        .buttonStyle(Bare()).focusable(false).lit().help(says).accessibilityLabel(says)
    }
}

/// An ellipsis that opens a menu of the system's under itself.
struct MenuButton: NSViewRepresentable {
    let says: String
    let open: (NSView) -> Void

    final class Presses: NSObject {
        var open: (NSView) -> Void = { _ in }
        @objc func press(_ sender: NSView) { open(sender) }
    }

    func makeCoordinator() -> Presses { Presses() }

    func makeNSView(context: Context) -> NSButton {
        let image = NSImage(systemSymbolName: "ellipsis", accessibilityDescription: says) ?? NSImage()
        let button = NSButton(
            image: image, target: context.coordinator, action: #selector(Presses.press))
        button.isBordered = false
        button.refusesFirstResponder = true
        button.contentTintColor = .secondaryLabelColor
        button.toolTip = says
        return button
    }

    func updateNSView(_ view: NSButton, context: Context) { context.coordinator.open = open }
}

/// The gap between two panes, which a drag moves.
final class DividerView: NSView {
    var isAcross = true { didSet { if isAcross != oldValue { window?.invalidateCursorRects(for: self) } } }
    /// How far it was dragged since it last said.
    var moved: (CGFloat) -> Void = { _ in }
    var doubleClicked: () -> Void = {}
    private var from = 0.0

    override func resetCursorRects() {
        addCursorRect(bounds, cursor: isAcross ? .resizeLeftRight : .resizeUpDown)
    }

    private func place(_ event: NSEvent) -> CGFloat {
        isAcross ? event.locationInWindow.x : -event.locationInWindow.y
    }

    override func mouseDown(with event: NSEvent) {
        if event.clickCount == 2 { doubleClicked() }
        from = place(event)
    }

    override func mouseDragged(with event: NSEvent) {
        let now = place(event)
        moved(now - from)
        from = now
    }
}
