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
    }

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
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: 5))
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
    let act: () -> Void

    var body: some View {
        Button(action: act) {
            HStack(spacing: 6) {
                Text(words)
                if let key { Text(key).opacity(0.7) }
            }
            .padding(.horizontal, 14)
            .frame(height: 28)
            .foregroundStyle(isFilled ? AnyShapeStyle(.white) : AnyShapeStyle(.primary))
            .background(fill, in: RoundedRectangle(cornerRadius: 7))
            .padding(2)
            .overlay(
                RoundedRectangle(cornerRadius: 9)
                    .strokeBorder(Color.accentColor.opacity(hasKeys ? 0.9 : 0), lineWidth: 2))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(words)
    }

    /// The accent marks only where the keys are; red, what ends something.
    private var isFilled: Bool { isMain && (ends || hasKeys) }

    private var fill: AnyShapeStyle {
        if !isFilled { return AnyShapeStyle(.quaternary) }
        return AnyShapeStyle(Color(nsColor: ends ? .systemRed : .controlAccentColor))
    }
}
