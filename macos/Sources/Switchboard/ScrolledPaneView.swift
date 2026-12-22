import AppKit
import SwitchboardKit

/// Over a pane scrolled back with the trackpad: its rows at any pixel, from
/// its history, with a scroll bar like macOS's.
final class ScrolledPaneView: NSView {
    let area: PaneArea
    private(set) var scroll: PaneScroll
    private var cells = Cells()
    private let painter: CellPainter
    /// The background of a pane without the keys (`Cells.tint`).
    var tint: CellColor? {
        didSet { if tint != oldValue { needsDisplay = true } }
    }
    private let bar = ScrollBar()
    private let ask: (Int) -> Void
    /// It is back at the live rows with nothing more to come from the server.
    var cameToLive: () -> Void = {}
    private var lastAsked = Date.distantPast
    /// How long the server has to answer an ask before what it last said is
    /// taken as where the pane is.
    private static let patience = 0.5

    init(area: PaneArea, painter: CellPainter, ask: @escaping (Int) -> Void) {
        (self.area, self.painter, self.ask) = (area, painter, ask)
        scroll = PaneScroll(pane: area.pane)
        super.init(frame: .zero)
        isHidden = true
        clipsToBounds = true
        bar.color = painter.theme.text
        bar.dragged = { [weak self] fraction in
            guard let self else { return }
            send(scroll.move(to: fraction))
            update()
        }
        addSubview(bar)
        // The pane's rows, wherever it is, before any are shown.
        ask(0)
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { true }

    override func layout() {
        super.layout()
        bar.frame = NSRect(
            x: bounds.maxX - ScrollBar.width, y: 0, width: ScrollBar.width, height: bounds.height)
    }

    /// Only the scroll bar takes the mouse; the rest is the workspace's.
    override func hitTest(_ point: NSPoint) -> NSView? {
        let hit = super.hitTest(point)
        return hit === self ? nil : hit
    }

    func move(back rows: Double) {
        send(scroll.move(back: rows))
        update()
    }

    func take(_ history: History) {
        cells = Cells(history, cols: area.cols)
        let isAnswering = Date.now.timeIntervalSince(lastAsked) < Self.patience
        send(scroll.take(history, isAnswering: isAnswering))
        isHidden = false
        update()
    }

    /// The pane's row, as the server has it, under a place in the view.
    func row(at y: CGFloat) -> Int {
        let top = scroll.position
        let row = (top + y / painter.metrics.height).rounded(.down) - top.rounded(.down)
        return min(max(Int(row), 0), area.rows - 1)
    }

    private func send(_ rows: Int?) {
        guard let rows else { return }
        lastAsked = .now
        ask(rows)
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.patience) { [weak self] in
            guard let self, Date.now.timeIntervalSince(lastAsked) >= Self.patience else { return }
            scroll.settle()
            update()
            if scroll.isLive { cameToLive() }
        }
    }

    private func update() {
        guard let history = scroll.history else { return }
        needsDisplay = true
        bar.shown = Double(history.visible) / Double(max(history.total, 1))
        bar.fraction = history.live == 0 ? 1 : scroll.position / Double(history.live)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, let history = scroll.history
        else { return }
        let metrics = painter.metrics
        let background = painter.theme.rgb(
            tint ?? .standard, standard: painter.theme.background)
        context.setFillColor(background.cgColor)
        context.fill(bounds)
        let top = Int(scroll.position.rounded(.down))
        let offset = metrics.snapped((scroll.position - Double(top)) * metrics.height)
        for line in 0...area.rows where cells.rows.indices.contains(top + line - history.first) {
            var row = cells.rows[top + line - history.first]
            if let tint {
                for col in row.indices where row[col].bg == .standard { row[col].bg = tint }
            }
            painter.draw(
                row, at: CGPoint(x: 0, y: CGFloat(line) * metrics.height - offset), in: context)
        }
    }
}

/// The knob macOS lays over a scroll view, drawn here since an `NSScroller`
/// outside a scroll view draws its slot over the pane's text as well.
private final class ScrollBar: NSView {
    static let width = 13.0
    private static let margin = 3.0

    var color = Theme.dark.text
    var dragged: (Double) -> Void = { _ in }
    /// How much of the history is on screen, 0 to 1.
    var shown = 1.0 { didSet { if shown != oldValue { needsDisplay = true } } }
    /// How far down the history the screen is, 0 to 1.
    var fraction = 1.0 { didSet { if fraction != oldValue { needsDisplay = true } } }
    /// Where in the knob the mouse holds it.
    private var grip = 0.0

    override var isFlipped: Bool { true }

    private var knob: NSRect {
        let track = bounds.insetBy(dx: Self.margin, dy: Self.margin)
        let height = min(max(track.height * shown, 24), track.height)
        return NSRect(
            x: track.minX, y: track.minY + (track.height - height) * fraction,
            width: track.width, height: height)
    }

    override func draw(_ dirtyRect: NSRect) {
        let radius = knob.width / 2
        (NSColor(cgColor: color.cgColor) ?? .gray).withAlphaComponent(0.45).setFill()
        NSBezierPath(roundedRect: knob, xRadius: radius, yRadius: radius).fill()
    }

    override func mouseDown(with event: NSEvent) {
        let y = convert(event.locationInWindow, from: nil).y
        let isOnKnob = (knob.minY...knob.maxY).contains(y)
        grip = isOnKnob ? y - knob.minY : knob.height / 2
        mouseDragged(with: event)
    }

    override func mouseDragged(with event: NSEvent) {
        let room = bounds.height - 2 * Self.margin - knob.height
        guard room > 0 else { return }
        let y = convert(event.locationInWindow, from: nil).y
        dragged(min(max((y - grip - Self.margin) / room, 0), 1))
    }
}
