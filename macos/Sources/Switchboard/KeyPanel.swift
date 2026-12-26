import AppKit
import SwiftUI
import SwitchboardKit

/// A window of the app's own over the workspace or mission control: the
/// palette, a form or a question. Its keys are its own rather than the
/// server's, each asked of `press` before a field has it, and it follows
/// macOS's light and dark whatever theme the window under it keeps.
final class KeyPanel: NSPanel {
    enum Style { case floating, sheet }

    /// Whether it did something with a key.
    var press: (NSEvent) -> Bool = { _ in false }
    /// Puts it back in its place, what it holds having grown or shrunk.
    fileprivate var putBack: () -> Void = {}
    private var resizing: Any?

    init(_ style: Style, _ view: some View) {
        let mask: NSWindow.StyleMask =
            style == .sheet ? [.titled, .fullSizeContentView] : [.borderless]
        super.init(contentRect: .zero, styleMask: mask, backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        appearanceSource = NSApp
        titlebarAppearsTransparent = true
        if style == .floating {
            isOpaque = false
            backgroundColor = .clear
            hasShadow = true
        }
        let hosting = NSHostingView(rootView: view)
        // The panel stays as large as what it shows, as that changes.
        hosting.sizingOptions = [.minSize, .intrinsicContentSize, .maxSize]
        contentView = hosting
        setContentSize(hosting.fittingSize)
        resizing = NotificationCenter.default.addObserver(
            forName: NSWindow.didResizeNotification, object: self, queue: nil
        ) { [weak self] _ in self?.putBack() }
    }

    deinit { resizing.map(NotificationCenter.default.removeObserver) }

    override var canBecomeKey: Bool { true }

    /// What an input method is composing has every key until it is done.
    private var isComposing: Bool { (firstResponder as? NSTextView)?.hasMarkedText() == true }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, !isComposing, press(event) { return }
        super.sendEvent(event)
    }

    /// The Cmd keys left to the menus while it is up: the others are the
    /// commands' of what is under it.
    private static let passed = Set("xcvqhm")

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if !isComposing, press(event) { return true }
        if super.performKeyEquivalent(with: event) { return true }
        guard event.modifierFlags.contains(.command),
            let key = event.charactersIgnoringModifiers?.lowercased()
        else { return false }
        if key == "a" { return NSApp.sendAction(#selector(NSText.selectAll(_:)), to: nil, from: self) }
        return !(key.first.map(Self.passed.contains) ?? false)
    }
}

extension KeyPanel {
    /// As large as what it holds, its top left at a place on the screen, else
    /// in the middle of a window, and there still as what it holds changes.
    func place(over window: NSWindow, at place: NSPoint?) {
        putBack = { [weak self, weak window] in window.map { self?.putBack(over: $0, at: place) } }
        contentView.map { setContentSize($0.fittingSize) }
        putBack()
    }

    private func putBack(over window: NSWindow, at place: NSPoint?) {
        let (over, size) = (window.frame, frame.size)
        let wanted = place.map { NSPoint(x: $0.x, y: $0.y - size.height) }
            ?? NSPoint(x: over.midX - size.width / 2, y: over.midY - size.height / 2)
        setFrameOrigin(
            NSPoint(
                x: max(over.minX + Scale.pad, min(wanted.x, over.maxX - size.width - Scale.pad)),
                y: max(over.minY + Scale.pad, min(wanted.y, over.maxY - size.height - Scale.pad))))
    }

    /// Has a click elsewhere in the app close it; going to another app leaves
    /// it.
    func watchClicksElsewhere(_ close: @escaping () -> Void) -> Any {
        NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: self, queue: .main
        ) { [weak self] _ in
            DispatchQueue.main.async {
                if let self, NSApp.isActive, self.parent != nil, !self.isKeyWindow { close() }
            }
        }
    }
}

extension NSEvent {
    /// The keys the app's own panels take, whatever the keyboard.
    enum PanelKey { case up, down, pageUp, pageDown, tab, backTab, enter, commandEnter, escape, left, right, space }

    var panelKey: PanelKey? {
        let held = modifierFlags.intersection([.command, .option, .control, .shift])
        if held == .control {
            switch charactersIgnoringModifiers {
            case "n": return .down
            case "p": return .up
            case "d": return .pageDown
            case "u": return .pageUp
            default: return nil
            }
        }
        switch keyCode {
        case 36, 76: return held == .command ? .commandEnter : held.isEmpty ? .enter : nil
        case 48: return held.isEmpty ? .tab : held == .shift ? .backTab : nil
        case 53 where held.isEmpty: return .escape
        case 49 where held.isEmpty: return .space
        case 126 where held.isEmpty: return .up
        case 125 where held.isEmpty: return .down
        case 123 where held.isEmpty: return .left
        case 124 where held.isEmpty: return .right
        case 116 where held.isEmpty: return .pageUp
        case 121 where held.isEmpty: return .pageDown
        default: return nil
        }
    }
}

/// A key as the panels write one beside what it does.
struct KeyMark: View {
    let key: String

    var body: some View {
        Text(key)
            .font(.system(size: Scale.small, weight: .medium))
            .foregroundStyle(.secondary)
            .padding(.horizontal, Scale.space)
            .padding(.vertical, Scale.lead)
            .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: Scale.round))
    }
}

/// A button of a form or a question, ringed while it has the keys.
struct PanelButton: View {
    let words: String
    let key: String?
    let isMain: Bool
    /// Whether it ends something.
    var ends = false
    let hasKeys: Bool
    var takesClicks = true
    let act: () -> Void

    var body: some View {
        Button(action: act) {
            HStack(spacing: Scale.space) {
                Text(words)
                if let key { Text(key).opacity(0.7) }
            }
            .padding(.horizontal, Scale.wide)
            .frame(height: Scale.field)
            .foregroundStyle(isFilled ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .background(fill, in: RoundedRectangle(cornerRadius: Scale.round))
            .padding(Scale.lead)
            .overlay(
                RoundedRectangle(cornerRadius: Scale.corner)
                    .strokeBorder(Color.accentColor.opacity(hasKeys ? 0.9 : 0), lineWidth: 2))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).pointed(when: takesClicks)
        .accessibilityLabel(words)
    }

    /// The accent marks only where the keys are; red, what ends something.
    private var isFilled: Bool { isMain && (ends || hasKeys) }

    private var fill: AnyShapeStyle {
        if !isFilled { return AnyShapeStyle(.quaternary) }
        return AnyShapeStyle(Color(nsColor: ends ? .systemRed : .controlAccentColor))
    }
}
