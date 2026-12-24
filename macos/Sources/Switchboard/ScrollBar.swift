import AppKit
import SwitchboardKit

/// The knob macOS lays over a scroll view, drawn here since an `NSScroller`
/// outside a scroll view draws its slot over the pane's text as well.
final class ScrollBar: NSView {
    static let width = 13.0
    private static let margin = 3.0

    var color = Theme.dark.text { didSet { if color != oldValue { needsDisplay = true } } }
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
        color.nsColor.withAlphaComponent(0.45).setFill()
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
