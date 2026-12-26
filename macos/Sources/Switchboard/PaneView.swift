import AppKit
import SwiftUI
import SwitchboardKit

/// A pane on the app's screen (board 242): its caption, its screen or its
/// page under that, ringed in the accent while it has the keys.
final class PaneView: NSView {
    private static let ring = 2.5

    let pane: Core.PaneId
    let grid: PaneGridView
    private let bar = NSHostingView(rootView: AnyView(EmptyView()))
    private(set) var page: PageView?
    private let edge = Edge()

    init(pane: Core.PaneId, host: PaneHost) {
        self.pane = pane
        grid = PaneGridView(pane: pane, host: host)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = Scale.corner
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

    override func layout() {
        super.layout()
        edge.frame = bounds
        bar.frame = NSRect(x: 0, y: 0, width: bounds.width, height: Scale.caption)
        let under = NSRect(
            x: 0, y: Scale.caption, width: bounds.width, height: max(0, bounds.height - Scale.caption))
        page?.frame = under.insetBy(dx: Self.ring, dy: 0)
        grid.frame = under.insetBy(
            dx: min(Scale.inset.width, under.width / 2), dy: min(Scale.inset.height, under.height / 2))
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
                xRadius: Scale.corner - width / 2, yRadius: Scale.corner - width / 2)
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
            Text(key).font(.system(size: Scale.small, weight: .semibold))
                .foregroundStyle(look.theme.isLight ? .white : .black)
                .padding(.horizontal, Scale.space).frame(height: Scale.pill)
                .background(look.theme.isLight ? Color(white: 0.2) : Color(white: 0.92), in: RoundedRectangle(cornerRadius: Scale.round))
                .fixedSize().allowsHitTesting(false).accessibilityHidden(true)
        }
    }
}

/// The keys of buttons too close together for each to have its own under it, in
/// the buttons' order.
struct KeyChips: View {
    let keys: [String]

    var body: some View {
        HStack(spacing: Scale.lead) { ForEach(Array(keys.enumerated()), id: \.offset) { KeyChip(key: $1) } }.fixedSize()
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
        HStack(spacing: Scale.space) {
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
            MenuButton(says: "What to do with this pane", open: menu).frame(width: Scale.button, height: Scale.button)
        }
        .font(.system(size: Scale.small, weight: .medium)).lineLimit(1)
        .padding(.horizontal, Scale.pad).frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle()).onTapGesture(perform: press)
        .overlay(alignment: .bottom) { Rectangle().fill(look.edge).frame(height: 1) }
    }

    private func icon(_ name: String, _ says: String, _ press: @escaping () -> Void) -> some View {
        Button(action: press) {
            Image(systemName: name).font(.system(size: Scale.small)).foregroundStyle(look.quiet)
                .frame(width: Scale.button, height: Scale.button)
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
        let button = PointedButton(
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
