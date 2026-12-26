import AppKit
import SwitchboardKit

/// A box of a kind of its own (autopilot's settings, the coordinator, a
/// picture shown full size), in the cells the server drew it in.
final class CellsView: NSView, ComposingBox {
    var painter: CellPainter { didSet { needsDisplay = true } }
    private let pictures: Pictures
    private let act: (Mouse) -> Void
    private var cells: Cells
    private var box: CellsBox
    private var last: Mouse?

    init(_ box: CellsBox, painter: CellPainter, pictures: Pictures, act: @escaping (Mouse) -> Void) {
        (self.box, self.painter, self.pictures, self.act) = (box, painter, pictures, act)
        cells = Cells(box)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = Scale.corner
        layer?.masksToBounds = true
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func show(_ now: CellsBox) {
        (box, cells) = (now, Cells(now))
        needsDisplay = true
    }

    var wanted: NSSize { rect(0, 0, box.cols, box.rows).size }

    private func rect(_ x: Int, _ y: Int, _ cols: Int, _ rows: Int) -> CGRect {
        let metrics = painter.metrics
        return CGRect(
            x: CGFloat(x) * metrics.width, y: CGFloat(y) * metrics.height,
            width: CGFloat(cols) * metrics.width, height: CGFloat(rows) * metrics.height)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.setFillColor(painter.theme.background.cgColor)
        context.fill(bounds)
        for (y, row) in cells.rows.enumerated() {
            painter.draw(row, at: rect(0, y, 1, 1).origin, in: context)
        }
        for placed in box.pictures { pictures.draw(placed, in: context, rect: rect) }
        if let cursor = box.cursor {
            context.setFillColor(painter.theme.text.cgColor)
            var place = rect(cursor.x, cursor.y, 1, 1)
            place.size.width = max(1, painter.metrics.snapped(place.width / 8))
            context.fill(place)
        }
        if !lent.isEmpty {
            painter.theme.background.nsColor.setFill()
            lentRect.fill()
            painter.composed(lent).draw(in: lentRect)
        }
    }

    var lent = "" { didSet { if lent != oldValue { needsDisplay = true } } }

    /// At the cursor, its field's own when it has none, moved left to fit the box.
    var lentRect: NSRect {
        let cursor = box.cursor.map { ($0.x, $0.y) } ?? cells.fieldCursor ?? (0, 0)
        let at = rect(cursor.0, cursor.1, 1, 1)
        let width = max(at.width, painter.composed(lent).size().width.rounded(.up))
        return NSRect(x: max(0, min(at.minX, bounds.width - width)), y: at.minY, width: width, height: at.height)
    }

    private func send(_ kind: Mouse.Kind, _ button: Mouse.Button, _ event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        let place = { (at: CGFloat, size: CGFloat, count: Int) in
            min(max(Int((at / size).rounded(.down)), 0), max(count - 1, 0))
        }
        let mouse = Mouse(
            kind, button, col: place(point.x, painter.metrics.width, box.cols),
            row: place(point.y, painter.metrics.height, box.rows),
            mods: KeyMap.mods(of: event.modifierFlags))
        let isPlaceAlone = kind == .move || kind == .drag
        if isPlaceAlone, mouse == last { return }
        last = mouse
        act(mouse)
    }

    override func mouseDown(with event: NSEvent) { send(.press, .left, event) }
    override func mouseUp(with event: NSEvent) { send(.release, .left, event) }
    override func mouseDragged(with event: NSEvent) { send(.drag, .left, event) }
    override func rightMouseDown(with event: NSEvent) { send(.press, .right, event) }
    override func rightMouseUp(with event: NSEvent) { send(.release, .right, event) }
    override func mouseMoved(with event: NSEvent) { send(.move, .none, event) }

    private var wheel = 0.0

    override func scrollWheel(with event: NSEvent) {
        if event.phase.contains(.began) { wheel = 0 }
        let isPrecise = event.hasPreciseScrollingDeltas
        let delta = event.scrollingDeltaY
        wheel += isPrecise ? delta / painter.metrics.height : delta.rounded(.awayFromZero)
        let notches = wheel.rounded(.towardZero)
        wheel -= notches
        for _ in 0..<Int(min(abs(notches), 10)) {
            send(.press, notches > 0 ? .wheelUp : .wheelDown, event)
        }
    }
}
