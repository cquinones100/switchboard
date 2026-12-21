import AppKit
import SwitchboardKit

/// The app's one window: a line saying how the server is, and what to know
/// about it below, which can be selected and copied.
final class StatusWindow: NSWindow {
    private let heading = NSTextField(labelWithString: "Looking for the server…")
    private let detail = NSTextField(wrappingLabelWithString: "")

    init() {
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 440, height: 170),
            styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
        title = "Switchboard"
        isReleasedWhenClosed = false
        heading.font = .preferredFont(forTextStyle: .title2)
        detail.textColor = .secondaryLabelColor
        detail.isSelectable = true
        let stack = NSStackView(views: [heading, detail])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: 24, left: 24, bottom: 24, right: 24)
        stack.widthAnchor.constraint(equalToConstant: 440).isActive = true
        contentView = stack
    }

    func show(_ status: Status) {
        heading.stringValue = status.title
        detail.stringValue = status.detail
    }
}
